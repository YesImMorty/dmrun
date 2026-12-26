"use strict";(()=>{function za(r){let e=r.trim();if(/^[a-z][a-z0-9+.-]+:\/\//i.test(e)&&!/^[a-z]:/i.test(e))return e;let t=e.replaceAll("\\","/").replace(/^\/\/\?\/UNC\//i,"//").replace(/^\/\/\?\/(?=[a-z]:\/)/i,"");return(t.startsWith("//")?"/":"")+t.replace(/\/{2,}/g,"/")}var ni=document.currentScript,{action:Vt,addMessages:mh,api:X,area:bh,badge:gh,btn:vh,buildApiUrl:yh,buildAtelierImageUrl:wh,copy:xh,disclosure:kh,el:p,field:st,form:Di,grid:Ba,HttpError:Sh,imports:Mh,input:ne,modal:At,mono:Ut,muted:Ve,numeric:Pr,panel:Ph,poll:Th,row:mt,run:ii,scoped:Lh,segment:_h,select:It,stack:Ch,t:D,toast:Z,toggle:Eh,withBridgeToken:Ah,withBrowse:Ih}=ni.services;function Mn(r,e={}){return e.signal?.aborted?Promise.resolve(!1):new Promise(t=>{let n=!1,i=h=>{n||(n=!0,t(h))},a=p("button","",e.cancelLabel||D("cancel"));a.type="button",a.dataset.confirmCancel="true";let o=p("button",e.danger?"danger":"primary",e.confirmLabel||D("confirm"));o.type="button",o.dataset.confirmOk="true";let s=p("p","confirm-modal-msg",r),c=p("div","row confirm-modal-actions",a,o),l=At(e.title||"confirm",s,c);l.classList.add("confirm-modal"),l.dataset.confirmModal="true";let d=()=>{i(!1),l.open&&l.close()};e.signal?.addEventListener("abort",d,{once:!0}),a.onclick=()=>{i(!1),l.close()},o.onclick=()=>{i(!0),l.close()},l.addEventListener("cancel",()=>i(!1),{once:!0}),l.addEventListener("close",()=>{e.signal?.removeEventListener("abort",d),i(!1)},{once:!0}),(e.danger?a:o).focus()})}function to(r){if(!r||r.length>1024)return;let e=/^list\s*\(([^()]*)\)$/i.exec(r.trim());if(!e)return;let t=e[1].split(",");if(![9,12,16,20].includes(t.length)||t.some(i=>!i.trim()))return;let n=t.map(Number);if(n.every(Number.isFinite))return n.length<=12?[n[0],n[1],n[2],0,n[3],n[4],n[5],0,n[6],n[7],n[8],0,0,0,0,1,n[9]??0,n[10]??0,n[11]??0,0]:(n.length===16&&n.push(0,0,0,0),n)}function no(r,e){for(let t=0;t<r.length;t+=4){let n=r[t],i=r[t+1],a=r[t+2],o=r[t+3];for(let s=0;s<4;s++)r[t+s]=n*e[s]+i*e[s+4]+a*e[s+8]+o*e[s+12]+255*e[s+16]}}var io=[2,1,4,8],Oa=[2,1,4,8,6,10,5,9];function ro(r,e,t,n){return r+n*e+t}function ao(r,e,t,n){return{x:r%e*t,y:Math.floor(r/e)*n,width:t,height:n}}var id="__builtin__/",Dt="__builtin__/turfs",Ie="__builtin__/objs",zn="__builtin__/pipes",Ri="__builtin__/mobs";var so={black:"#1a1e24",white:"#e8eef5",red:"#e05252",crimson:"#dc2646",green:"#3dd67a",lime:"#5ce668",blue:"#4a9eff",cyan:"#4cc9f0",aqua:"#4cc9f0",yellow:"#f2c94c",gold:"#f2c94c",orange:"#f2943c",amber:"#e6a832",purple:"#a66cff",violet:"#a66cff",pink:"#f279b8",magenta:"#e65cd0",teal:"#2ca6a4",gray:"#8a96a6",grey:"#8a96a6",silver:"#b8c4d2",brown:"#9e6d47"},oo={NORTH:1,SOUTH:2,EAST:4,WEST:8,NORTHEAST:5,SOUTHEAST:6,NORTHWEST:9,SOUTHWEST:10},rd=new Set([1,2,4,5,6,8,9,10]),fo=["space","floor_iron","floor_dark","floor_white","floor_plating","floor_engine","floor_hazard","floor_catwalk",...Array.from({length:16},(r,e)=>`wall-${e}`),...Array.from({length:16},(r,e)=>`rwall-${e}`)],mo=["grille","window","window_reinforced","window_spawner","lattice","catwalk","airlock","airlock_command","airlock_engineering","airlock_medical","airlock_security","airlock_external","airlock_glass","airlock_command_glass","airlock_engineering_glass","airlock_medical_glass","airlock_security_glass","airlock_external_glass","firedoor","computer","computer_comms","computer_crew","computer_sec","computer_eng","chair","chair_office",...Array.from({length:16},(r,e)=>`table-${e}`),"light","closet","closet_command","closet_engineering","closet_medical","closet_security","crate","apc","airalarm","firealarm","vending","bed","smes","power_terminal","vent_pump","vent_scrubber","disposal_bin","decal_hazard","decal_blue","decal_teal","decal_red","decal_amber","landmark","landmark_start","spawner"],bo=["human","human_command","human_medical","human_eng","human_sec"],ad=new Set(fo),sd=new Set(mo),od=new Set(bo),ri=new Map;function rn(r){return typeof r=="string"&&r.startsWith(id)}function go(r,e){return rn(r)?r===Dt?ad.has(e)||e.startsWith("space:"):r===Ie?sd.has(e):r===zn?e.startsWith("cable:")||e.startsWith("pipe:")||e.startsWith("disposal:"):r===Ri?od.has(e):!1:!1}function vo(r){if(r===Dt)return[...fo];if(r===Ie)return[...mo];if(r===Ri)return[...bo];if(r===zn)return["cable:4-8:#f2c94c","pipe:supply:smart:4","pipe:scrubbers:smart:2","disposal:segment"]}function yo(r){let e=(r||"").toLowerCase();if(e){if(e==="/turf/closed/wall"||e.startsWith("/turf/closed/wall/")||/^\/turf\/.*\/wall(\/|$)/.test(e)){let n=e.includes("r_wall")||e.includes("reinforced")||e.includes("plastitanium")||e.includes("titanium")||e.includes("vault")?"rwall":"wall";return{kind:"turf",smoothing_flags:1,base_icon_state:n,icon_state:`${n}-0`,smoothing_groups:["builtin_wall"],can_smooth_with:["builtin_wall","builtin_wall_neighbor"]}}if(/^\/obj\/machinery\/door\/(airlock|firedoor)(\/|$)/.test(e)||/^\/obj\/structure\/window\/(reinforced\/)?fulltile(\/|$)/.test(e)||/^\/obj\/effect\/spawner\/structure\/window(\/|$)/.test(e))return{kind:"obj",smoothing_groups:["builtin_wall_neighbor"]};if(/^\/obj\/structure\/table(\/|$)/.test(e))return{kind:"obj",smoothing_flags:1,base_icon_state:"table",icon_state:"table-0",smoothing_groups:["builtin_table"],can_smooth_with:["builtin_table"]}}}function wo(r){if(!r)return null;let e=r.trim();return!e||e==="null"?null:e.length>=2&&(e.startsWith('"')&&e.endsWith('"')||e.startsWith("'")&&e.endsWith("'"))?e.slice(1,-1).replace(/\\(["'\\])/g,"$1"):e}function nn(r){if(!r)return;let e=r.trim();if(!e||e==="null")return;let t=Number(e);return Number.isFinite(t)?t:void 0}function ld(r){if(!r)return;let e=r.trim(),t=e.toUpperCase();if(t in oo)return oo[t];let n=Number(e);return Number.isInteger(n)&&rd.has(n)?n:void 0}function xo(r){return r<0?0:r>1?1:r}function cd(r){return r<0?0:r>255?255:Math.round(r)}function zi(r){if(!r)return null;let e=wo(r);if(!e)return null;let t=e.trim().toLowerCase();if(!t||t==="null"||t==="none")return null;if(t in so)return zi(so[t]);if(t.startsWith("#")){let n=t.slice(1);if(n.length===3&&/^[0-9a-f]{3}$/.test(n))return[parseInt(n[0],16)*17,parseInt(n[1],16)*17,parseInt(n[2],16)*17];if((n.length===6||n.length===8)&&/^[0-9a-f]+$/.test(n))return[parseInt(n.slice(0,2),16),parseInt(n.slice(2,4),16),parseInt(n.slice(4,6),16)]}return null}function Ha(r,e,t){let n=i=>cd(i).toString(16).padStart(2,"0");return`#${n(r)}${n(e)}${n(t)}`}function lo(r,e){let t=zi(r);return t?Ha(t[0],t[1],t[2]):e}function ko(r,e){let t=zi(r)??[180,180,180];return Ha(t[0]*e,t[1]*e,t[2]*e)}function So(r,e){let t=zi(r)??[180,180,180];return Ha(t[0]+(255-t[0])*e,t[1]+(255-t[1])*e,t[2]+(255-t[2])*e)}function dd(r,e){let t=e!==void 0&&Number.isFinite(e)?xo(e/255):1,n=zi(r);return n?[n[0]/255,n[1]/255,n[2]/255,t]:[1,1,1,t]}function Tr(r){if(/\/directional\/north(\/|$)/.test(r))return 1;if(/\/directional\/south(\/|$)/.test(r))return 2;if(/\/directional\/east(\/|$)/.test(r))return 4;if(/\/directional\/west(\/|$)/.test(r))return 8}function Ft(r){return r===1||r===2||r===4||r===8?r:r&2?2:r&1?1:r&4?4:r&8?8:2}function Mo(r){let e=(r.path||"").trim();if(!e)return;let t=e.toLowerCase();if(r.kind==="area"||t==="/area"||t.startsWith("/area/"))return;let n=null,i,a,o,s,c,l=0,d=0,h=0,f=0,b=0,x;if(r.vars&&r.vars.length>0)for(let v=0;v<r.vars.length;v++){let{key:T,value:L}=r.vars[v];switch(T){case"icon_state":n=wo(L);break;case"dir":{let y=ld(L);y!==void 0&&(i=y);break}case"color":a=L.trim()==="null"?null:L;break;case"alpha":{let y=nn(L);y!==void 0&&(o=y);break}case"layer":{let y=nn(L);y!==void 0&&(s=y);break}case"plane":{let y=nn(L);y!==void 0&&(c=y);break}case"pixel_x":{let y=nn(L);y!==void 0&&(l=y);break}case"pixel_y":{let y=nn(L);y!==void 0&&(d=y);break}case"pixel_w":{let y=nn(L);y!==void 0&&(h=y);break}case"pixel_z":{let y=nn(L);y!==void 0&&(f=y);break}case"invisibility":{let y=nn(L);y!==void 0&&(b=y);break}case"piping_layer":{let y=nn(L);y!==void 0&&Number.isInteger(y)&&y>=1&&y<=5&&(x=y);break}default:break}}let k=o!==void 0&&Number.isFinite(o)?xo(o/255):1,P=(v,T,L,y,w=!1)=>({icon:v,state:T,dir:y??i??Tr(t)??2,color:w?[1,1,1,k]:dd(a,o),layer:s??L,plane:c??0,pixelX:l+h,pixelY:d+f,invisibility:b,gagsConfig:null,gagsColors:null});if(r.kind==="turf"||t==="/turf"||t.startsWith("/turf/")){if(t.includes("space")||t.includes("openspace")||t.includes("open_space")){let v=n&&n.trim()?`space:${n.trim()}`:"space";return P(Dt,v,2,2)}if(t.includes("/closed/")||t.includes("wall")){let v=t.includes("r_wall")||t.includes("reinforced")||t.includes("plastitanium")||t.includes("titanium")||t.includes("vault");return P(Dt,v?"rwall-0":"wall-0",2,2)}return t.includes("plating")?P(Dt,"floor_plating",2,2):t.includes("catwalk")?P(Dt,"floor_catwalk",2,2):t.includes("hazard")?P(Dt,"floor_hazard",2,2):t.includes("engine")?P(Dt,"floor_engine",2,2):t.includes("white")||t.includes("medical")||t.includes("sterile")||t.includes("freezer")?P(Dt,"floor_white",2,2):t.includes("dark")||t.includes("blue")||t.includes("command")||t.includes("bridge")?P(Dt,"floor_dark",2,2):P(Dt,"floor_iron",2,2)}if(r.kind==="mob"||t==="/mob"||t.startsWith("/mob/")){let v="human";return t.includes("captain")||t.includes("command")||t.includes("hop")?v="human_command":t.includes("medical")||t.includes("doctor")||t.includes("cmo")?v="human_medical":t.includes("engineer")||t.includes("atmos")||t.includes("ce")?v="human_eng":(t.includes("security")||t.includes("officer")||t.includes("warden"))&&(v="human_sec"),P(Ri,v,4)}if(t.includes("/effect/spawner/structure/window"))return P(Ie,"window_spawner",3.2,2);if(t.includes("/effect/turf_decal")||t.includes("/effect/decal")){let v="decal_hazard";return t.includes("blue")||t.includes("command")?v="decal_blue":t.includes("green")||t.includes("teal")||t.includes("medical")?v="decal_teal":t.includes("red")||t.includes("sec")?v="decal_red":(t.includes("yellow")||t.includes("amber")||t.includes("delivery"))&&(v="decal_amber"),P(Ie,v,2.04)}if(t.includes("/effect/landmark")){let v=t.includes("start")||t.includes("latejoin")||t.includes("spawn");return P(Ie,v?"landmark_start":"landmark",10,2)}if(t.includes("/effect/spawner")||t.includes("/effect/mapping_helpers")||t.includes("/effect/abstract"))return P(Ie,"spawner",10,2);if(/\/(cable|wire|wiring)(\/|$)/.test(t)){let v=n&&/^[0-9]+(?:-[0-9]+)*$/.test(n.trim())?n.trim():"4-8",T="#f2c94c";t.includes("/red")?T="#e05252":t.includes("/blue")?T="#4a9eff":t.includes("/green")?T="#3dd67a":t.includes("/orange")?T="#f2943c":t.includes("/cyan")?T="#4cc9f0":t.includes("/white")?T="#dce6f2":t.includes("/pink")&&(T="#f279b8");let L=lo(a,T);return P(zn,`cable:${v}:${L}`,2.44,2,!0)}if(/\/(disposalpipe|disposal_pipe|disposal_pipes|disposals?\/pipe)/.test(t)){let v="segment";return t.includes("junction")?v="junction":t.includes("trunk")&&(v="trunk"),P(zn,`disposal:${v}`,2.35)}if(t.includes("vent_pump"))return P(Ie,"vent_pump",2.46);if(t.includes("vent_scrubber"))return P(Ie,"vent_scrubber",2.46);if(/\/(atmospherics\/pipe|atmospherics\/components|pipes?)(\/|$)/.test(t)){let v=/(?:\/layer_?|[_-]l)([1-5])(?=\/|$)/i.exec(t),T=x??(v?Number(v[1]):t.includes("supply")?4:t.includes("scrub")?2:3),L="general";t.includes("supply")?L="supply":t.includes("scrub")?L="scrubbers":t.includes("fuel")||t.includes("orange")?L="orange":t.includes("yellow")?L="yellow":t.includes("cyan")?L="cyan":t.includes("blue")?L="blue":t.includes("red")?L="red":t.includes("green")?L="green":(t.includes("violet")||t.includes("purple"))&&(L="purple"),a&&(L=lo(a,"#74b88a"));let y="smart";return t.includes("/smart/")||(t.includes("manifold4w")?y="manifold4w":t.includes("manifold")?y="manifold":y="simple"),P(zn,`pipe:${L}:${y}:${T}`,2.4+T*.004,i??2,!!a)}if(t.includes("firedoor")||t.includes("firelock"))return P(Ie,"firedoor",3.12);if(t.includes("airlock")||t.includes("/door")){let v=t.includes("glass"),T="airlock";return t.includes("external")||t.includes("highsecurity")||t.includes("vault")?T="airlock_external":t.includes("command")||t.includes("bridge")?T="airlock_command":t.includes("engineering")||t.includes("atmos")?T="airlock_engineering":t.includes("medical")||t.includes("virology")||t.includes("medbay")?T="airlock_medical":(t.includes("security")||t.includes("brig"))&&(T="airlock_security"),v&&(T+="_glass"),P(Ie,T,3.1)}if(t.includes("grille"))return P(Ie,"grille",2.9,2);if(t.includes("window")){let v=t.includes("reinforced")||t.includes("plastitanium")||t.includes("fulltile");return P(Ie,v?"window_reinforced":"window",3.2,2)}if(t.includes("lattice/catwalk"))return P(Ie,"catwalk",2.2,2);if(t.includes("lattice"))return P(Ie,"lattice",2.2,2);if(t.includes("computer")||t.includes("console")){let v="computer";return t.includes("communications")||t.includes("comms")?v="computer_comms":t.includes("crew")||t.includes("med_data")||t.includes("medical")?v="computer_crew":t.includes("security")||t.includes("sec_data")||t.includes("brig")?v="computer_sec":(t.includes("power")||t.includes("atmos")||t.includes("engine")||t.includes("solar"))&&(v="computer_eng"),P(Ie,v,3.05)}if(t.includes("chair")||t.includes("stool")){let v=t.includes("office")||t.includes("comfy")||t.includes("captain");return P(Ie,v?"chair_office":"chair",3.02)}if(t.includes("/table"))return P(Ie,"table-0",3,2);if(/\/machinery\/light(\/|$)/.test(t)||t.endsWith("/light"))return P(Ie,"light",3.3);if(t.includes("/closet/crate")||t.includes("/crate"))return P(Ie,"crate",3.04,2);if(t.includes("/closet")||t.includes("/locker")){let v="closet";return t.includes("command")||t.includes("captain")?v="closet_command":t.includes("engineering")||t.includes("atmos")?v="closet_engineering":t.includes("medical")||t.includes("medbay")||t.includes("doctor")?v="closet_medical":(t.includes("security")||t.includes("warden")||t.includes("hos"))&&(v="closet_security"),P(Ie,v,3.06,2)}if(t.includes("/power/apc")||t.endsWith("/apc"))return P(Ie,"apc",3.3,i??Tr(t)??1);if(t.includes("/power/smes")||t.endsWith("/smes"))return P(Ie,"smes",3.06,2);if(t.includes("/power/terminal"))return P(Ie,"power_terminal",2.45);if(t.includes("airalarm"))return P(Ie,"airalarm",3.3,i??Tr(t)??1);if(t.includes("firealarm"))return P(Ie,"firealarm",3.3,i??Tr(t)??1);if(t.includes("vending"))return P(Ie,"vending",3.06,2);if(t.includes("/bed"))return P(Ie,"bed",3.01,2);if(t.includes("/machinery/disposal"))return P(Ie,"disposal_bin",3.05,2)}function Le(r,e=1){let t=(s,c,l,d,h)=>{if(l<=0||d<=0)return;r.fillStyle=h;let f=Math.round(s),b=Math.round(c),x=Math.round(l),k=Math.round(d);e===1?r.fillRect(f,b,x,k):e===4?r.fillRect(32-b-k,f,k,x):e===2?r.fillRect(32-f-x,32-b-k,x,k):r.fillRect(b,32-f-x,k,x)},n=(s,c,l)=>t(s,c,1,1,l),i=(s,c,l,d)=>t(s,c,l,1,d),a=(s,c,l,d)=>t(s,c,1,l,d);return{px:n,rect:t,hline:i,vline:a,box:(s,c,l,d,h)=>{i(s,c,l,h),i(s,c+d-1,l,h),a(s,c,d,h),a(s+l-1,c,d,h)}}}function ud(r){let e=2166136261;for(let t=0;t<r.length;t++)e=Math.imul(e^r.charCodeAt(t),16777619);return e>>>0}function pd(r){let e=r>>>0;return()=>{e=e+1831565813>>>0;let t=Math.imul(e^e>>>15,1|e);return t=t+Math.imul(t^t>>>7,61|t)^t,((t^t>>>14)>>>0)/4294967296}}function hd(r,e){let t=Le(r);t.rect(0,0,32,32,"#080d18");let n=pd(ud(e||"space")^2654435769);for(let o=0;o<14;o++){let s=Math.floor(n()*32),c=Math.floor(n()*32);t.px(s,c,o%2===0?"#0d1526":"#101b30")}let i=["#e8f2ff","#9fe3ff","#ffd694","#b8ccf2","#6ec5eb"],a=7;for(let o=0;o<a;o++){let s=2+Math.floor(n()*28),c=2+Math.floor(n()*28),l=i[Math.floor(n()*i.length)];if(t.px(s,c,l),o===0){let d="rgba(180, 224, 255, 0.38)";t.px(s-1,c,d),t.px(s+1,c,d),t.px(s,c-1,d),t.px(s,c+1,d),t.px(s,c,"#ffffff")}}}function fd(r){let e=Le(r);e.rect(0,0,32,32,"#5b6470");for(let t=0;t<2;t++)for(let n=0;n<2;n++){let i=n*16,a=t*16,o=(n+t)%2===0?"#616b78":"#5c6673";e.rect(i+1,a+1,15,15,o),e.hline(i+1,a+1,14,"#727e8e"),e.vline(i+1,a+1,14,"#6c7787"),e.hline(i+2,a+15,14,"#4f5865"),e.vline(i+15,a+2,14,"#4f5865"),e.hline(i+4,a+5,6,"#677280"),e.hline(i+7,a+10,5,"#677280"),e.hline(i,a,16,"#3b434f"),e.vline(i,a,16,"#3b434f"),e.px(i+3,a+3,"#464f5c"),e.px(i+13,a+3,"#464f5c"),e.px(i+3,a+13,"#464f5c"),e.px(i+13,a+13,"#464f5c")}}function md(r){let e=Le(r);e.rect(0,0,32,32,"#3a4556");for(let t=0;t<2;t++)for(let n=0;n<2;n++){let i=n*16,a=t*16;e.rect(i+1,a+1,15,15,(n+t)%2===0?"#3c485a":"#374252"),e.hline(i+1,a+1,14,"#4a586e"),e.vline(i+1,a+1,14,"#455267"),e.hline(i+2,a+15,14,"#2f3847"),e.vline(i+15,a+2,14,"#2f3847"),e.hline(i,a,16,"#232a36"),e.vline(i,a,16,"#232a36")}e.hline(2,15,12,"#4d6d96"),e.hline(18,15,12,"#4d6d96"),e.vline(15,2,12,"#4d6d96"),e.vline(15,18,12,"#4d6d96"),e.rect(15,15,2,2,"#6389b8")}function bd(r){let e=Le(r);e.rect(0,0,32,32,"#cfd8e0");for(let t=0;t<2;t++)for(let n=0;n<2;n++){let i=n*16,a=t*16;e.rect(i+1,a+1,15,15,(n+t)%2===0?"#d5dfe7":"#cdd7e0"),e.hline(i+1,a+1,14,"#e6eef4"),e.vline(i+1,a+1,14,"#e0e9f0"),e.hline(i+2,a+15,14,"#b8c5d1"),e.vline(i+15,a+2,14,"#b8c5d1"),e.hline(i,a,16,"#9aaab8"),e.vline(i,a,16,"#9aaab8")}e.rect(15,15,2,2,"#879dae"),e.px(0,0,"#879dae")}function gd(r){let e=Le(r);e.rect(0,0,32,32,"#3c434d"),e.box(0,0,32,32,"#252a32"),e.hline(1,1,30,"#4c5562"),e.vline(1,1,30,"#48515d"),e.hline(1,30,30,"#2f353e"),e.vline(30,1,30,"#2f353e"),e.hline(2,16,28,"#292f38"),e.hline(2,17,28,"#47505c"),e.vline(16,2,28,"#292f38"),e.vline(17,2,28,"#47505c");for(let n=4;n<28;n++)n>13&&n<19||(e.px(n,n,"#2c323b"),e.px(n+1,n,"#48515e"));let t=[[3,3],[27,3],[3,27],[27,27],[13,3],[19,3],[13,27],[19,27],[3,13],[3,19],[27,13],[27,19]];for(let[n,i]of t)e.px(n,i,"#22272f"),e.px(n+1,i+1,"#596370")}function vd(r){let e=Le(r);e.rect(0,0,32,32,"#3d444f"),e.box(0,0,32,32,"#252a32");for(let t=1;t<7;t++)for(let n=1;n<31;n++){let i=n+t>>2&1;e.px(n,t,i===0?"#d9a226":"#242830"),e.px(n,31-t,i===0?"#d9a226":"#242830")}e.hline(1,7,30,"#232830"),e.hline(1,24,30,"#232830"),e.rect(2,8,28,16,"#49525f"),e.hline(2,8,28,"#5d6878"),e.hline(2,23,28,"#38404b"),e.px(4,10,"#2c323c"),e.px(27,10,"#2c323c"),e.px(4,21,"#2c323c"),e.px(27,21,"#2c323c")}function yd(r){let e=Le(r);e.rect(0,0,32,32,"#363d47"),e.box(0,0,32,32,"#22272e");for(let t=4;t<=26;t+=6)for(let n=4;n<=24;n+=8)e.rect(n,t,5,3,"#1f242c"),e.hline(n,t+3,5,"#505a68");e.rect(1,1,5,2,"#d49b28"),e.rect(26,1,5,2,"#d49b28"),e.rect(1,29,5,2,"#d49b28"),e.rect(26,29,5,2,"#d49b28")}function co(r,e){let t=Le(r);e||t.rect(0,0,32,32,"#19202a"),t.box(0,0,32,32,"#2c3440"),t.box(1,1,30,30,"#647080"),t.hline(1,1,30,"#8391a3"),t.vline(1,1,30,"#7a8799");for(let n=5;n<28;n+=4)t.vline(n,2,28,"#4c5766"),t.vline(n+1,2,28,"#768394");for(let n=5;n<28;n+=4)t.hline(2,n,28,"#4c5766"),t.hline(2,n+1,28,"#768394");t.rect(2,15,28,2,"#5b6778"),t.rect(15,2,2,28,"#5b6778");for(let[n,i]of[[2,2],[28,2],[2,28],[28,28]])t.rect(n,i,2,2,"#98a6b8")}function wd(r,e,t){let n=Le(r),i=(e&1)!==0,a=(e&2)!==0,o=(e&4)!==0,s=(e&8)!==0;if(!t){n.rect(0,0,32,32,"#7e8b9b");let L=i?0:4,y=a?32:24,w=s?0:4,C=o?32:28;if(n.rect(w,L,C-w,y-L,"#7e8b9b"),C-w>=12&&y-L>=12&&(n.box(w+3,L+3,C-w-6,y-L-6,"#6d7a8a"),n.hline(w+4,L+4,C-w-8,"#8c99aa")),n.hline(w,12,C-w,"#738090"),n.vline(16,L,y-L,"#738090"),s||(n.rect(0,0,2,32,"#242b36"),n.rect(2,i?0:2,2,a?32-(i?0:2):28-(i?0:2),"#98a6b8")),o||(n.rect(30,0,2,32,"#242b36"),n.rect(28,i?0:2,2,a?32-(i?0:2):28-(i?0:2),"#546070")),i||(n.rect(0,0,32,2,"#242b36"),n.rect(s?0:2,2,(o?32:30)-(s?0:2),2,"#a4b3c4"),n.hline(s?0:3,4,(o?32:29)-(s?0:3),"#8b98a8")),!a){let M=s?0:2,_=(o?32:30)-M;n.hline(M,23,_,"#627082"),n.rect(M,24,_,6,"#546070");for(let E=6;E<=26;E+=6)E>M+1&&E<M+_-2&&(n.vline(E,24,6,"#465160"),n.vline(E+1,24,6,"#5e6b7c"));n.rect(0,30,32,2,"#242b36"),s||n.rect(0,24,2,8,"#242b36"),o||n.rect(30,24,2,8,"#242b36")}!i&&!s&&(n.px(5,5,"#4a5564"),n.px(6,6,"#9aa8ba")),!i&&!o&&(n.px(26,5,"#4a5564"),n.px(25,6,"#9aa8ba")),!a&&!s&&(n.px(5,20,"#4a5564"),n.px(6,21,"#9aa8ba")),!a&&!o&&(n.px(26,20,"#4a5564"),n.px(25,21,"#9aa8ba"));return}n.rect(0,0,32,32,"#8e99a8");let c=i?0:4,l=a?32:24,d=s?0:4,h=o?32:28,f=Math.max(4,d+2),b=Math.max(4,c+1),x=Math.min(28,h-2),k=Math.min(24,l-2),P=x-f,v=k-b;if(P>=8&&v>=8){n.rect(f,b,P,v,"#626d7d"),n.box(f,b,P,v,"#333c4a");let L=Math.max(P,v)-2;for(let C=0;C<L;C++){let M=f+1+Math.floor(C*(P-3)/Math.max(1,L-1)),_=b+1+Math.floor(C*(v-3)/Math.max(1,L-1)),E=k-2-Math.floor(C*(v-3)/Math.max(1,L-1));n.rect(M,_,2,2,"#394352"),n.px(M,_,"#9aa6b5"),n.rect(M,E,2,2,"#394352"),n.px(M,E,"#9aa6b5")}let y=Math.floor((f+x)/2)-2,w=Math.floor((b+k)/2)-2;n.rect(y,w,4,4,"#7a8696"),n.box(y,w,4,4,"#2f3745"),n.px(y+1,w+1,"#b4c0cf")}if(i&&(n.rect(13,0,6,b+1,"#6f7b8c"),n.vline(13,0,b+1,"#333c4a"),n.vline(18,0,b+1,"#333c4a"),n.vline(14,0,b,"#a6b3c2")),a&&(n.rect(13,k-1,6,33-k,"#6f7b8c"),n.vline(13,k-1,33-k,"#333c4a"),n.vline(18,k-1,33-k,"#333c4a"),n.vline(14,k,32-k,"#a6b3c2")),s&&(n.rect(0,11,f+1,6,"#6f7b8c"),n.hline(0,11,f+1,"#333c4a"),n.hline(0,16,f+1,"#333c4a"),n.hline(0,12,f,"#a6b3c2")),o&&(n.rect(x-1,11,33-x,6,"#6f7b8c"),n.hline(x-1,11,33-x,"#333c4a"),n.hline(x-1,16,33-x,"#333c4a"),n.hline(x,12,32-x,"#a6b3c2")),s||(n.rect(0,0,2,32,"#1c222b"),n.rect(2,i?0:2,2,a?32-(i?0:2):28-(i?0:2),"#aebacc"),n.vline(4,i?0:4,(a?32:24)-(i?0:4),"#465060")),o||(n.rect(30,0,2,32,"#1c222b"),n.rect(28,i?0:2,2,a?32-(i?0:2):28-(i?0:2),"#586475"),n.vline(27,i?0:4,(a?32:24)-(i?0:4),"#38414f")),i||(n.rect(0,0,32,2,"#1c222b"),n.rect(s?0:2,2,(o?32:30)-(s?0:2),2,"#b8c4d4"),n.hline(s?0:4,4,(o?32:28)-(s?0:4),"#465060")),!a){let L=s?0:2,y=(o?32:30)-L;n.hline(L,23,y,"#333c4a"),n.rect(L,24,y,6,"#495364"),n.hline(L,24,y,"#6b788a");for(let w=8;w<=24;w+=8)w>L+1&&w<L+y-2&&(n.vline(w,24,6,"#28303b"),n.vline(w+1,24,6,"#657285"));n.rect(0,30,32,2,"#1c222b"),s||n.rect(0,24,2,8,"#1c222b"),o||n.rect(30,24,2,8,"#1c222b")}let T=[[3,3],[27,3],[3,21],[27,21]];for(let[L,y]of T)n.rect(L,y,2,2,"#28303d"),n.px(L,y,"#c6d2e0")}function Po(r){let e=Le(r);e.box(1,1,30,30,"#2f3844"),e.box(2,2,28,28,"#7c8896");for(let t=7;t<=25;t+=6)e.vline(t,2,28,"#333d4a"),e.vline(t+1,2,28,"#8a96a6"),e.hline(2,t,28,"#333d4a"),e.hline(2,t+1,28,"#8a96a6");for(let t=7;t<=25;t+=6)for(let n=7;n<=25;n+=6)e.px(n+1,t+1,"#bcc8d6")}function xd(r){let e=Le(r);e.rect(0,14,32,4,"#38424f"),e.hline(0,15,32,"#7e8c9e"),e.hline(0,17,32,"#242a33"),e.rect(14,0,4,32,"#38424f"),e.vline(15,0,32,"#7e8c9e"),e.vline(17,0,32,"#242a33");for(let t=3;t<14;t++)e.px(t,t,"#5c6878"),e.px(31-t,t,"#5c6878"),e.px(t,31-t,"#5c6878"),e.px(31-t,31-t,"#5c6878");e.rect(13,13,6,6,"#4d5866"),e.box(13,13,6,6,"#242a33"),e.px(15,15,"#a4b2c4")}function Va(r,e,t=!1){t&&Po(r);let n=Le(r),i=e?"rgba(110, 210, 245, 0.52)":"rgba(130, 224, 252, 0.44)";n.rect(2,2,28,28,i),n.box(3,3,26,26,"rgba(165, 238, 255, 0.55)");for(let a=0;a<9;a++)n.px(6+a,14-a,"rgba(245, 253, 255, 0.78)"),n.px(7+a,14-a,"rgba(245, 253, 255, 0.42)");for(let a=0;a<6;a++)n.px(16+a,24-a,"rgba(235, 250, 255, 0.62)");for(let a=0;a<4;a++)n.px(11+a,20-a,"rgba(255, 255, 255, 0.48)");if(e){n.box(0,0,32,32,"#242c38"),n.box(1,1,30,30,"#68778a"),n.hline(1,1,30,"#97a6b8"),n.vline(1,1,30,"#8c9bad"),n.box(2,2,28,28,"#364150");for(let[a,o]of[[1,1],[27,1],[1,27],[27,27]])n.rect(a,o,4,4,"#586678"),n.box(a,o,4,4,"#242c38"),n.px(a+1,o+1,"#aebcc9")}else n.box(0,0,32,32,"#354556"),n.box(1,1,30,30,"#8ad6f2")}var uo={airlock:{panel:"#7a8796",panelHi:"#9aa7b8",panelLo:"#566170",stripe:"#495463",led:"#3de678"},airlock_command:{panel:"#2d64b8",panelHi:"#4884de",panelLo:"#1e4582",stripe:"#e0b84c",led:"#3de678"},airlock_engineering:{panel:"#d49b28",panelHi:"#edb947",panelLo:"#966b14",stripe:"#2d333d",led:"#3de678"},airlock_medical:{panel:"#dce6ee",panelHi:"#f2f7fa",panelLo:"#b2c2d0",stripe:"#2ca6a4",led:"#3de678",medicalCross:!0},airlock_security:{panel:"#b83238",panelHi:"#da4d54",panelLo:"#7d1d22",stripe:"#2d333d",led:"#ffaa33"},airlock_external:{panel:"#3f4754",panelHi:"#5c6676",panelLo:"#2a303a",stripe:"#e6b32e",led:"#ff5c5c",hazard:!0}};function kd(r,e,t){let n=e.endsWith("_glass"),i=n?e.slice(0,-6):e,a=uo[i]??uo.airlock,s=Le(r,t===4||t===8?4:1);if(s.rect(0,0,32,32,"#222933"),s.rect(1,1,30,30,"#4b5564"),s.rect(1,1,4,30,"#626e7f"),s.vline(1,1,30,"#8391a3"),s.rect(27,1,4,30,"#4d5866"),s.vline(30,1,30,"#2f3742"),s.rect(5,1,22,3,"#363f4c"),s.rect(5,28,22,3,"#363f4c"),s.rect(5,4,10,24,a.panel),s.rect(17,4,10,24,a.panel),s.hline(5,4,10,a.panelHi),s.vline(5,4,24,a.panelHi),s.hline(17,4,10,a.panelHi),s.vline(17,4,24,a.panelHi),s.hline(5,27,10,a.panelLo),s.vline(14,4,24,a.panelLo),s.hline(17,27,10,a.panelLo),s.vline(26,4,24,a.panelLo),a.hazard)for(let c=5;c<=8;c++)for(let l=6;l<=25;l++){if(l===15||l===16)continue;let d=l+c>>2&1;s.px(l,c,d===0?"#e6b32e":"#1e232b"),s.px(l,31-c,d===0?"#e6b32e":"#1e232b")}else s.rect(6,6,8,3,a.stripe),s.rect(18,6,8,3,a.stripe),s.rect(6,23,8,3,a.stripe),s.rect(18,23,8,3,a.stripe);n?(s.rect(7,10,6,12,"rgba(110, 212, 245, 0.72)"),s.rect(19,10,6,12,"rgba(110, 212, 245, 0.72)"),s.box(6,9,8,14,"#2b3542"),s.box(18,9,8,14,"#2b3542"),s.px(8,12,"#e8faff"),s.px(9,11,"#e8faff"),s.px(20,12,"#e8faff"),s.px(21,11,"#e8faff")):a.medicalCross?(s.rect(11,14,10,4,"#2ca6a4"),s.rect(14,11,4,10,"#2ca6a4")):(s.box(7,11,6,10,a.panelLo),s.box(19,11,6,10,a.panelLo)),s.rect(15,3,2,26,"#1a2029"),s.rect(15,13,2,6,a.led),s.px(15,14,"#d6ffe4"),s.rect(2,14,2,4,a.led),s.rect(28,14,2,4,a.led)}function Sd(r,e){let n=Le(r,e===4||e===8?4:1);n.box(0,0,32,32,"#24191b"),n.rect(1,1,30,5,"#b83832"),n.rect(1,26,30,5,"#b83832"),n.rect(1,1,4,30,"#992c27"),n.rect(27,1,4,30,"#992c27"),n.rect(5,6,22,4,"#5d6672"),n.rect(5,22,22,4,"#5d6672"),n.hline(5,6,22,"#e6b32e"),n.hline(5,25,22,"#e6b32e"),n.rect(2,14,2,4,"#ff6b35"),n.rect(28,14,2,4,"#ff6b35")}var po={computer:{bg:"#10323c",fg:"#46d8d0",hi:"#a8fff8",led:"#3de678"},computer_comms:{bg:"#0e2f56",fg:"#48c9ff",hi:"#b8f0ff",led:"#48c9ff"},computer_crew:{bg:"#0d3824",fg:"#3df288",hi:"#b5ffd4",led:"#3df288"},computer_sec:{bg:"#42141a",fg:"#ff5c66",hi:"#ffb8bd",led:"#ff5c66"},computer_eng:{bg:"#3b290c",fg:"#ffc845",hi:"#fff0b3",led:"#ffc845"}};function Md(r,e,t){let n=Le(r),i=Ft(t),a=po[e]??po.computer;if(n.rect(4,26,24,4,"rgba(8, 12, 20, 0.42)"),i===2){n.rect(4,3,24,25,"#1d232c"),n.rect(5,4,22,5,"#8390a1"),n.hline(5,4,22,"#a3b0c2"),n.rect(5,9,22,12,"#39424f"),n.rect(6,10,20,10,"#19202a"),n.rect(7,11,18,8,a.bg),e==="computer_crew"?(n.hline(8,15,3,a.fg),n.px(11,14,a.hi),n.px(12,12,a.hi),n.px(13,16,a.fg),n.px(14,15,a.fg),n.hline(15,15,4,a.fg),n.px(19,13,a.hi),n.px(20,16,a.fg),n.hline(21,15,3,a.fg),n.hline(8,12,4,"#24a85a"),n.hline(8,17,10,"#24a85a")):e==="computer_comms"?(n.hline(8,12,16,a.hi),n.hline(8,14,11,a.fg),n.hline(8,16,14,a.fg),n.rect(21,14,3,4,a.hi)):(n.hline(8,12,12,a.hi),n.hline(8,14,15,a.fg),n.hline(8,16,9,a.fg),n.hline(8,18,13,a.fg)),n.rect(5,21,22,6,"#677485"),n.hline(5,21,22,"#8794a6");for(let o=7;o<=21;o+=2)n.px(o,23,"#2b333f"),n.px(o,25,"#2b333f");n.px(24,23,a.led),n.px(24,25,"#ff5c5c")}else if(i===1){n.rect(4,3,24,25,"#1d232c"),n.rect(5,4,22,3,a.fg),n.rect(5,7,22,20,"#6c7888"),n.hline(5,7,22,"#92a0b2"),n.rect(7,10,18,13,"#546070");for(let o=12;o<=20;o+=2)n.hline(9,o,14,"#2b333f");n.rect(5,24,22,3,"#495463")}else if(i===4){n.rect(4,4,24,24,"#1d232c"),n.rect(5,5,13,22,"#738091"),n.hline(5,5,13,"#99a7b8"),n.vline(5,5,22,"#8c99ab");for(let o=9;o<=21;o+=3)n.hline(7,o,7,"#4b5666");n.rect(18,7,5,18,"#252d38"),n.rect(19,9,4,14,a.bg),n.vline(20,10,12,a.fg),n.vline(21,11,8,a.hi),n.rect(23,8,4,16,"#667384");for(let o=10;o<=21;o+=2)n.px(25,o,"#2b333f");n.px(25,23,a.led)}else{n.rect(4,4,24,24,"#1d232c"),n.rect(14,5,13,22,"#738091"),n.hline(14,5,13,"#99a7b8");for(let o=9;o<=21;o+=3)n.hline(18,o,7,"#4b5666");n.rect(9,7,5,18,"#252d38"),n.rect(9,9,4,14,a.bg),n.vline(11,10,12,a.fg),n.vline(10,11,8,a.hi),n.rect(5,8,4,16,"#667384");for(let o=10;o<=21;o+=2)n.px(6,o,"#2b333f");n.px(6,23,a.led)}}function Pd(r,e,t){let n=Le(r),i=Ft(t),a=e?"#35537a":"#515f70",o=e?"#4b71a3":"#6c7c91",s=e?"#233956":"#3a4554",c=e?"#2a313c":"#8896a8",l="#1a2029";n.rect(8,24,16,4,"rgba(8, 12, 20, 0.38)"),e?(n.rect(8,22,3,3,"#272e38"),n.rect(21,22,3,3,"#272e38"),n.rect(14,24,4,3,"#272e38"),n.rect(10,21,12,2,"#4b5563")):(n.rect(9,21,2,6,"#626e7e"),n.rect(21,21,2,6,"#626e7e"),n.px(9,26,l),n.px(21,26,l)),n.rect(8,11,16,12,l),n.rect(9,12,14,10,a),n.hline(9,12,14,o),n.hline(9,21,14,s),e&&(i===1||i===2?(n.rect(6,12,3,10,l),n.rect(7,13,1,8,"#4b5769"),n.rect(23,12,3,10,l),n.rect(24,13,1,8,"#4b5769")):(n.rect(10,9,12,3,l),n.rect(11,10,10,1,"#4b5769"),n.rect(10,21,12,3,l),n.rect(11,22,10,1,"#4b5769"))),i===1?(n.rect(8,18,16,6,l),n.rect(9,19,14,4,s),n.hline(9,19,14,o),n.hline(10,22,12,c)):i===2?(n.rect(8,5,16,8,l),n.rect(9,6,14,6,a),n.hline(9,6,14,o),n.hline(9,11,14,s),e&&n.rect(12,4,8,3,o)):i===4?(n.rect(6,7,6,16,l),n.rect(7,8,4,14,a),n.vline(7,8,14,o),n.vline(10,8,14,s)):(n.rect(20,7,6,16,l),n.rect(21,8,4,14,a),n.vline(21,8,14,o),n.vline(24,8,14,s))}function Td(r,e){let t=Le(r),n=(e&1)!==0,i=(e&2)!==0,a=(e&4)!==0,o=(e&8)!==0,s=o?0:2,c=a?32:30,l=n?0:3,d=i?32:25;i||(t.rect(s+1,28,c-s-2,3,"rgba(8, 12, 20, 0.36)"),o||(t.rect(s+1,25,3,5,"#242c36"),t.vline(s+2,25,4,"#6f7d8f")),a||(t.rect(c-4,25,3,5,"#242c36"),t.vline(c-3,25,4,"#6f7d8f"))),t.rect(s,l,c-s,d-l,"#99a7b7"),t.hline(s+3,Math.min(d-4,l+5),Math.max(0,c-s-6),"#a6b4c4"),t.hline(s+4,Math.min(d-3,l+11),Math.max(0,c-s-9),"#8f9dad"),n||(t.hline(s,l,c-s,"#242c36"),t.hline(o?0:s+1,l+1,(a?32:c-1)-(o?0:s+1),"#c4d0de")),o||(t.vline(s,l,d-l,"#242c36"),t.vline(s+1,n?0:l+1,(i?32:d-1)-(n?0:l+1),"#b5c2d1")),a||(t.vline(c-1,l,d-l,"#242c36"),t.vline(c-2,n?0:l+1,(i?32:d-1)-(n?0:l+1),"#758394")),i||(t.hline(s+(o?0:1),d-3,c-s-(o?0:1)-(a?0:1),"#728091"),t.rect(s,d-2,c-s,2,"#596575"),t.hline(s,d,c-s,"#242c36"),o||t.vline(s,d-2,3,"#242c36"),a||t.vline(c-1,d-2,3,"#242c36"))}function Ld(r,e){let t=Le(r,Ft(e));t.rect(6,2,20,8,"rgba(255, 244, 184, 0.22)"),t.rect(8,3,16,5,"rgba(255, 248, 204, 0.34)"),t.rect(7,0,18,5,"#252c36"),t.rect(8,0,3,4,"#677586"),t.rect(21,0,3,4,"#677586"),t.rect(10,1,12,3,"#fff4b8"),t.hline(11,2,10,"#ffffff")}function _d(r,e){let t=Le(r,Ft(e));t.rect(7,1,18,14,"#1d232c"),t.rect(8,2,16,12,"#808d9e"),t.hline(8,2,16,"#a6b3c4"),t.hline(8,13,16,"#576373"),t.rect(10,4,12,5,"#1d2733"),t.rect(11,5,2,2,"#3de678"),t.rect(15,5,2,2,"#4ab8ff"),t.rect(19,5,2,2,"#ffd24a"),t.rect(10,10,8,2,"#394452"),t.rect(19,10,3,2,"#3de678")}function Cd(r,e){let t=Le(r,Ft(e));t.rect(9,1,14,11,"#1d232c"),t.rect(10,2,12,9,"#9aa8b8"),t.rect(11,4,10,4,"#153242"),t.hline(12,5,8,"#4cc9f0"),t.px(12,9,"#3de678"),t.px(15,9,"#4cc9f0")}function Ed(r,e){let t=Le(r,Ft(e));t.rect(10,1,12,11,"#261518"),t.rect(11,2,10,9,"#c4353c"),t.rect(13,4,6,5,"#e6eef5"),t.hline(14,6,4,"#c4353c"),t.px(18,3,"#ffd24a")}function Ad(r,e){let t=Le(r),n="#7b8899",i="#9aa7b8",a="#556170",o="#475261",s="#3de678";e==="closet_medical"?(n="#dce6ee",i="#f2f7fa",a="#adbcc9",o="#2ca6a4"):e==="closet_command"?(n="#2f5da8",i="#487ed1",a="#1f3f75",o="#e0b84c"):e==="closet_engineering"?(n="#c99224",i="#e8b446",a="#8c6211",o="#2f3540"):e==="closet_security"&&(n="#ad3036",i="#d44a50",a="#731c20",o="#2d333d",s="#ffaa33"),t.rect(5,27,22,3,"rgba(8, 12, 20, 0.42)"),t.rect(6,3,20,26,"#1b212a"),t.rect(7,4,18,24,n),t.hline(7,4,18,i),t.vline(7,4,24,i),t.hline(7,27,18,a),t.vline(24,4,24,a),t.hline(10,7,12,a),t.hline(10,9,12,a),t.hline(10,11,12,a),t.rect(7,14,18,3,o),t.vline(21,5,22,a),t.rect(19,18,2,5,"#dce6f2"),t.px(19,18,"#ffffff"),t.rect(10,19,2,2,s)}function Id(r){let e=Le(r);e.rect(4,26,24,3,"rgba(8, 12, 20, 0.42)"),e.rect(4,6,24,22,"#1c222b"),e.rect(5,7,22,20,"#6d7a8a"),e.hline(5,7,22,"#92a0b2"),e.rect(7,10,18,14,"#546070"),e.hline(7,14,18,"#3e4856"),e.hline(7,19,18,"#3e4856"),e.rect(13,12,6,3,"#d9a226")}function Dd(r){let e=Le(r);e.rect(4,27,24,3,"rgba(8, 12, 20, 0.42)"),e.rect(5,2,22,27,"#1a2029"),e.rect(6,3,20,25,"#3b5678"),e.hline(6,3,20,"#5e82ad"),e.rect(8,5,16,3,"#4cc9f0"),e.hline(9,6,14,"#d4f7ff"),e.rect(7,9,13,12,"#152536"),e.box(7,9,13,12,"#24364a");let t=[["#ff5c66","#ffd24a","#4cc9f0","#3de678"],["#4cc9f0","#ff9442","#e8eef5","#ff5c66"],["#3de678","#ffd24a","#a66cff","#4cc9f0"]];for(let n=0;n<3;n++){let i=10+n*4;e.hline(8,i+2,11,"#4e6278");for(let a=0;a<4;a++)e.rect(8+a*3,i,2,2,t[n][a])}e.rect(21,9,4,12,"#263447"),e.px(22,11,"#3de678"),e.px(22,13,"#ffd24a"),e.rect(22,16,2,3,"#8a99ad"),e.rect(8,23,12,4,"#1c2430"),e.hline(9,24,10,"#4e5d70")}function Rd(r){let e=Le(r);e.rect(5,27,22,3,"rgba(8, 12, 20, 0.36)"),e.rect(5,3,22,25,"#1e252e"),e.rect(6,4,20,23,"#8a96a6"),e.hline(6,4,20,"#aebbc9"),e.rect(7,6,18,20,"#e6eef5"),e.rect(9,7,14,5,"#ffffff"),e.hline(9,11,14,"#c0cedb"),e.box(8,6,16,6,"#c8d5e2"),e.rect(7,13,18,13,"#2f7e9c"),e.hline(7,13,18,"#d4e2ec"),e.hline(7,14,18,"#47a3c4"),e.hline(7,24,18,"#215c73"),e.vline(24,14,12,"#215c73"),e.rect(6,25,20,2,"#6c7888")}function zd(r){let e=Le(r);e.rect(3,27,26,3,"rgba(8, 12, 20, 0.44)"),e.rect(3,3,26,25,"#1a2029"),e.rect(4,4,24,23,"#546070"),e.hline(4,4,24,"#7a8899");for(let t=6;t<=14;t+=3)e.rect(t,7,2,16,"#c97a2b"),e.vline(t,7,16,"#eb9d49");e.rect(18,7,8,16,"#1a222c"),e.rect(20,9,4,3,"#3de678"),e.rect(20,13,4,3,"#ffd24a"),e.rect(20,17,4,3,"#ff9442"),e.rect(6,24,20,2,"#d9a226")}function Bd(r,e){let t=Le(r,Ft(e));t.rect(9,10,14,14,"#1c222b"),t.rect(10,11,12,12,"#6a7686"),t.rect(12,13,8,8,"#c97a2b"),t.rect(14,15,4,4,"#f2c94c"),t.rect(14,4,4,7,"#8a96a6")}function ho(r,e){let t=Le(r),n=e?"#ef476f":"#4cc9f0",i=e?"#8c1d38":"#1d6e8a";t.rect(7,7,18,18,"#1e252e"),t.rect(8,8,16,16,"#788596"),t.box(8,8,16,16,n),t.rect(10,10,12,12,"#242c38");for(let a=11;a<=20;a+=3)t.hline(11,a,10,"#5e6b7c"),t.hline(11,a+1,10,i);t.px(9,9,"#e8f8ff")}function Od(r){let e=Le(r);e.rect(5,26,22,3,"rgba(8, 12, 20, 0.4)"),e.rect(6,5,20,22,"#1c222b"),e.rect(7,6,18,20,"#687a8c"),e.hline(7,6,18,"#8da2b8"),e.rect(9,9,14,7,"#1e2630"),e.hline(10,10,12,"#3a4859"),e.rect(10,19,12,4,"#d9a226"),e.hline(11,21,10,"#242930"),e.rect(20,7,2,2,"#3de678")}function Vd(r,e,t){let n=Le(r),i=e.split("-").map(d=>Number(d.trim())).filter(d=>Number.isInteger(d)&&d>=0&&d<=10),a=i.length>0?i:[4,8],o="#1b2029",s=ko(t,.68),c=So(t,.45),l=(d,h)=>{let f=Math.floor(d/2),b=15-f;n.rect(b,b,d,d,h);for(let x=0;x<a.length;x++){let k=a[x];if(k===0)n.rect(b-1,b-1,d+2,d+2,h);else if(k===1)n.rect(b,0,d,15+f+1,h);else if(k===2)n.rect(b,b,d,32-b,h);else if(k===4)n.rect(b,b,32-b,d,h);else if(k===8)n.rect(0,b,15+f+1,d,h);else{let P=k&4?1:-1,v=k&2?1:-1;for(let T=0;T<=16;T++)n.rect(15+P*T-f,15+v*T-f,d,d,h)}}};l(5,o),l(3,s),l(2,t),l(1,c)}function Hd(r){if(r.startsWith("#"))return r;switch(r){case"supply":return"#4cc9f0";case"scrubbers":return"#ef476f";case"orange":return"#f59e0b";case"yellow":return"#f2c94c";case"cyan":return"#38d9e8";case"blue":return"#4a9eff";case"red":return"#e85454";case"green":return"#4ad982";case"purple":return"#a66cff";default:return"#74b88a"}}function jd(r,e){return r==="manifold4w"?15:r==="manifold"?15&~Ft(e):e===5||e===6||e===9||e===10?e:e===4||e===8?12:3}function $d(r,e,t,n,i){let a=Le(r),o=Hd(e),s="#18202b",c=ko(o,.58),l=So(o,.48),h=(Math.max(1,Math.min(5,n))-3)*6,f=15+h,b=15+h,x=jd(t,i),k=(x&1)!==0,P=(x&2)!==0,v=(x&4)!==0,T=(x&8)!==0,L=(y,w,C=0)=>{let M=f-Math.floor(y/2)+C,_=b-Math.floor(y/2)+C;a.rect(M,_,y,y,w),k&&a.rect(M,0,y,_+y,w),P&&a.rect(M,_,y,32-_,w),T&&a.rect(0,_,M+y,y,w),v&&a.rect(M,_,32-M,y,w)};L(6,s),L(4,c),L(3,o),L(1,l,0),k&&b>4&&a.rect(f-3,2,6,2,c),P&&b<27&&a.rect(f-3,28,6,2,c),T&&f>4&&a.rect(2,b-3,2,6,c),v&&f<27&&a.rect(28,b-3,2,6,c)}function Nd(r,e){if(r==="junction")switch(Ft(e)){case 1:return 7;case 2:return 11;case 4:return 14;case 8:return 13}return e===5||e===6||e===9||e===10?e:e===4||e===8?12:3}function Fd(r,e,t){let n=Le(r),i=Nd(e,t),a=(i&1)!==0,o=(i&2)!==0,s=(i&4)!==0,c=(i&8)!==0,l=(f,b,x=0)=>{let k=16-Math.floor(f/2)+x;n.rect(k,k,f,f,b),a&&n.rect(k,0,f,k+f,b),o&&n.rect(k,k,f,32-k,b),c&&n.rect(0,k,k+f,f,b),s&&n.rect(k,k,32-k,f,b)};l(9,"#22272f"),l(7,"#505863"),l(5,"#6f7885"),l(2,"#929cab",-1);let d=f=>{n.rect(11,f,10,3,"#252a33"),n.rect(12,f+1,8,1,"#9a7254"),n.px(12,f+1,"#c49c7c"),n.px(19,f+1,"#634834")},h=f=>{n.rect(f,11,3,10,"#252a33"),n.rect(f+1,12,1,8,"#9a7254"),n.px(f+1,12,"#c49c7c"),n.px(f+1,19,"#634834")};a&&d(3),o&&d(26),c&&h(3),s&&h(26),e==="trunk"&&(n.rect(10,10,12,12,"#22272f"),n.rect(11,11,10,10,"#8a664b"),n.rect(13,13,6,6,"#363e4a"),n.px(12,12,"#c49c7c"),n.px(19,12,"#c49c7c"),n.px(12,19,"#c49c7c"),n.px(19,19,"#c49c7c"))}function Zd(r,e,t){let n=Le(r),i=Ft(t),a="#7e8c9c",o="#9aa8ba",s="#566270";e==="human_command"?(a="#2c5aa0",o="#4478c9",s="#1c3b6b"):e==="human_medical"?(a="#d8e4ed",o="#f0f7fc",s="#a8b8c7"):e==="human_eng"?(a="#d49b28",o="#f0bc4d",s="#8f6514"):e==="human_sec"&&(a="#b33036",o="#d94c52",s="#751b1f");let c="#f0c4a0",l="#d4a17d",d="#4a3222",h="#694934",f="#181d26";n.rect(10,27,12,3,"rgba(8, 12, 20, 0.42)"),n.rect(11,3,10,9,f),n.rect(12,4,8,7,c),n.hline(12,10,8,l),i===2?(n.rect(12,4,8,3,d),n.hline(13,4,5,h),n.px(12,7,d),n.px(19,7,d),n.px(14,8,"#1b2430"),n.px(17,8,"#1b2430")):i===1?(n.rect(12,4,8,6,d),n.hline(13,4,6,h)):i===4?(n.rect(12,4,8,3,d),n.rect(12,6,3,4,d),n.px(18,8,"#1b2430")):(n.rect(12,4,8,3,d),n.rect(17,6,3,4,d),n.px(13,8,"#1b2430")),n.rect(10,11,12,10,f),n.rect(11,12,10,8,a),n.hline(11,12,10,o),n.vline(11,12,8,o),n.vline(20,12,8,s),n.rect(14,12,4,2,"#dbe6f2"),i===2&&n.rect(17,14,2,2,"#ffd24a"),n.rect(8,12,3,8,f),n.rect(9,13,1,5,a),n.px(9,18,c),n.rect(21,12,3,8,f),n.rect(22,13,1,5,s),n.px(22,18,c),n.rect(11,19,10,2,"#2c333f"),n.rect(15,19,2,2,"#e0b84c"),n.rect(11,21,10,5,f),n.rect(12,21,3,4,a),n.rect(17,21,3,4,s),n.vline(15,21,5,f),n.vline(16,21,5,f),n.rect(11,25,5,4,f),n.rect(12,26,3,2,"#2f3745"),n.px(12,26,"#546072"),n.rect(16,25,5,4,f),n.rect(17,26,3,2,"#2f3745"),n.px(17,26,"#546072")}function Wd(r,e,t){let n=Le(r,Ft(t));if(e==="decal_hazard"){for(let a=1;a<=5;a++)for(let o=0;o<32;o++){let s=o+a>>2&1;n.px(o,a,s===0?"rgba(230, 179, 46, 0.90)":"rgba(28, 32, 40, 0.85)")}n.hline(0,6,32,"rgba(20, 24, 30, 0.72)");return}let i="rgba(230, 179, 46, 0.85)";e==="decal_blue"?i="rgba(64, 140, 232, 0.85)":e==="decal_teal"?i="rgba(44, 178, 176, 0.85)":e==="decal_red"&&(i="rgba(218, 66, 74, 0.85)"),n.rect(0,1,32,4,i),n.hline(0,5,32,"rgba(20, 26, 36, 0.45)")}function Xd(r,e){let t=Le(r),n=e==="landmark_start",i=n?"#3df288":e==="spawner"?"#c078ff":"#4cc9f0";t.rect(4,4,24,24,"rgba(14, 24, 40, 0.74)"),t.box(4,4,24,24,i),t.rect(2,2,4,1,i),t.rect(2,2,1,4,i),t.rect(26,2,4,1,i),t.rect(29,2,1,4,i),t.rect(2,29,4,1,i),t.rect(2,26,1,4,i),t.rect(26,29,4,1,i),t.rect(29,26,1,4,i),n?(t.hline(12,10,8,"#e6fff0"),t.rect(11,11,2,4,"#e6fff0"),t.hline(12,15,8,"#e6fff0"),t.rect(19,16,2,4,"#e6fff0"),t.hline(12,20,8,"#e6fff0")):(t.hline(9,16,4,i),t.hline(19,16,4,i),t.vline(16,9,4,i),t.vline(16,19,4,i),t.rect(14,14,4,4,"#eef6ff"))}function ve(r){if(typeof document>"u"||typeof document.createElement!="function")return;let e=document.createElement("canvas");e.width=32,e.height=32;let t=null;try{t=e.getContext("2d")}catch{return}if(t)return t.imageSmoothingEnabled=!1,r(t),{source:e,sx:0,sy:0,sw:32,sh:32,width:32,height:32,u0:0,v0:0,u1:1,v1:1}}function Gd(r,e,t){if(r===Dt){if(e==="space"||e.startsWith("space:"))return ve(i=>hd(i,e));if(e==="floor_iron")return ve(fd);if(e==="floor_dark")return ve(md);if(e==="floor_white")return ve(bd);if(e==="floor_plating")return ve(gd);if(e==="floor_hazard")return ve(vd);if(e==="floor_engine")return ve(yd);if(e==="floor_catwalk")return ve(i=>co(i,!1));let n=/^(r?wall)-(\d+)$/.exec(e);if(n){let i=n[1]==="rwall",a=Number(n[2])&15;return ve(o=>wd(o,a,i))}return}if(r===Ie){if(e==="grille")return ve(Po);if(e==="lattice")return ve(xd);if(e==="catwalk")return ve(i=>co(i,!0));if(e==="window")return ve(i=>Va(i,!1,!1));if(e==="window_reinforced")return ve(i=>Va(i,!0,!1));if(e==="window_spawner")return ve(i=>Va(i,!0,!0));if(e==="firedoor")return ve(i=>Sd(i,t));if(e.startsWith("airlock"))return ve(i=>kd(i,e,t));if(e.startsWith("computer"))return ve(i=>Md(i,e,t));if(e==="chair"||e==="chair_office")return ve(i=>Pd(i,e==="chair_office",t));let n=/^table-(\d+)$/.exec(e);if(n){let i=Number(n[1])&15;return ve(a=>Td(a,i))}return e==="light"?ve(i=>Ld(i,t)):e==="apc"?ve(i=>_d(i,t)):e==="airalarm"?ve(i=>Cd(i,t)):e==="firealarm"?ve(i=>Ed(i,t)):e==="crate"?ve(Id):e.startsWith("closet")?ve(i=>Ad(i,e)):e==="vending"?ve(Dd):e==="bed"?ve(Rd):e==="smes"?ve(zd):e==="power_terminal"?ve(i=>Bd(i,t)):e==="vent_pump"?ve(i=>ho(i,!1)):e==="vent_scrubber"?ve(i=>ho(i,!0)):e==="disposal_bin"?ve(Od):e.startsWith("decal_")?ve(i=>Wd(i,e,t)):e==="landmark"||e==="landmark_start"||e==="spawner"?ve(i=>Xd(i,e)):void 0}if(r===zn){if(e.startsWith("cable:")){let n=e.slice(6),i=n.lastIndexOf(":"),a=i>=0?n.slice(0,i):n,o=i>=0?n.slice(i+1):"#f2c94c";return ve(s=>Vd(s,a,o))}if(e.startsWith("pipe:")){let n=e.split(":"),i=n[1]||"general",a=n[2]||"smart",o=Number(n[3])||2;return ve(s=>$d(s,i,a,o,t))}if(e.startsWith("disposal:")){let n=e.slice(9)||"segment";return ve(i=>Fd(i,n,t))}return}if(r===Ri)return e.startsWith("human")?ve(n=>Zd(n,e,t)):void 0}function Yd(r,e){return r===Dt?!1:r===Ri?!0:r===zn?!e.startsWith("cable:"):r===Ie?e.startsWith("airlock")||e==="firedoor"||e.startsWith("computer")||e==="chair"||e==="chair_office"||e==="light"||e==="apc"||e==="airalarm"||e==="firealarm"||e==="power_terminal"||e.startsWith("decal_"):!1}function To(r){if(!rn(r.icon))return;let e=Yd(r.icon,r.state)?r.dir:2,t=`${r.icon}\0${r.state}\0${e}`;if(ri.has(t))return ri.get(t)??void 0;let n=Gd(r.icon,r.state,e);if(n){if(ri.size>=1024){let i=ri.keys().next().value;i!==void 0&&ri.delete(i)}ri.set(t,n)}return n}var Ud=typeof document<"u"?document.currentScript?.services?.api:void 0,ja=512,Do=48*1024*1024,Kd=8*1024*1024,qd=2048,$a=2048,Lo=6,_o=16384,Er=1024,Jd=25,Qd=32,eu={black:[0,0,0],white:[255,255,255],red:[255,0,0],green:[0,128,0],blue:[0,0,255],cyan:[0,255,255],aqua:[0,255,255],yellow:[255,255,0],orange:[255,165,0],purple:[128,0,128],pink:[255,192,203],gray:[128,128,128],grey:[128,128,128],silver:[192,192,192],gold:[255,215,0],teal:[0,128,128],lime:[0,255,0],maroon:[128,0,0],navy:[0,0,128],olive:[128,128,0],fuchsia:[255,0,255],magenta:[255,0,255],brown:[165,42,42],darkred:[139,0,0],darkgreen:[0,100,0],darkblue:[0,0,139],darkgray:[169,169,169],darkgrey:[169,169,169],lightgray:[211,211,211],lightgrey:[211,211,211],lightblue:[173,216,230],lightgreen:[144,238,144],indigo:[75,0,130],violet:[238,130,238],coral:[255,127,80],crimson:[220,20,60],turquoise:[64,224,208],tan:[210,180,140],beige:[245,245,220]},Co={NORTH:1,SOUTH:2,EAST:4,WEST:8,NORTHEAST:5,SOUTHEAST:6,NORTHWEST:9,SOUTHWEST:10},Ro=new Set(Oa);function an(r){return r<0?0:r>1?1:r}function Bi(r){let e=r.trim();return!e||e==="null"?null:e.length>=2&&(e.startsWith('"')&&e.endsWith('"')||e.startsWith("'")&&e.endsWith("'"))?e.slice(1,-1).replace(/\\(["'\\])/g,"$1"):e}function Lr(r){if(!r)return"";let e=Bi(r)??"";return e=e.trim().replace(/\\/g,"/").replace(/^\.\//,"").replace(/^\/+/,""),!e||e.length>512||/[\0-\x1f\x7f:%?#]/.test(e)||e.split("/").some(n=>!n||n==="."||n==="..")?"":e}function Pn(r){let e=r.trim();if(!e||e==="null")return;let t=Number(e);return Number.isFinite(t)?t:void 0}function tu(r){let e=r.trim();if(!e)return;let t=e.toUpperCase();if(t in Co)return Co[t];let n=Number(e);if(Number.isInteger(n)&&Ro.has(n))return n}function nu(r){let e=r.path||"";return r.kind==="area"||e.startsWith("/area")?1:r.kind==="turf"||e.startsWith("/turf")?2:r.kind==="mob"||e.startsWith("/mob")?4:/\/(effect\/decal|effect\/turf_decal)(\/|$)/i.test(e)?2.04:/\/(disposalpipe|disposal_pipe|disposal_pipes|disposals?\/pipe)/i.test(e)?2.35:/\/(atmospherics\/pipe|atmospherics\/components|pipe|pipes)(\/|$)/i.test(e)?2.4:/\/(cable|wire|wiring)(\/|$)/i.test(e)?2.44:/\/(effect\/mapping_helpers|effect\/spawner|effect\/abstract|effect\/landmark|effect\/trigger|effect\/light_emitter)(\/|$)/i.test(e)?10:3}function Eo(r,e){let t=e!==void 0&&Number.isFinite(e)?an(e/255):1;if(r==null)return[1,1,1,t];let n=Bi(String(r));if(!n)return[1,1,1,t];let i=n.trim().toLowerCase();if(!i||i==="null"||i==="none")return[1,1,1,t];if(i.startsWith("#")){let s=i.slice(1);if(s.length===3&&/^[0-9a-f]{3}$/.test(s)){let c=parseInt(s[0],16)/15,l=parseInt(s[1],16)/15,d=parseInt(s[2],16)/15;return[c,l,d,t]}if(s.length===4&&/^[0-9a-f]{4}$/.test(s)){let c=parseInt(s[0],16)/15,l=parseInt(s[1],16)/15,d=parseInt(s[2],16)/15,h=parseInt(s[3],16)/15;return[c,l,d,an(h*t)]}if(s.length===6&&/^[0-9a-f]{6}$/.test(s)){let c=parseInt(s.slice(0,2),16)/255,l=parseInt(s.slice(2,4),16)/255,d=parseInt(s.slice(4,6),16)/255;return[c,l,d,t]}if(s.length===8&&/^[0-9a-f]{8}$/.test(s)){let c=parseInt(s.slice(0,2),16)/255,l=parseInt(s.slice(2,4),16)/255,d=parseInt(s.slice(4,6),16)/255,h=parseInt(s.slice(6,8),16)/255;return[c,l,d,an(h*t)]}return[1,1,1,t]}let a=eu[i];if(a)return[a[0]/255,a[1]/255,a[2]/255,t];let o=/^rgba?\(\s*([+-]?\d+(?:\.\d+)?)\s*,\s*([+-]?\d+(?:\.\d+)?)\s*,\s*([+-]?\d+(?:\.\d+)?)(?:\s*,\s*([+-]?\d+(?:\.\d+)?))?\s*\)$/.exec(i);if(o){let s=an(Number(o[1])/255),c=an(Number(o[2])/255),l=an(Number(o[3])/255),d=1;if(o[4]!==void 0){let h=Number(o[4]);d=h>1?an(h/255):an(h)}return[s,c,l,an(d*t)]}return[1,1,1,t]}function ai(r,e){if(!r||!e)return;let t=r.types;if(!t)return;let n=e.trim();if(!n)return;let i=t[n];if(i)return i;for(;;){let a=n.lastIndexOf("/");if(a<=0)break;n=n.slice(0,a);let o=t[n];if(o)return o}}function iu(r){return typeof ImageBitmap<"u"&&r instanceof ImageBitmap}function Kt(r){if(iu(r))try{r.close()}catch{}else typeof HTMLImageElement<"u"&&r instanceof HTMLImageElement&&r.removeAttribute("src")}function Na(r,e="image/png"){let t=r.includes(",")?r.slice(r.indexOf(",")+1):r,n=atob(t),i=new Uint8Array(n.length);for(let a=0;a<n.length;a++)i[a]=n.charCodeAt(a);return new Blob([i],{type:e})}async function _r(r,e){if(e.throwIfAborted(),typeof createImageBitmap=="function"){let i=await createImageBitmap(r);return e.aborted&&(i.close(),e.throwIfAborted()),i}let t=URL.createObjectURL(r),n=new Image;try{return n.src=t,await n.decode(),e.throwIfAborted(),n}finally{URL.revokeObjectURL(t)}}function Cr(r){return typeof HTMLImageElement<"u"&&r instanceof HTMLImageElement?{w:r.naturalWidth||r.width,h:r.naturalHeight||r.height}:{w:r.width,h:r.height}}function ru(r,e){if(r===1)return 0;if(r===4){let t=io.indexOf(e);return t>=0?t:e&2?0:e&1?1:e&4?2:e&8?3:0}if(r===8){let t=Oa.indexOf(e);return t>=0?t:0}return 0}function Ao(r){if(!r||!Array.isArray(r.states))return!1;let{width:e,height:t,cols:n,rows:i,sheet_width:a,sheet_height:o}=r;return!(![e,t,n,i,a,o].every(s=>Number.isSafeInteger(s)&&s>0)||e>Er||t>Er||a>_o||o>_o||a*o>Do||n*e>a||i*t>o)}function Io(r){let e=new Map,t=[],n=new Set;for(let i of r){n.has(i.name)||(n.add(i.name),t.push(i.name));let a=e.get(i.name);(!a||a.movement&&!i.movement)&&e.set(i.name,i)}return{map:e,names:t}}var Ar=class{constructor(e,t){this._onInvalidate=e;this.apiClient=t??Ud}_onInvalidate;index;controller=new AbortController;apiClient;spritesCached=0;gagsCached=0;sheetPixels=0;gagsPixels=0;lastSheet;sheets=new Map;failedSheets=new Set;queuedSheets=new Set;viewportKey="";evictedSheets=new Set;evictedGags=new Set;sheetQueue=[];activeSheetLoads=0;bundleEndpointUnsupported=!1;gagsCache=new Map;gagsQueued=new Map;gagsInFlight=new Set;gagsFlushTimer;spriteResolveUnsupported=!1;watchers=new Set;evictionListeners=new Set;notifyScheduled=!1;setIndex(e){this.index=e,this.evictedSheets.clear(),this.evictedGags.clear(),this.scheduleNotify()}beginViewport(e){this.viewportKey!==e&&(this.viewportKey=e,this.evictedSheets.clear(),this.evictedGags.clear())}getIndex(){return this.index}resolveVisual(e){let t=ai(this.index,e.path),n=Lr(t?.icon),i=t?.icon_state??"",a=t?.icon_state!==void 0&&t?.icon_state!==null,o=t?.dir&&Ro.has(t.dir)?t.dir:2,s=t?.color,c=t?.alpha,l=t?.layer??nu(e),d=t?.plane??0,h=t?.pixel_x??0,f=t?.pixel_y??0,b=t?.pixel_w??0,x=t?.pixel_z??0,k=t?.invisibility??0,P=t?.greyscale_config,v=t?.greyscale_colors;if(e.vars&&e.vars.length>0)for(let C of e.vars){let M=C.key,_=C.value;switch(M){case"icon":n=Lr(_);break;case"icon_state":{i=Bi(_)??"",a=!0;break}case"dir":{let E=tu(_);E!==void 0&&(o=E);break}case"color":s=_.trim()==="null"?null:_;break;case"alpha":{let E=Pn(_);E!==void 0&&(c=E);break}case"layer":{let E=Pn(_);E!==void 0&&(l=E);break}case"plane":{let E=Pn(_);E!==void 0&&(d=E);break}case"pixel_x":{let E=Pn(_);E!==void 0&&(h=E);break}case"pixel_y":{let E=Pn(_);E!==void 0&&(f=E);break}case"pixel_w":{let E=Pn(_);E!==void 0&&(b=E);break}case"pixel_z":{let E=Pn(_);E!==void 0&&(x=E);break}case"invisibility":{let E=Pn(_);E!==void 0&&(k=E);break}case"greyscale_config":P=Bi(_);break;case"greyscale_colors":v=Bi(_);break;default:break}}!a&&t?.base_icon_state&&(i=t.base_icon_state);let T=P&&P.trim()&&P.trim()!=="null"?P.trim():null,L=v&&v.trim()&&v.trim()!=="null"?v.trim():null,y=to(s),w=!!(n&&!rn(n)&&this.failedSheets.has(n));if((!n||w)&&!T){let C=Mo(e);if(!C)return;C.plane=d,t?.layer!=null&&(C.layer=l),C.pixelX=h+b,C.pixelY=f+x,C.matrix=y;let M=Eo(s,c);return t?.color&&!e.vars?.some(_=>_.key==="color")?C.color=M:C.color[3]=M[3],C}return{icon:n,state:i,dir:o,color:Eo(s,c),matrix:y,layer:l,plane:d,pixelX:h+b,pixelY:f+x,invisibility:k,gagsConfig:T,gagsColors:L}}getSprite(e){if(this.controller.signal.aborted)return;if(rn(e.icon))return To(e);if(e.gagsConfig){let i=`${e.icon}\0${e.gagsConfig}\0${e.gagsColors??""}\0${e.state}\0${e.dir}`;if(this.gagsCache.has(i)){let a=this.gagsCache.get(i);if(a)return this.touchGagsLru(i,a),a}else this.enqueueGags({key:i,config:e.gagsConfig,colors:e.gagsColors??"",icon:e.icon,state:e.state,dir:e.dir})}let t=e.icon;if(!t)return;let n=this.sheets.get(t);if(!n){this.enqueueSheet(t);return}return n!==this.lastSheet&&(this.sheets.delete(t),this.sheets.set(t,n),this.lastSheet=n),this.extractSpriteFromSheet(n,e.state,e.dir)}hasSheetState(e,t){if(rn(e))return go(e,t);let n=Lr(e);if(!n)return!1;let i=this.sheets.get(n);if(!i){this.enqueueSheet(n);return}return i.stateMap.has(t)}getTypeThumbnail(e,t=2){let a={kind:ai(this.index,e)?.kind??(e.startsWith("/turf")?"turf":e.startsWith("/area")?"area":e.startsWith("/mob")?"mob":"obj"),path:e,vars:t!==2?[{key:"dir",value:String(t)}]:[]},o=this.resolveVisual(a);if(o)return this.getSprite(o)}getSheetStates(e){if(rn(e))return vo(e);let t=Lr(e);if(!t)return;let n=this.sheets.get(t);if(!n){this.enqueueSheet(t);return}return n.stateNames}getStats(){return{sheetsLoaded:this.sheets.size,spritesCached:this.spritesCached,gagsCached:this.gagsCached,pending:this.activeSheetLoads+this.sheetQueue.length+this.gagsQueued.size+this.gagsInFlight.size}}watch(e){return this.watchers.add(e),()=>{this.watchers.delete(e)}}onEvict(e){return this.evictionListeners.add(e),()=>{this.evictionListeners.delete(e)}}dispose(){this.controller.abort(),this.gagsFlushTimer!==void 0&&(clearTimeout(this.gagsFlushTimer),this.gagsFlushTimer=void 0),this.sheetQueue.length=0,this.queuedSheets.clear(),this.evictedSheets.clear(),this.evictedGags.clear(),this.failedSheets.clear(),this.gagsQueued.clear(),this.gagsInFlight.clear();for(let e of this.sheets.values())this.notifyEvict(e.image),Kt(e.image);this.sheets.clear(),this.lastSheet=void 0,this.sheetPixels=this.gagsPixels=this.spritesCached=this.gagsCached=0;for(let e of this.gagsCache.values())e&&(this.notifyEvict(e.source),Kt(e.source));this.gagsCache.clear(),this.watchers.clear(),this.evictionListeners.clear()}notifyEvict(e){for(let t of this.evictionListeners)try{t(e)}catch{}}scheduleNotify(){this.notifyScheduled||this.controller.signal.aborted||(this.notifyScheduled=!0,queueMicrotask(()=>{if(this.notifyScheduled=!1,!this.controller.signal.aborted){this._onInvalidate();for(let e of this.watchers)try{e()}catch{}}}))}extractSpriteFromSheet(e,t,n){let i=`${t}\0${n}`;if(e.sprites.has(i))return e.sprites.get(i)??void 0;e.sprites.size>=qd&&(e.sprites.delete(e.sprites.keys().next().value),this.spritesCached--),this.spritesCached++;let a=e.stateMap.get(t);if(!a&&t&&(a=e.stateMap.get(`${t}-0`)),!a&&t){let x=t.toLowerCase();for(let[k,P]of e.stateMap)if(k.toLowerCase()===x){a=P;break}}if(!a&&t===""&&e.meta.states.length===1&&(a=e.meta.states[0]),!a||a.frames<1){e.sprites.set(i,null);return}let o=a.dirs===8||a.dirs===4?a.dirs:1,s=ru(o,n),c=ro(a.first_slot,o,s,0),l=e.meta.cols*e.meta.rows;if(!Number.isSafeInteger(c)||c<0||c>=l){e.sprites.set(i,null);return}let d=ao(c,e.meta.cols,e.meta.width,e.meta.height),h=e.meta.sheet_width,f=e.meta.sheet_height,b={source:e.image,sx:d.x,sy:d.y,sw:d.width,sh:d.height,width:e.meta.width,height:e.meta.height,u0:d.x/h,v0:d.y/f,u1:(d.x+d.width)/h,v1:(d.y+d.height)/f};return e.sprites.set(i,b),b}enqueueSheet(e){this.controller.signal.aborted||this.sheets.has(e)||this.failedSheets.has(e)||this.queuedSheets.has(e)||this.queuedSheets.size>=ja||this.evictedSheets.size>=ja||this.evictedSheets.has(e)||(this.queuedSheets.add(e),this.activeSheetLoads<Lo?this.loadSheet(e):this.sheetQueue.push(e))}async loadSheet(e){this.activeSheetLoads++;let{signal:t}=this.controller;try{let n=await this.fetchSheetMetaAndImage(e,t);if(t.throwIfAborted(),!n){this.failedSheets.add(e),this.scheduleNotify();return}this.insertSheetLru(n),this.scheduleNotify()}catch{t.aborted||(this.failedSheets.add(e),this.scheduleNotify())}finally{if(this.queuedSheets.delete(e),this.activeSheetLoads--,!t.aborted&&this.sheetQueue.length>0&&this.activeSheetLoads<Lo){let n=this.sheetQueue.shift();this.loadSheet(n)}}}insertSheetLru(e){this.lastSheet=e;let t=e.meta.sheet_width*e.meta.sheet_height,n=this.sheets.get(e.path);for(n&&(this.sheets.delete(e.path),this.spritesCached-=n.sprites.size,this.sheetPixels-=n.meta.sheet_width*n.meta.sheet_height,this.notifyEvict(n.image),Kt(n.image));this.sheets.size>=ja||this.sheetPixels+t>Do;){let i=this.sheets.keys().next().value;if(i===void 0)break;let a=this.sheets.get(i);this.sheets.delete(i),this.evictedSheets.add(i),a&&(this.spritesCached-=a.sprites.size,this.sheetPixels-=a.meta.sheet_width*a.meta.sheet_height,this.notifyEvict(a.image),Kt(a.image))}this.sheetPixels+=t,this.sheets.set(e.path,e)}async fetchSheetMetaAndImage(e,t){if(!this.bundleEndpointUnsupported)try{let l=await this.apiRequest("atelier/dmi/bundle",{query:{path:e},signal:t});t.throwIfAborted();let d=l.meta??(l.states?{path:l.path??e,width:l.width??32,height:l.height??32,sheet_width:l.sheet_width??32,sheet_height:l.sheet_height??32,cols:l.cols??1,rows:l.rows??1,states:l.states}:void 0),h=l.png_base64??l.image_base64??l.data_url;if(Ao(d)&&typeof h=="string"&&h.length>0){let f=Na(h,"image/png"),b=await _r(f,t),x=Cr(b);if(x.w===d.sheet_width&&x.h===d.sheet_height){let{map:k,names:P}=Io(d.states);return{path:e,meta:d,image:b,stateMap:k,stateNames:P,sprites:new Map}}Kt(b)}}catch(l){if(t.aborted)throw l;let d=l?.status;(d===404||d===405||d===501)&&(this.bundleEndpointUnsupported=!0)}let[n,i]=await Promise.all([this.apiRequest("atelier/dmi/meta",{query:{path:e},signal:t,wrap:"meta"}),this.fetchImageBlob(e,t)]);if(t.throwIfAborted(),!Ao(n))return;let a=await _r(i,t),o=Cr(a);if(o.w!==n.sheet_width||o.h!==n.sheet_height){Kt(a);return}let{map:s,names:c}=Io(n.states);return{path:e,meta:n,image:a,stateMap:s,stateNames:c,sprites:new Map}}async apiRequest(e,t={}){if(this.apiClient)return this.apiClient.request(e,t);let n=new URLSearchParams;if(t.query)for(let[l,d]of Object.entries(t.query))d!==void 0&&n.set(l,String(d));let i=e.startsWith("/api/v1/")?e:`/api/v1/${e.replace(/^\/+/,"")}`,a=n.toString()?`${i}?${n.toString()}`:i,o=await fetch(a,{method:t.method??"GET",signal:t.signal,cache:"no-store",credentials:"same-origin",headers:{Accept:"application/json",...t.body?{"Content-Type":"application/json"}:{}},body:t.body?JSON.stringify(t.body):void 0});if(!o.ok){let l=new Error(`HTTP ${o.status}`);throw l.status=o.status,l}let s=await o.json(),c=s?.data??s;return t.wrap&&c&&typeof c=="object"&&t.wrap in c?c[t.wrap]:c}async fetchImageBlob(e,t){let n=this.apiClient?.token??"",i=this.apiClient?.bridgeToken??"",a=await fetch("/api/v1/atelier/dmi/image?path="+encodeURIComponent(e),{signal:t,cache:"no-store",redirect:"error",credentials:"same-origin",headers:{Accept:"image/png",...n?{Authorization:"Bearer "+n}:{},...i?{"X-DMRun-Token":i}:{}}});if(t.throwIfAborted(),a.status===401&&this.apiClient?.onUnauthorized(),!a.ok){let s=new Error(`HTTP ${a.status}`);throw s.status=a.status,s}let o=a.headers.get("content-type")??"";if(o&&!o.startsWith("image/png"))throw new Error("unexpected content-type for dmi/image");return a.blob()}touchGagsLru(e,t){this.gagsCache.delete(e),this.gagsCache.set(e,t)}insertGagsLru(e,t){if(this.controller.signal.aborted){t&&Kt(t.source);return}t&&(t.sw>Er||t.sh>Er)&&(Kt(t.source),t=null);let n=t?t.sw*t.sh:0,i=this.gagsCache.get(e);for(i&&(this.gagsCache.delete(e),this.gagsCached--,this.gagsPixels-=i.sw*i.sh,this.notifyEvict(i.source),Kt(i.source));this.gagsCache.size>=$a||this.gagsPixels+n>Kd;){let a=this.gagsCache.keys().next().value;if(a===void 0)break;let o=this.gagsCache.get(a);this.gagsCache.delete(a),this.evictedGags.add(a),o&&(this.gagsCached--,this.gagsPixels-=o.sw*o.sh,this.notifyEvict(o.source),Kt(o.source))}t&&this.gagsCached++,this.gagsPixels+=n,this.gagsCache.set(e,t)}enqueueGags(e){this.controller.signal.aborted||this.spriteResolveUnsupported||this.gagsCache.has(e.key)||this.gagsQueued.has(e.key)||this.gagsInFlight.has(e.key)||this.gagsQueued.size>=$a||this.evictedGags.size>=$a||this.evictedGags.has(e.key)||(this.gagsQueued.set(e.key,e),this.scheduleGags())}scheduleGags(){!this.controller.signal.aborted&&this.gagsQueued.size&&!this.gagsInFlight.size&&this.gagsFlushTimer===void 0&&(this.gagsFlushTimer=setTimeout(()=>{this.gagsFlushTimer=void 0,this.flushGagsQueue()},Jd))}async flushGagsQueue(){if(this.controller.signal.aborted||this.gagsQueued.size===0)return;let e=[];for(let[n,i]of this.gagsQueued)if(e.push(i),this.gagsQueued.delete(n),this.gagsInFlight.add(n),e.length>=Qd)break;let{signal:t}=this.controller;try{let n=await this.apiRequest("atelier/sprite/resolve",{method:"POST",body:{items:e.map(s=>({id:s.key,greyscale_config:s.config,greyscale_colors:s.colors||void 0,icon:s.icon||void 0,icon_state:s.state,dir:s.dir}))},signal:t});t.throwIfAborted();let i=Array.isArray(n)?n:n.results??n.items??n.sprites??[],a=new Map;for(let s=0;s<i.length;s++){let c=i[s],l=c.id??c.key??e[s]?.key;l&&a.set(l,c)}let o=!1;await Promise.all(e.map(async s=>{let c=a.get(s.key),l=c?.png_base64??c?.image_base64??c?.data_url;if(!l){this.insertGagsLru(s.key,null);return}try{let d=Na(l,"image/png"),h=await _r(d,t),f=Cr(h),b=c?.width||f.w,x=c?.height||f.h,k={source:h,sx:0,sy:0,sw:f.w,sh:f.h,width:b,height:x,u0:0,v0:0,u1:1,v1:1};this.insertGagsLru(s.key,k),o=!0}catch{this.insertGagsLru(s.key,null)}})),o&&this.scheduleNotify()}catch(n){if(!t.aborted){let i=n?.status;if(i===404||i===405||i===501){this.spriteResolveUnsupported=!0,this.gagsQueued.clear();let a=!1;for(let o of e){if(t.aborted)break;if(!o.config.toLowerCase().endsWith(".json")){this.insertGagsLru(o.key,null);continue}try{let s=o.colors.match(/#[0-9a-fA-F]{3,8}/g)??[],c=await this.apiRequest("atelier/gags/render",{method:"POST",body:{config_path:o.config,icon_state:o.state||void 0,icon_path:o.icon||void 0,colors:s,dir:o.dir,frame:0},signal:t});if(c?.png_base64){let l=Na(c.png_base64,"image/png"),d=await _r(l,t),h=Cr(d);this.insertGagsLru(o.key,{source:d,sx:0,sy:0,sw:h.w,sh:h.h,width:c.width||h.w,height:c.height||h.h,u0:0,v0:0,u1:1,v1:1}),a=!0;continue}}catch{}this.insertGagsLru(o.key,null)}a&&this.scheduleNotify()}else for(let a of e)this.insertGagsLru(a.key,null)}}finally{for(let n of e)this.gagsInFlight.delete(n.key);this.scheduleGags()}}};var zo=["area","turf","cables","pipes","disposals","decals","objects","mobs","helpers"],au=/\/(effect\/mapping_helpers|effect\/spawner|effect\/abstract|effect\/landmark|effect\/trigger|effect\/light_emitter)(\/|$)/i,su=/\/(effect\/decal|effect\/turf_decal)(\/|$)/i,ou=/\/(cable|wire|wiring)(\/|$)/i,lu=/\/(disposalpipe|disposal_pipe|disposal_pipes|disposals?\/pipe)/i,cu=/\/(atmospherics\/pipe|atmospherics\/components|pipe|pipes)(\/|$)/i,du=/(?:\/layer_?|[_-]l)([1-5])(?=\/|$)/i;function Bn(r={}){return{area:!0,turf:!0,cables:!0,pipes:!0,disposals:!0,decals:!0,objects:!0,mobs:!0,helpers:!1,...r}}function On(r={}){return{area:!1,turf:!1,cables:!1,pipes:!1,disposals:!1,decals:!1,objects:!1,mobs:!1,helpers:!1,...r}}function Vn(){return{1:!0,2:!0,3:!0,4:!0,5:!0}}function Bo(){return{visible:Bn(),locked:On(),pipeLayers:Vn(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]}}var uu={all:{visible:Bn({helpers:!0}),locked:On(),pipeLayers:Vn(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]},structure:{visible:Bn({area:!1,turf:!0,cables:!1,pipes:!1,disposals:!1,decals:!1,objects:!0,mobs:!1,helpers:!1}),locked:On(),pipeLayers:Vn(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]},atmos:{visible:Bn({area:!1,turf:!0,cables:!1,pipes:!0,disposals:!0,decals:!1,objects:!1,mobs:!1,helpers:!1}),locked:On(),pipeLayers:Vn(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]},power:{visible:Bn({area:!1,turf:!0,cables:!0,pipes:!1,disposals:!1,decals:!1,objects:!1,mobs:!1,helpers:!1}),locked:On(),pipeLayers:Vn(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]},areas:{visible:Bn({area:!0,turf:!0,cables:!1,pipes:!1,disposals:!1,decals:!1,objects:!1,mobs:!1,helpers:!1}),locked:On(),pipeLayers:Vn(),areaTint:!0,areaLabels:!0,includePaths:[],excludePaths:[]},playview:{visible:Bn({area:!1,turf:!0,cables:!0,pipes:!0,disposals:!0,decals:!0,objects:!0,mobs:!0,helpers:!1}),locked:On(),pipeLayers:Vn(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]}};function pu(r){return{visible:{...r.visible},locked:{...r.locked},pipeLayers:{...r.pipeLayers},areaTint:r.areaTint,areaLabels:r.areaLabels,includePaths:[...r.includePaths],excludePaths:[...r.excludePaths]}}function Oo(r,e){let t=pu(uu[r]);return e&&(t.locked={...e.locked}),t}function Vo(r,e){if(r.vars?.length)for(let t=r.vars.length-1;t>=0;t--){let n=r.vars[t];if(n.key===e){let i=Number(n.value.trim());return Number.isFinite(i)?i:void 0}}}function sn(r,e){let t=r.path||"";return r.kind==="area"||t==="/area"||t.startsWith("/area/")?"area":r.kind==="turf"||t==="/turf"||t.startsWith("/turf/")?"turf":r.kind==="mob"||t==="/mob"||t.startsWith("/mob/")?"mobs":au.test(t)?"helpers":su.test(t)?"decals":ou.test(t)?"cables":lu.test(t)?"disposals":cu.test(t)?"pipes":(Vo(r,"invisibility")??e?.invisibility??0)>=100?"helpers":"objects"}function Oi(r,e){let t=Vo(r,"piping_layer");if(t!==void 0&&Number.isInteger(t)&&t>=1&&t<=5)return t;let n=e?.piping_layer;if(typeof n=="number"&&Number.isInteger(n)&&n>=1&&n<=5)return n;let i=du.exec(r.path||"");if(i){let a=Number(i[1]);if(a>=1&&a<=5)return a}}function pt(r,e,t){let n=sn(r,t);if(!e.visible[n])return!1;if(n==="pipes"){let o=Oi(r,t);if(o!==void 0&&o>=1&&o<=5&&e.pipeLayers[o]===!1)return!1}let i=e.includePaths&&e.includePaths.length>0,a=e.excludePaths&&e.excludePaths.length>0;if(i||a){let o=(r.path||"").toLowerCase();if(i){let s=!1,c=!1;for(let l of e.includePaths){let d=l.trim().toLowerCase();if(d&&(s=!0,o.includes(d))){c=!0;break}}if(s&&!c)return!1}if(a)for(let s of e.excludePaths){let c=s.trim().toLowerCase();if(c&&o.includes(c))return!1}}return!0}function We(r,e,t){let n=sn(r,t);return!!e.locked[n]}function Ho(r){let e=2166136261;for(let t=0;t<r.length;t++)e=Math.imul(e^r.charCodeAt(t),16777619);return(e>>>0)%360}function Vi(r,e=.35){return`hsla(${Ho(r)}, 78%, 55%, ${e})`}function si(r,e=.35){let t=Ho(r)/60,n=.78,i=.55,a=(1-Math.abs(2*i-1))*n,o=a*(1-Math.abs(t%2-1)),s=i-a/2,c=0,l=0,d=0;return t<1?(c=a,l=o):t<2?(c=o,l=a):t<3?(l=a,d=o):t<4?(l=o,d=a):t<5?(c=o,d=a):(c=a,d=o),[c+s,l+s,d+s,e]}function Ir(r,e=""){let t=e.toLowerCase();switch(r){case"turf":return t.includes("space")||t.includes("openspace")||t.includes("open_space")?[.05,.08,.14,.35]:t.includes("wall")?[.36,.42,.52,1]:t.includes("plating")?[.28,.32,.38,1]:t.includes("floor")||t.includes("carpet")?[.46,.5,.56,1]:t.includes("lava")?[.85,.32,.12,1]:t.includes("water")||t.includes("chasm")?[.14,.3,.52,1]:[.3,.35,.42,1];case"cables":return[.98,.75,.25,.85];case"pipes":return[.25,.82,.96,.85];case"disposals":return[.68,.52,.38,.85];case"decals":return[.55,.62,.7,.45];case"mobs":return[.42,.92,.58,.92];case"helpers":return[.86,.45,.96,.68];case"area":return si(e,.28);default:return t.includes("window")||t.includes("grille")?[.42,.76,.94,.78]:t.includes("door")||t.includes("airlock")?[.74,.66,.44,.92]:t.includes("table")||t.includes("rack")||t.includes("chair")?[.56,.64,.72,.88]:t.includes("machinery")||t.includes("computer")?[.34,.68,.88,.9]:[.64,.7,.78,.82]}}function hu(r){return r==="/area"||r.startsWith("/area/")?"area":r==="/turf"||r.startsWith("/turf/")?"turf":r==="/obj"||r.startsWith("/obj/")?"obj":r==="/mob"||r.startsWith("/mob/")?"mob":"unknown"}var fu=9,Xa=10,mu=13,bu=32,Hn=34,gu=39,Fa=40,Za=41,Hi=42,jo=44,Tn=47,vu=59,$o=61,yu=92,ji=123,Wa=125;function No(r){return r===bu||r===fu||r===Xa||r===mu||r===12||r===11}function on(r,e){let t=r.length;for(;e<t;){let n=r.charCodeAt(e);if(No(n)){e++;continue}if(n===Tn&&e+1<t){let i=r.charCodeAt(e+1);if(i===Tn){for(e+=2;e<t&&r.charCodeAt(e)!==Xa;)e++;continue}if(i===Hi){for(e+=2;e+1<t&&!(r.charCodeAt(e)===Hi&&r.charCodeAt(e+1)===Tn);)e++;e=Math.min(t,e+2);continue}}break}return e}function Fo(r,e,t){let n=r.length,i=e+1;for(;i<n;){let a=r.charCodeAt(i);if(a===yu){i+=2;continue}if(a===t)return i+1;i++}return n}function wu(r,e){let t=r.length,n=[],i=e,a=i,o=0,s=0;for(;i<t;){let l=r.charCodeAt(i);if(l===ji&&i+1<t&&r.charCodeAt(i+1)===Hn){for(i+=2;i+1<t&&!(r.charCodeAt(i)===Hn&&r.charCodeAt(i+1)===Wa);)i++;i=Math.min(t,i+2);continue}if(l===Hn||l===gu){i=Fo(r,i,l);continue}if(l===Tn&&i+1<t){let d=r.charCodeAt(i+1);if(d===Tn){for(i+=2;i<t&&r.charCodeAt(i)!==Xa;)i++;continue}if(d===Hi){for(i+=2;i+1<t&&!(r.charCodeAt(i)===Hi&&r.charCodeAt(i+1)===Tn);)i++;i=Math.min(t,i+2);continue}}if(l===Fa){o++,i++;continue}if(l===Za){o>0&&o--,i++;continue}if(l===ji){s++,i++;continue}if(l===Wa){if(s===0&&o===0){n.push(r.slice(a,i)),i++;break}s>0&&s--,i++;continue}if(l===vu&&o===0&&s===0){n.push(r.slice(a,i)),i++,a=i;continue}i++}let c=[];for(let l of n){let d=l.trim();if(!d)continue;let h=d.indexOf("=");if(h<0)continue;let f=d.slice(0,h).trim(),b=d.slice(h+1).trim();f&&c.push({key:f,value:b})}return{vars:c,end:i}}function xu(r,e){let t=r.length,n=[],i=e;for(;i<t;){for(i=on(r,i);i<t&&r.charCodeAt(i)===jo;)i++,i=on(r,i);if(i>=t)break;if(r.charCodeAt(i)===Za){i++;break}let a=i;for(;i<t;){let c=r.charCodeAt(i);if(No(c)||c===ji||c===jo||c===Za)break;if(c===Tn&&i+1<t){let l=r.charCodeAt(i+1);if(l===Tn||l===Hi)break}i++}let o=r.slice(a,i).trim(),s=[];if(i=on(r,i),i<t&&r.charCodeAt(i)===ji){let c=wu(r,i+1);s=c.vars,i=c.end}o?n.push({kind:hu(o),path:o,vars:s}):i===a&&i++}return{stack:n,end:i}}function ku(r){let e=r.length,t=r.charCodeAt(0)===65279?1:0,n=new Map,i=[],a=new Set,o=0,s=!1;for(;t<e&&(t=on(r,t),!(t>=e));){let l=r.charCodeAt(t);if(l===Hn){let d=Fo(r,t,Hn),h=r.slice(t+1,Math.max(t+1,d-1));if(h.length>0&&o===0&&(o=h.length),t=on(r,d),t<e&&r.charCodeAt(t)===$o&&(t=on(r,t+1)),t<e&&r.charCodeAt(t)===Fa){let f=t,b=xu(r,t+1);t=b.end,!s&&r.slice(f,t).includes(`
`)&&(s=!0),h.length>0&&n.set(h,b.stack)}continue}if(l===Fa){let d=t+1,h=r.indexOf(")",d);if(h<0)break;let f=r.slice(d,h).split(","),b=Number.parseInt(f[0]?.trim()??"",10),x=Number.parseInt(f[1]?.trim()??"",10),k=Number.parseInt(f[2]?.trim()??"",10);if(t=on(r,h+1),t<e&&r.charCodeAt(t)===$o&&(t=on(r,t+1)),t<e&&r.charCodeAt(t)===ji&&(t=on(r,t+1)),t>=e||r.charCodeAt(t)!==Hn){t++;continue}let P=t+1,v=P;for(;v<e&&!(r.charCodeAt(v)===Hn&&(v+1>=e||r.charCodeAt(v+1)===Wa));)v++;let T=r.slice(P,v);if(t=Math.min(e,v+2),Number.isFinite(b)&&Number.isFinite(x)&&Number.isFinite(k)&&b>=1&&x>=1&&k>=1){let L=[];for(let y of T.split(/\r?\n/)){let w=y.trim();w.length>0&&L.push(w)}L.length>0&&(i.push({x0:b,y0:x,z0:k,rows:L}),a.add(k))}continue}t++}if(n.size===0||i.length===0||o===0)throw new Error("Invalid or empty .dmm file");let c=Array.from(a).sort((l,d)=>l-d);return{dict:n,blocks:i,zLevels:c,keyLen:o,tgm:s}}var $i=4096*4096;function oi(r,e,t){if(![r,e,t].every(n=>Number.isSafeInteger(n)&&n>0)||r>4096||e>4096||r*e*t>$i)throw new Error(`DMM dimensions ${r}x${e}x${t} exceed browser limit`)}function Su(r,e,t,n=$i){let{dict:i,blocks:a,zLevels:o,keyLen:s,tgm:c}=r,l=1,d=1;for(let b of a)if(b.z0===t){d=Math.max(d,b.y0+b.rows.length-1);for(let x of b.rows){let k=Math.floor(x.length/s);k>0&&(l=Math.max(l,b.x0+k-1))}}if(oi(l,d,1),l*d>n)throw new Error("DMM exceeds browser tile budget");let h=new Array(l*d).fill(null),f=Object.create(null);for(let b of a){if(b.z0!==t)continue;let x=b.rows.length;for(let k=0;k<x;k++){let P=b.rows[k],v=b.y0+(x-1-k);if(v<1||v>d)continue;let T=Math.floor(P.length/s),L=(v-1)*l;for(let y=0;y<T;y++){let w=b.x0+y;if(w<1||w>l)continue;let C=P.slice(y*s,(y+1)*s),M=i.get(C);M&&(h[L+(w-1)]=C,C in f||(f[C]=M))}}}return{path:e,sha256:"",tgm:c,width:l,height:d,z:t,z_levels:o,x:1,y:1,keys:h,dictionary:f}}function Dr(r,e,t=$i){let n=ku(r),i=new Map;for(let a of n.blocks){let o=i.get(a.z0);o?o.push(a):i.set(a.z0,[a])}return n.zLevels.map(a=>{let o=Su({...n,blocks:i.get(a)},e,a,t);return t-=o.keys.length,o})}var Mu=200,Pu={1:4,4:2,2:8,8:1,5:6,6:10,10:9,9:5};var Tu={1:1,2:2,4:8,8:4,5:9,9:5,6:10,10:6},Lu={1:2,2:1,4:4,8:8,5:6,6:5,9:10,10:9};function ot(r){return r==="/area"||r.startsWith("/area/")?"area":r==="/turf"||r.startsWith("/turf/")?"turf":r==="/obj"||r.startsWith("/obj/")?"obj":r==="/mob"||r.startsWith("/mob/")?"mob":"unknown"}function B(r,e=[]){return{kind:ot(r),path:r,vars:e.map(t=>({key:t.key,value:t.value}))}}function he(r){return{kind:r.kind||ot(r.path),path:r.path,vars:r.vars.length?r.vars.map(e=>({key:e.key,value:e.value})):[]}}function St(r){return r===null?null:r.map(he)}function Br(r,e){for(let t=0;t<r.vars.length;t++)if(r.vars[t].key===e)return r.vars[t].value}function Qe(r,e,t){let n=he(r),i=n.vars.findIndex(a=>a.key===e);return t===null?i>=0&&n.vars.splice(i,1):i>=0?n.vars[i].value=t:n.vars.push({key:e,value:t}),n}function rt(r,e){let t=Br(r,e);if(t===void 0)return;let n=t.trim();if(!/^-?\d+(?:\.\d+)?$/.test(n))return;let i=Number(n);return Number.isFinite(i)?i:void 0}function Rr(r){let e=Object.is(r,-0)?0:r;return Number.isInteger(e),String(e)}function ln(r,e){return r?.types[e]}function Ga(r,e,t,n){let i=he(r),a=rt(i,"dir");if(a!==void 0&&e[a]!==void 0)i=Qe(i,"dir",String(e[a]));else if(a===void 0&&n&&(i.kind==="obj"||i.kind==="mob")){let d=ln(n,i.path)?.dir;if(d!==void 0&&e[d]!==void 0){let h=e[d];h!==d&&(i=Qe(i,"dir",String(h)))}}let o=rt(i,"pixel_x"),s=rt(i,"pixel_y");if(o!==void 0||s!==void 0){let[d,h]=t(o??0,s??0);i=Qe(i,"pixel_x",d===0?null:Rr(d)),i=Qe(i,"pixel_y",h===0?null:Rr(h))}let c=rt(i,"pixel_w"),l=rt(i,"pixel_z");if(c!==void 0||l!==void 0){let[d,h]=t(c??0,l??0);i=Qe(i,"pixel_w",d===0?null:Rr(d)),i=Qe(i,"pixel_z",h===0?null:Rr(h))}return i}function Ni(r,e){return Ga(r,Pu,(t,n)=>[n,-t],e)}function Or(r,e){return Ga(r,Tu,(t,n)=>[-t,n],e)}function Vr(r,e){return Ga(r,Lu,(t,n)=>[t,-n],e)}function Go(r,e){let t=r.height,n=r.width,i=new Array(t*n).fill(null);for(let a=0;a<r.height;a++)for(let o=0;o<r.width;o++){let s=r.tiles[a*r.width+o],c=a,l=r.width-1-o;i[l*t+c]=s?s.map(d=>Ni(d,e)):null}return{width:t,height:n,tiles:i,label:r.label}}function Yo(r,e){let t=new Array(r.width*r.height).fill(null);for(let n=0;n<r.height;n++)for(let i=0;i<r.width;i++){let a=r.tiles[n*r.width+i],o=r.width-1-i;t[n*r.width+o]=a?a.map(s=>Or(s,e)):null}return{width:r.width,height:r.height,tiles:t,label:r.label}}function Uo(r,e){let t=new Array(r.width*r.height).fill(null);for(let n=0;n<r.height;n++)for(let i=0;i<r.width;i++){let a=r.tiles[n*r.width+i],o=r.height-1-n;t[o*r.width+i]=a?a.map(s=>Vr(s,e)):null}return{width:r.width,height:r.height,tiles:t,label:r.label}}function jn(r){if(r===null)return"NULL";let e="";for(let t=0;t<r.length;t++){let n=r[t];if(t>0&&(e+=""),e+=n.kind+""+n.path,n.vars.length)for(let i=0;i<n.vars.length;i++)e+=""+n.vars[i].key+"="+n.vars[i].value}return e}function zr(r,e){if(r===e)return!0;if(r===null||e===null||r.length!==e.length)return!1;for(let t=0;t<r.length;t++){let n=r[t],i=e[t];if(n.path!==i.path||n.kind!==i.kind||n.vars.length!==i.vars.length)return!1;for(let a=0;a<n.vars.length;a++)if(n.vars[a].key!==i.vars[a].key||n.vars[a].value!==i.vars[a].value)return!1}return!0}function Zo(r,e){let t=r.path,n=ln(e,t),i=rt(r,"dir")??n?.dir??2;return r.kind==="turf"?"turf":r.kind==="area"?"area":/^\/obj\/structure\/cable(?:\/|$)/.test(t)?"cable":/^\/obj\/machinery\/atmospherics\/(?:pipe|components|unary|binary|trinary)(?:\/|$)/.test(t)?`pipe:${Oi(r,n)??rt(r,"piping_layer")??n?.piping_layer??2}`:/^\/obj\/structure\/disposalpipe(?:\/|$)/.test(t)?"disposalpipe":/^\/obj\/machinery\/door\/firedoor(?:\/|$)/.test(t)?"firedoor":/^\/obj\/machinery\/door(?:\/|$)/.test(t)?"door":/^\/obj\/(?:structure\/window|effect\/spawner\/structure\/window)(?:\/|$)/.test(t)?/fulltile|reinforced\/full|spawner\/structure\/window/.test(t)?"window:full":`window:${i}`:/^\/obj\/structure\/grille(?:\/|$)/.test(t)?"grille":/^\/obj\/structure\/lattice(?:\/|$)/.test(t)?"lattice":/^\/obj\/machinery\/light(?:\/|$)/.test(t)?`light:${i}`:/^\/obj\/machinery\/power\/apc(?:\/|$)/.test(t)?"apc":/^\/obj\/structure\/table(?:\/|$)/.test(t)?"table":/^\/obj\/structure\/chair(?:\/|$)/.test(t)?"chair":/^\/obj\/machinery\/computer(?:\/|$)/.test(t)?"computer":/^\/obj\/structure\/closet(?:\/|$)/.test(t)?"closet":/^\/obj\/effect\/turf_decal(?:\/|$)/.test(t)?`decal:${t}:${i}`:`exact:${t}:${i}`}function Fi(r,e,t,n){let i=[],a=r,o=e,s=Math.abs(t-r),c=Math.abs(n-e),l=r<t?1:-1,d=e<n?1:-1,h=s-c;for(;i.push({x:a,y:o}),!(a===t&&o===n);){let f=2*h;f>-c&&(h-=c,a+=l),f<s&&(h+=s,o+=d)}return i}function Hr(r,e,t,n,i){let a=Math.min(r,t),o=Math.max(r,t),s=Math.min(e,n),c=Math.max(e,n),l=[];for(let d=s;d<=c;d++)for(let h=a;h<=o;h++)(i||h===a||h===o||d===s||d===c)&&l.push({x:h,y:d});return l}function Ko(r,e,t,n,i=65536){if(!r.contains(e,t))return[];if(!n(r.getStack(e,t)))return[];let a=r.width*r.height,o=new Uint8Array(a),s=new Int32Array(Math.min(a,i+1)),c=new Int32Array(Math.min(a,i+1)),l=[],d=0,h=0,f=r.tileIndex(e,t);for(o[f]=1,s[h]=e,c[h]=t,h++;d<h&&l.length<i;){let b=s[d],x=c[d];d++,l.push({x:b,y:x});let k=[[b+1,x],[b-1,x],[b,x+1],[b,x-1]];for(let P=0;P<4;P++){let v=k[P][0],T=k[P][1];if(!r.contains(v,T))continue;let L=r.tileIndex(v,T);o[L]||n(r.getStack(v,T))&&(o[L]=1,h<s.length&&(s[h]=v,c[h]=T,h++))}}return l}function qo(r){return r.replace(/(?:[._-]?z\d+|_level\d+)$/i,"")||r}function Wo(r){let t=(r[0]??"merged").split(/[\\/]/).at(-1)?.replace(/\.dmm$/i,"")??"merged",n=qo(t);return r.length>1?`${n} (${r.length} files)`:t}function Xo(r,e){let t=(r[0]??"").replace(/\\/g,"/"),n=t.lastIndexOf("/"),i=n>=0?t.slice(0,n):"_maps",o=(e?e.trim().replace(/[^\w.-]+/g,"_").replace(/^_+|_+$/g,""):qo((n>=0?t.slice(n+1):t).replace(/\.dmm$/i,"")||"station"))||"station",s=o.endsWith("_merged")?"":"_merged";return`${i}/${o}${s}.dmm`}var lt=class r{path=null;sha256=null;tgm=!0;width;height;z;zLevels;zSources;zNames;displayTitle;suggestedSavePath;isLiveSnapshot=!1;liveZ;liveOriginX=1;liveOriginY=1;revision=1;savedRevision=1;diffTiles;lintHighlights=new Map;searchHighlights=new Set;player;layers=new Map;originals=new Map;diffByZ=new Map;dirtyIndices=new Set;dirtyAll=!0;undoStack=[];redoStack=[];activeBatch=null;constructor(e,t,n=1,i=[n]){this.width=Math.max(1,Math.floor(e)),this.height=Math.max(1,Math.floor(t)),this.z=n,this.zLevels=i.length?[...i]:[n],this.diffTiles=new Set,this.diffByZ.set(n,this.diffTiles)}static createBlank(e=32,t=32,n=1,i="/turf/open/floor/iron",a="/area/space"){let o=Array.from({length:Math.max(1,Math.min(32,n))},(h,f)=>f+1),s=new r(e,t,1,o),c=[B(i),B(a)],l=s.width*s.height;oi(s.width,s.height,o.length);let d=new Array(l).fill(c);for(let h of o)s.layers.set(h,d),s.originals.set(h,d),s.diffByZ.set(h,new Set);return s.diffTiles=s.diffByZ.get(1),s.dirtyAll=!0,s}static createLiveSnapshot(e){let t=Math.max(1,Math.floor(e.width)),n=Math.max(1,Math.floor(e.height));oi(t,n,1);let i=new r(t,n,1,[1]);i.path=null,i.sha256=null,i.isLiveSnapshot=!0,i.liveZ=Math.max(1,Math.floor(e.liveZ)),i.liveOriginX=Math.max(1,Math.floor(e.liveOriginX??1)),i.liveOriginY=Math.max(1,Math.floor(e.liveOriginY??1)),i.displayTitle=e.title,i.zNames=new Map([[1,e.zLabel||`Live Z${i.liveZ}`]]);let a=t*n,o=[B("/turf/open/space"),B("/area/space")],s=new Array(a),c=new Array(a);for(let l=0;l<a;l++){let d=e.tiles[l],h=d&&d.length>0?d.map(he):o;s[l]=h,c[l]=h}return i.layers.set(1,s),i.originals.set(1,c),i.diffByZ.set(1,new Set),i.diffTiles=i.diffByZ.get(1),i.dirtyAll=!0,i}static createStarterStation(){let n=new r(32,24,1,[1]),i=768,a=[B("/turf/open/space"),B("/area/space")],o=[B("/turf/open/floor/iron"),B("/area/station/hallway/primary")],s=[B("/turf/closed/wall"),B("/area/station/hallway/primary")],c=[B("/turf/open/floor/iron/white"),B("/area/station/medical/medbay")],l=[B("/turf/closed/wall"),B("/area/station/medical/medbay")],d=[B("/turf/open/floor/plating"),B("/area/station/engineering")],h=[B("/turf/open/floor/hazard"),B("/area/station/engineering")],f=[B("/turf/closed/wall"),B("/area/station/engineering")],b=[B("/turf/closed/wall/r_wall"),B("/area/station/command/bridge")],x=[B("/turf/open/floor/iron/dark"),B("/area/station/command/bridge")],k=M=>[B("/obj/structure/grille"),B("/obj/structure/window/reinforced/fulltile"),B("/turf/open/floor/plating"),B(M)],P=k("/area/station/hallway/primary"),v=k("/area/station/medical/medbay"),T=k("/area/station/command/bridge"),L=new Array(i).fill(a),y=(M,_,E)=>{L[(_-1)*32+(M-1)]=E},w=(M,_,...E)=>{let H=(_-1)*32+(M-1),z=L[H]??a;L[H]=[...E,...z]};for(let M=4;M<=21;M++)for(let _=4;_<=29;_++){if(_>=21){_===21||_===29||M===4||M===21?(M===4||M===21)&&_>=24&&_<=26||_===29&&M>=10&&M<=14?y(_,M,T):y(_,M,b):y(_,M,x);continue}if(_<=11&&M>=15){_===4||_===11||M===15||M===21?M===21&&(_===6||_===7)?y(_,M,v):y(_,M,l):y(_,M,c);continue}if(_<=11&&M<=10){y(_,M,_===4||_===11||M===4||M===10?f:d);continue}_===4||M===4||M===21?(M===4||M===21)&&_>=14&&_<=17?y(_,M,P):y(_,M,s):y(_,M,o)}y(8,9,h),y(6,7,h),y(4,12,[B("/obj/machinery/door/airlock/external",[{key:"dir",value:"4"}]),B("/turf/open/floor/plating"),B("/area/station/hallway/primary")]),y(8,15,[B("/obj/machinery/door/airlock/medical",[{key:"dir",value:"2"}]),...c]),y(8,10,[B("/obj/machinery/door/airlock/engineering",[{key:"dir",value:"2"}]),...d]),y(21,12,[B("/obj/machinery/door/airlock/command",[{key:"dir",value:"4"}]),...x]);let C=(M,_,E,H,z="segment")=>{w(M,_,B("/obj/structure/cable",[{key:"icon_state",value:E}]),B("/obj/machinery/atmospherics/pipe/smart/manifold4w/supply/hidden/layer4",[{key:"piping_layer",value:"4"},{key:"dir",value:String(H)}]),B("/obj/machinery/atmospherics/pipe/smart/manifold4w/scrubbers/hidden/layer2",[{key:"piping_layer",value:"2"},{key:"dir",value:String(H)}]),B(`/obj/structure/disposalpipe/${z}`,[{key:"dir",value:String(H)}]))};w(6,6,B("/obj/machinery/power/terminal",[{key:"dir",value:"8"}]),B("/obj/structure/cable",[{key:"icon_state",value:"0-4"}])),C(7,6,"4-8",4),C(8,6,"1-8",9);for(let M=7;M<=11;M++)C(8,M,"1-2",2);C(8,12,"2-4",6);for(let M=9;M<=25;M++)C(M,12,"4-8",4);return C(26,12,"0-8",4,"trunk"),w(5,19,B("/obj/structure/bed")),w(5,17,B("/obj/structure/bed")),w(9,20,B("/obj/machinery/computer/med_data",[{key:"dir",value:"2"}])),w(9,19,B("/obj/structure/chair/office",[{key:"dir",value:"1"}])),w(10,20,B("/obj/structure/closet/medical")),w(7,20,B("/obj/machinery/light",[{key:"dir",value:"1"}])),w(6,16,B("/obj/machinery/atmospherics/components/unary/vent_pump/on/layer4",[{key:"dir",value:"2"}])),w(5,9,B("/obj/machinery/power/apc",[{key:"dir",value:"1"}])),w(6,9,B("/obj/structure/closet/engineering")),w(9,9,B("/obj/machinery/light",[{key:"dir",value:"1"}])),w(5,8,B("/obj/machinery/computer/power",[{key:"dir",value:"4"}])),w(6,8,B("/obj/structure/chair",[{key:"dir",value:"8"}])),w(5,6,B("/obj/machinery/power/smes/engineering")),w(10,6,B("/obj/structure/closet/crate")),w(5,12,B("/obj/effect/turf_decal",[{key:"dir",value:"8"}])),w(20,12,B("/obj/effect/turf_decal/tile/blue",[{key:"dir",value:"4"}])),w(15,12,B("/obj/effect/landmark/start")),w(6,14,B("/obj/machinery/light",[{key:"dir",value:"1"}])),w(12,20,B("/obj/machinery/vending")),w(13,20,B("/obj/machinery/disposal/bin")),w(15,20,B("/obj/machinery/light",[{key:"dir",value:"1"}])),w(18,20,B("/obj/machinery/power/apc",[{key:"dir",value:"1"}])),w(19,20,B("/obj/machinery/light",[{key:"dir",value:"1"}])),w(14,16,B("/obj/structure/table")),w(15,16,B("/obj/structure/table")),w(16,16,B("/obj/structure/table")),w(14,15,B("/obj/structure/chair",[{key:"dir",value:"1"}])),w(16,15,B("/obj/structure/chair",[{key:"dir",value:"1"}])),w(15,17,B("/obj/structure/chair",[{key:"dir",value:"2"}])),w(15,7,B("/obj/structure/table")),w(16,7,B("/obj/structure/table")),w(15,6,B("/obj/structure/chair",[{key:"dir",value:"1"}])),w(12,5,B("/obj/structure/closet")),w(13,5,B("/obj/structure/closet")),w(15,5,B("/obj/machinery/light",[{key:"dir",value:"2"}])),w(19,5,B("/obj/machinery/light",[{key:"dir",value:"2"}])),w(24,16,B("/obj/machinery/computer/communications",[{key:"dir",value:"2"}])),w(25,16,B("/obj/machinery/computer/crew",[{key:"dir",value:"2"}])),w(26,16,B("/obj/machinery/computer/security",[{key:"dir",value:"2"}])),w(24,15,B("/obj/structure/chair/office",[{key:"dir",value:"1"}])),w(25,15,B("/obj/structure/chair/office",[{key:"dir",value:"1"}])),w(26,15,B("/obj/structure/chair/office",[{key:"dir",value:"1"}])),w(25,13,B("/mob/living/carbon/human",[{key:"dir",value:"2"}])),w(24,8,B("/obj/structure/table")),w(25,8,B("/obj/structure/table")),w(26,8,B("/obj/structure/table")),w(25,9,B("/obj/structure/chair/office",[{key:"dir",value:"2"}])),w(22,19,B("/obj/structure/closet/command")),w(22,18,B("/obj/structure/closet")),w(22,6,B("/obj/structure/closet/security")),w(23,20,B("/obj/machinery/power/apc",[{key:"dir",value:"1"}])),w(25,20,B("/obj/machinery/light",[{key:"dir",value:"1"}])),w(25,5,B("/obj/machinery/light",[{key:"dir",value:"2"}])),w(26,10,B("/obj/machinery/atmospherics/components/unary/vent_scrubber/on/layer2",[{key:"dir",value:"1"}])),n.layers.set(1,L),n.originals.set(1,L),n.diffByZ.set(1,new Set),n.diffTiles=n.diffByZ.get(1),n.savedRevision=n.revision,n.dirtyAll=!0,n}static fromFullMap(e){let t=e.z_levels?.length?[...e.z_levels]:[e.z||1],n=new r(e.width,e.height,e.z||t[0],t);return n.path=e.path,n.sha256=e.sha256,n.tgm=e.tgm,n.loadZLevel(e),n.savedRevision=n.revision,n}static fromMergedMap(e,t,n){let i=e.z_levels?.length?[...e.z_levels]:[1],a=new r(e.width,e.height,1,i);if(a.tgm=!0,a.loadZLevelPadded(e.first_layer,1,!0),n&&n.length>0&&(a.zNames=new Map,n.forEach((o,s)=>{o&&o.trim()&&a.zNames.set(s+1,o.trim())})),e.saved_path&&e.sha256)a.path=e.saved_path,a.sha256=e.sha256,a.zSources=void 0,a.displayTitle=void 0,a.suggestedSavePath=e.saved_path;else{a.path=null,a.sha256=null,a.zSources=new Map;for(let s of e.sources)a.zSources.set(s.z,{path:s.path,sourceZ:s.source_z});let o=Array.from(new Set(e.sources.map(s=>s.path)));a.displayTitle=t?.trim()||Wo(o),a.suggestedSavePath=Xo(o,t)}return a.savedRevision=a.revision,a.dirtyAll=!0,a}static mergeParsedMaps(e){if(!e.length)throw new Error("mergeParsedMaps requires at least one .dmm map");let t=[],n=1,i=1,a=$i;for(let c of e){let l=Dr(c.text,c.name,a);for(let d of l)n=Math.max(n,d.width),i=Math.max(i,d.height),oi(n,i,t.length+1),a-=d.keys.length,t.push(d)}let o=t.map((c,l)=>l+1),s=new r(n,i,1,o);s.path=null,s.sha256=null,s.tgm=!0,s.displayTitle=Wo(e.map(c=>c.name)),s.suggestedSavePath=Xo(e.map(c=>c.name));for(let c=0;c<t.length;c++)s.loadZLevelPadded(t[c],c+1,c===0);return s.switchZ(1),s.savedRevision=s.revision,s.dirtyAll=!0,s}get isMerged(){return!!(this.zSources&&this.zSources.size>0)}loadZLevel(e,t){let n=t?.switchTo??!0,i=t?.targetZ??(e.z||1);this.layers.size===0?(this.path=e.path,this.sha256=e.sha256,this.tgm=e.tgm,this.width=e.width,this.height=e.height,e.z_levels?.length&&(this.zLevels=[...e.z_levels])):e.z_levels?.length&&!this.zSources&&(this.zLevels=[...e.z_levels]),this.installLayer(e,i,n,null)}loadZLevelPadded(e,t,n=!0){this.installLayer(e,t,n,[B("/turf/open/space"),B("/area/space")])}installLayer(e,t,n,i){oi(this.width,this.height,this.layers.size+ +!this.layers.has(t));let a=new Map;for(let[d,h]of Object.entries(e.dictionary))a.set(d,h.map(f=>({kind:f.kind||ot(f.path),path:f.path,vars:f.vars?.map(b=>({key:b.key,value:b.value}))??[]})));let o=new Array(this.width*this.height).fill(i),s=Math.min(this.width,e.width),c=Math.min(this.height,e.height);for(let d=0;d<c;d++)for(let h=0;h<s;h++){let f=e.keys[d*e.width+h];f!=null&&(o[d*this.width+h]=a.get(f)??i)}this.layers.set(t,o),this.originals.set(t,o),this.zLevels.includes(t)||(this.zLevels=[...this.zLevels,t].sort((d,h)=>d-h));let l=new Set;this.diffByZ.set(t,l),n&&(this.z=t),this.z===t&&(this.diffTiles=l),this.markAllDirty(),this.revision++}hasZLoaded(e){return this.layers.has(e)}hasOpenspaceTurf(e=this.z){let t=this.layers.get(e);if(!t)return!1;let n=new Set;for(let i=0;i<t.length;i++){let a=t[i];if(!(!a||n.has(a))){n.add(a);for(let o=0;o<a.length;o++){let s=a[o];if((s.kind==="turf"||s.path.startsWith("/turf"))&&(s.path==="/turf/open/openspace"||s.path.startsWith("/turf/open/openspace/")))return!0}}}return!1}switchZ(e){if(!this.layers.has(e))return!1;if(this.z===e)return!0;this.z=e;let t=this.diffByZ.get(e);return t||(t=new Set,this.diffByZ.set(e,t)),this.diffTiles=t,this.dirtyAll=!0,this.dirtyIndices.clear(),this.revision++,!0}contains(e,t){return e>=1&&e<=this.width&&t>=1&&t<=this.height}tileIndex(e,t){return(t-1)*this.width+(e-1)}tileCoords(e){return{x:e%this.width+1,y:Math.floor(e/this.width)+1}}getStack(e,t,n=this.z){if(!this.contains(e,t))return null;let i=this.layers.get(n);return i?i[(t-1)*this.width+(e-1)]??null:null}getOriginalStack(e,t,n=this.z){if(!this.contains(e,t))return null;let i=this.originals.get(n);return i?i[(t-1)*this.width+(e-1)]??null:null}consumeDirty(){if(this.dirtyAll)return this.dirtyAll=!1,this.dirtyIndices.clear(),"all";if(this.dirtyIndices.size===0)return this.dirtyIndices;let e=new Set(this.dirtyIndices);return this.dirtyIndices.clear(),e}markAllDirty(){this.dirtyAll=!0,this.dirtyIndices.clear()}get totalChangedTiles(){let e=0;for(let t of this.diffByZ.values())e+=t.size;return e}get dirty(){return this.totalChangedTiles>0}get canUndo(){return this.undoStack.length>0}get canRedo(){return this.redoStack.length>0}beginBatch(e){if(this.activeBatch){this.activeBatch.depth++;return}this.activeBatch={label:e,depth:1,byKey:new Map}}commitBatch(){if(!this.activeBatch||(this.activeBatch.depth--,this.activeBatch.depth>0))return;let e=this.activeBatch;this.activeBatch=null;let t=[];for(let n of e.byKey.values())zr(n.before,n.after)||t.push(n);t.length&&(this.undoStack.push({label:e.label,entries:t}),this.undoStack.length>Mu&&this.undoStack.shift(),this.redoStack.length=0)}abortBatch(){if(!this.activeBatch)return;let e=this.activeBatch;this.activeBatch=null;for(let t of e.byKey.values())this.applyDirect(t.z,t.idx,t.before)}applyDirect(e,t,n){let i=this.layers.get(e);if(!i)return;i===this.originals.get(e)&&(i=i.slice(),this.layers.set(e,i)),i[t]=n;let a=this.originals.get(e)?.[t]??null,o=this.diffByZ.get(e);o||(o=new Set,this.diffByZ.set(e,o)),zr(n,a)?o.delete(t):o.add(t),e===this.z&&(this.diffTiles=o,this.dirtyAll||this.dirtyIndices.add(t)),this.revision++}setTileStack(e,t,n,i=this.z){if(!this.contains(e,t))return!1;let a=this.layers.get(i);if(!a)return!1;let o=this.tileIndex(e,t),s=a[o]??null,c=St(n);if(zr(s,c))return!1;let l=!this.activeBatch;l&&this.beginBatch("edit");let d=`${i}:${o}`,h=this.activeBatch.byKey.get(d);return h?h.after=c:this.activeBatch.byKey.set(d,{z:i,idx:o,before:St(s),after:c}),this.applyDirect(i,o,c),l&&this.commitBatch(),!0}paintPrefab(e,t,n,i="replace_same",a,o){if(!this.contains(e,t))return!1;let s=this.getStack(e,t);if(s===null)return!1;let c=he(n);c.kind=c.kind||ot(c.path);let l=ln(a,c.path);if(o&&We(c,o,l))return!1;let d=s.map(he);if(c.kind==="area"){let f=d.findIndex(b=>b.kind==="area");return f>=0?d[f]=c:d.push(c),this.setTileStack(e,t,d)}if(c.kind==="turf"){let f=d.findIndex(b=>b.kind==="turf");if(f>=0)d[f]=c;else{let b=d.findIndex(x=>x.kind==="area");b>=0?d.splice(b,0,c):d.push(c)}return this.setTileStack(e,t,d)}if(i==="replace_layer"){let f=sn(c,l);for(let b=d.length-1;b>=0;b--){if(d[b].kind==="turf"||d[b].kind==="area")continue;let x=ln(a,d[b].path);sn(d[b],x)===f&&(!o||!We(d[b],o,x))&&d.splice(b,1)}}else if(i==="replace_same"){let f=Zo(c,a),b=!1;for(let x=d.length-1;x>=0;x--){if(d[x].kind==="turf"||d[x].kind==="area")continue;let k=ln(a,d[x].path);if(!(o&&We(d[x],o,k))&&Zo(d[x],a)===f){d[x]=c,b=!0;break}}if(b)return this.setTileStack(e,t,d)}let h=d.findIndex(f=>f.kind==="turf"||f.kind==="area");return h>=0?d.splice(h,0,c):d.push(c),this.setTileStack(e,t,d)}eraseTopVisible(e,t,n,i,a="/turf/open/space"){let o=this.getStack(e,t);if(!o||o.length===0)return!1;let s=o.map(he);for(let l=s.length-1;l>=0;l--){let d=s[l];if(d.kind==="turf"||d.kind==="area")continue;let h=ln(i,d.path);if(pt(d,n,h)&&!We(d,n,h))return s.splice(l,1),this.setTileStack(e,t,s)}let c=s.findIndex(l=>l.kind==="turf");if(c>=0){let l=s[c],d=ln(i,l.path);if(pt(l,n,d)&&!We(l,n,d)&&l.path!==a)return s[c]=B(a),this.setTileStack(e,t,s)}return!1}eraseCategory(e,t,n,i,a="/turf/open/space"){let o=this.getStack(e,t);if(!o)return!1;let s=o.map(he),c=!1;if(n==="turf"){let l=s.findIndex(d=>d.kind==="turf");l>=0&&s[l].path!==a&&(s[l]=B(a),c=!0)}else if(n==="area"){let l=s.findIndex(d=>d.kind==="area");l>=0&&s[l].path!=="/area/space"&&(s[l]=B("/area/space"),c=!0)}else for(let l=s.length-1;l>=0;l--){let d=s[l];d.kind==="turf"||d.kind==="area"||sn(d,ln(i,d.path))===n&&(s.splice(l,1),c=!0)}return c?this.setTileStack(e,t,s):!1}eraseRect(e,t,n,i,a,o){let s=Math.max(1,Math.min(e,n)),c=Math.min(this.width,Math.max(e,n)),l=Math.max(1,Math.min(t,i)),d=Math.min(this.height,Math.max(t,i)),h=0;this.beginBatch("erase_rect");for(let f=l;f<=d;f++)for(let b=s;b<=c;b++)this.eraseTopVisible(b,f,a,o)&&h++;return this.commitBatch(),h}mutateVar(e,t,n,i,a){let o=this.getStack(e,t);if(!o||n<0||n>=o.length)return!1;let s=o.map(he);return s[n]=Qe(s[n],i,a),this.setTileStack(e,t,s)}replaceStackItemPath(e,t,n,i){let a=this.getStack(e,t);if(!a||n<0||n>=a.length)return!1;let o=a.map(he);return o[n]={...o[n],kind:ot(i),path:i},this.setTileStack(e,t,o)}reorderStack(e,t,n,i){let a=this.getStack(e,t);if(!a||n<0||n>=a.length||i<0||i>=a.length||n===i)return!1;let o=a.map(he),[s]=o.splice(n,1);return o.splice(i,0,s),this.setTileStack(e,t,o)}deleteStackItem(e,t,n){let i=this.getStack(e,t);if(!i||n<0||n>=i.length)return!1;let a=i[n];if(a.kind==="turf"&&i.filter(s=>s.kind==="turf").length<=1||a.kind==="area"&&i.filter(s=>s.kind==="area").length<=1)return!1;let o=i.map(he);return o.splice(n,1),this.setTileStack(e,t,o)}duplicateStackItem(e,t,n){let i=this.getStack(e,t);if(!i||n<0||n>=i.length)return!1;let a=i[n];if(a.kind==="turf"||a.kind==="area")return!1;let o=i.map(he);return o.splice(n+1,0,he(a)),this.setTileStack(e,t,o)}addStackItem(e,t,n){return this.paintPrefab(e,t,n,"add")}countPath(e){let t=0;for(let n of this.layers.get(this.z)??[])for(let i of n??[])i.path===e&&t++;return t}replacePath(e,t){let n=0;this.beginBatch("replace_all");for(let i=1;i<=this.height;i++)for(let a=1;a<=this.width;a++){let o=this.getStack(a,i);o?.some(s=>s.path===e)&&this.setTileStack(a,i,o.map(s=>s.path!==e?s:(n++,t)))}return this.commitBatch(),n}sanitizePrefab(e,t,n,i){let a=this.getStack(e,t);if(!a||n<0||n>=a.length)return 0;let o=a[n],s=o.vars.filter(d=>{let h=i[d.key];return h===void 0?!0:d.value.trim()!==h.trim()}),c=o.vars.length-s.length;if(c<=0)return 0;let l=a.map(he);return l[n].vars=s.map(d=>({key:d.key,value:d.value})),this.setTileStack(e,t,l),c}sanitizeTile(e,t,n){let i=this.getStack(e,t);if(!i)return 0;let a=0,o=i.map(s=>{let c=n(s.path);if(!c||!s.vars.length)return he(s);let l=s.vars.filter(d=>{let h=c[d.key];return h===void 0||d.value.trim()!==h.trim()});return a+=s.vars.length-l.length,{kind:s.kind,path:s.path,vars:l.map(d=>({key:d.key,value:d.value}))}});return a>0&&this.setTileStack(e,t,o),a}undo(){this.activeBatch&&this.commitBatch();let e=this.undoStack.pop();if(!e)return!1;for(let t=e.entries.length-1;t>=0;t--){let n=e.entries[t];this.applyDirect(n.z,n.idx,St(n.before))}return this.redoStack.push(e),!0}redo(){this.activeBatch&&this.commitBatch();let e=this.redoStack.pop();if(!e)return!1;for(let t=0;t<e.entries.length;t++){let n=e.entries[t];this.applyDirect(n.z,n.idx,St(n.after))}return this.undoStack.push(e),!0}copyRegion(e,t,n,i){let a=Math.max(1,Math.min(e,n)),o=Math.min(this.width,Math.max(e,n)),s=Math.max(1,Math.min(t,i)),c=Math.min(this.height,Math.max(t,i)),l=Math.max(1,o-a+1),d=Math.max(1,c-s+1),h=new Array(l*d).fill(null);for(let f=0;f<d;f++)for(let b=0;b<l;b++)h[f*l+b]=St(this.getStack(a+b,s+f));return{width:l,height:d,tiles:h,label:`${l}×${d} (${a},${s})`}}pasteBlock(e,t,n,i="replace",a){let o=0;this.beginBatch("paste");for(let s=0;s<n.height;s++)for(let c=0;c<n.width;c++){let l=e+c,d=t+s;if(!this.contains(l,d))continue;let h=n.tiles[s*n.width+c];if(h)if(i==="replace")this.setTileStack(l,d,h)&&o++;else{let f=!1;for(let b of h)b.kind!=="area"&&(b.kind==="turf"&&b.path.includes("/space")||this.paintPrefab(l,d,b,"replace_same",a)&&(f=!0));f&&o++}}return this.commitBatch(),o}pickTopVisible(e,t,n,i){let a=this.getStack(e,t);if(!a)return null;for(let s=a.length-1;s>=0;s--){let c=a[s];if(c.kind!=="area"&&pt(c,n,ln(i,c.path)))return he(c)}let o=a.find(s=>s.kind==="turf");return o?he(o):a[0]?he(a[0]):null}buildDiffEdits(e=!0){let t=new Map,n=[];for(let[i,a]of this.diffByZ.entries()){let o=this.layers.get(i);if(!(!o||a.size===0))for(let s of a){let c=o[s];if(!c)continue;let{x:l,y:d}=this.tileCoords(s);if(!e){n.push({x:l,y:d,z:i,stack:c.map(he)});continue}let h=jn(c),f=t.get(h);f?(f.repeat??=[],f.repeat.push([l,d,i])):t.set(h,{x:l,y:d,z:i,stack:c.map(he)})}}return e?Array.from(t.values()):n}buildAllEdits(){let e=new Map;for(let[t,n]of this.layers.entries())for(let i=0;i<n.length;i++){let a=n[i];if(!a)continue;let{x:o,y:s}=this.tileCoords(i),c=jn(a),l=e.get(c);l?(l.repeat??=[],l.repeat.push([o,s,t])):e.set(c,{x:o,y:s,z:t,stack:a.map(he)})}return Array.from(e.values())}buildSavePayload(e){if(!this.path||!this.sha256)throw new Error("Cannot save in-place: map has no workspace path or sha256");return{path:this.path,sha256:this.sha256,edits:this.buildDiffEdits(e?.groupRepeats??!0),...e?.sanitize!==void 0&&{sanitize:e.sanitize},...e?.pruneUnusedKeys!==void 0&&{prune_unused_keys:e.pruneUnusedKeys},...e?.dme&&{dme:e.dme}}}buildExportFullPayload(e){return this.path&&this.sha256?this.buildSavePayload(e):{width:this.width,height:this.height,edits:this.buildAllEdits(),...e?.sanitize!==void 0&&{sanitize:e.sanitize},...e?.pruneUnusedKeys!==void 0&&{prune_unused_keys:e.pruneUnusedKeys},...e?.dme&&{dme:e.dme}}}serializeTgm(){return this.exportToTgmString()}exportToTgmString(){let e="abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ",t=e.length,n=T=>{if(!T.vars||T.vars.length===0)return T.path;let L=T.vars.map(y=>`	${y.key} = ${y.value}`).join(`;
`);return`${T.path}{
${L}
	}`},i=[B("/turf/open/space"),B("/area/space")],a=new Map,o=[],s=this.getLoadedZLevels(),c=[],l=new Set,d=!1;for(let T of s){let L=this.layers.get(T);if(L)for(let y=0;y<L.length;y++){let w=L[y];if(!w){d=!0;continue}let C=jn(w);l.has(C)||(l.add(C),c.push({canonical:C,stack:w}))}}if(d||c.length===0){let T=jn(i);l.has(T)||(l.add(T),c.push({canonical:T,stack:i}))}let h=1,f=t;for(;f<Math.max(1,c.length);)h++,f*=t;let b=T=>{let L=T,y="";for(let w=0;w<h;w++)y=e[L%t]+y,L=Math.floor(L/t);return y};c.forEach(({canonical:T,stack:L},y)=>{let w=b(y);a.set(T,w),o.push({key:w,stack:L})});let x=["//MAP CONVERTED BY dmm2tgm.py THIS HEADER COMMENT PREVENTS RECONVERSION, DO NOT REMOVE"];for(let T of o)x.push(`"${T.key}" = (`),T.stack.forEach((L,y)=>{let w=y<T.stack.length-1?",":")";x.push(`${n(L)}${w}`)});x.push("");let k=a.get(jn(i))??o[0]?.key??b(0),v=this.width*this.height*s.length<=2e6;for(let T of s){let L=this.layers.get(T);if(L)if(v)for(let y=1;y<=this.width;y++){x.push(`(${y},1,${T}) = {"`);for(let w=this.height;w>=1;w--){let C=L[this.tileIndex(y,w)],M=C?a.get(jn(C))??k:k;x.push(M)}x.push('"}')}else{x.push(`(1,1,${T}) = {"`);for(let y=this.height;y>=1;y--){let w="";for(let C=1;C<=this.width;C++){let M=L[this.tileIndex(C,y)];w+=M?a.get(jn(M))??k:k}x.push(w)}x.push('"}')}}return x.join(`
`)+`
`}tilesNow(){return new Map([...this.layers].map(([e,t])=>[e,t===this.originals.get(e)?t:t.slice()]))}markSaved(e,t){e&&(this.sha256=e);for(let[n,i]of this.diffByZ.entries()){let a=this.layers.get(n);if(!a||t&&!t.has(n))continue;let o=t?.get(n)??a;if(this.originals.set(n,o),i.clear(),o!==a){for(let s=0;s<a.length;s++)a[s]!==o[s]&&!zr(a[s],o[s])&&i.add(s);i.size||this.layers.set(n,o)}}this.savedRevision=this.revision,this.dirtyAll=!0}collectAllPaths(){let e=new Set,t=new Set;for(let n of this.layers.values())for(let i=0;i<n.length;i++){let a=n[i];if(!(!a||e.has(a))){e.add(a);for(let o=0;o<a.length;o++)t.add(a[o].path)}}return t}getLoadedZLevels(){return Array.from(this.layers.keys()).sort((e,t)=>e-t)}toDraftSnapshot(){return{format:"dmrun-world-doc-v2",path:this.path,sha256:this.sha256,width:this.width,height:this.height,z:this.z,z_levels:[...this.zLevels],edits:this.path&&this.sha256&&!this.zSources?this.buildDiffEdits(!0):this.buildAllEdits(),updated_at:Date.now(),...this.displayTitle&&{title:this.displayTitle},...this.suggestedSavePath&&{suggested_path:this.suggestedSavePath},...this.zNames&&{z_names:[...this.zNames]},...this.zSources?.size&&{z_sources:[...this.zSources]},...this.isLiveSnapshot&&{live:{z:this.liveZ,x:this.liveOriginX,y:this.liveOriginY}}}}static fromDraft(e){let t=r.createBlank(e.width,e.height,e.z_levels?.length||1);if(t.displayTitle=e.title,t.suggestedSavePath=e.suggested_path,e.z_names&&(t.zNames=new Map(e.z_names)),e.z_sources){t.zSources=new Map(e.z_sources);let n=jr(e);for(let i of t.zLevels)n.has(i)||(t.layers.delete(i),t.originals.delete(i))}return e.live&&(t.isLiveSnapshot=!0,t.liveZ=e.live.z,t.liveOriginX=e.live.x,t.liveOriginY=e.live.y),t.applyDraftSnapshot(e),t.switchZ(e.z),t}applyDraftSnapshot(e){if(e.format!=="dmrun-world-doc-v2")throw new Error("Unsupported draft format");let t=0;this.beginBatch("restore_draft");for(let n of e.edits)if(this.hasZLoaded(n.z)&&this.setTileStack(n.x,n.y,n.stack,n.z)&&t++,n.repeat)for(let[i,a,o]of n.repeat)this.hasZLoaded(o)&&this.setTileStack(i,a,n.stack,o)&&t++;return this.commitBatch(),t}};function jr(r){return new Set(r.edits.flatMap(e=>[e.z,...(e.repeat??[]).map(([,,t])=>t)]))}var $r=1,_u=2,Qo=4,Cu=8,Eu=16,el=1,tl=2,nl=4,il=8,rl=16,al=32,sl=64,ol=128,Au=/\/(wall|r_wall|table|window|grille|carpet|catwalk|shuttle|mineral|sandstone|cult|wood|titanium|plastitanium|abductor|clockwork|lattice|railing)(\/|$)/i,Iu=/^(.+)-(\d+)$/,Du=/^\/turf\/closed\/wall(\/|$)/i,Ru=/^\/obj\/(machinery\/door\/airlock|structure\/window\/(reinforced\/)?fulltile|effect\/spawner\/structure\/window)(\/|$)/i;function ll(r,e){let t=ai(r,e);if(t)return t;if(!r||r.type_count===0)return yo(e)}function Ya(r,e){if(r.vars?.length)for(let t=r.vars.length-1;t>=0;t--){let n=r.vars[t];if(n.key===e){let i=n.value.trim();return!i||i==="null"?"":i.length>=2&&(i.startsWith('"')&&i.endsWith('"')||i.startsWith("'")&&i.endsWith("'"))?i.slice(1,-1):i}}}function Jo(r,e){if(r.vars?.length)for(let t=r.vars.length-1;t>=0;t--){let n=r.vars[t];if(n.key===e){let i=Number(n.value.trim());return Number.isFinite(i)?i:void 0}}}function zu(r,e){let t=Jo(r,"smoothing_flags");if(t!==void 0)return t|0;if(e?.smoothing_flags)return e.smoothing_flags|0;let n=Jo(r,"smooth");if(n&&n>0){let a=$r;return n&4&&(a|=_u),n&8&&(a|=Qo),a}let i=Ya(r,"icon_state")??e?.icon_state??"";return e?.base_icon_state&&i===`${e.base_icon_state}-0`||i.endsWith("-0")&&Au.test(r.path||"")?$r:0}function Bu(r,e){let t=Ya(r,"base_icon_state");if(t)return t;if(e?.base_icon_state)return e.base_icon_state;let n=Ya(r,"icon_state")??e?.icon_state??"";if(!n)return"";let i=Iu.exec(n);return i?i[1]:n}function Ua(r){let t=(r.startsWith("/")?r.slice(1):r).split("/");return t.length>=4&&t[0]==="turf"&&t[1]==="open"&&t[2]==="floor"?"/"+t.slice(0,4).join("/"):"/"+t.slice(0,Math.min(3,t.length)).join("/")}function Ou(r,e,t){let n=t?.smoothing_groups,i=e.path||"";for(let a=0;a<r.length;a++){let o=r[a];if(o&&(n&&n.length>0&&n.includes(o)||o.charCodeAt(0)===47&&(i===o||i.startsWith(o+"/"))))return!0}return!1}function Vu(r,e,t,n,i,a,o){if(a.kind==="area"||a.path.startsWith("/area"))return!1;let s=e?.can_smooth_with,c=e?.smoothing_groups;if(s&&s.length>0)return!!(Ou(s,a,o)||!o&&a.path===r.path);if(c&&c.length>0){let l=o?.smoothing_groups;if(l&&l.length>0){for(let d=0;d<c.length;d++)if(l.includes(c[d]))return!0;return!1}if(o)return!1}return!!(a.path===r.path||a.kind===r.kind&&Ua(a.path)===t||(i&Cu)!==0&&Ua(a.path)===t||n&&Ru.test(a.path))}function Hu(r,e,t,n,i,a,o){let s=(a&Qo)!==0,c=Ua(n.path||""),l=Du.test(n.path||""),d=(P,v)=>{if(P<1||P>r.width||v<1||v>r.height)return s;let T=r.getStack(P,v);if(!T||T.length===0)return!1;for(let L=0;L<T.length;L++){let y=T[L];if(y.kind==="area")continue;let w=ll(o,y.path);if(Vu(n,i,c,l,a,y,w))return!0}return!1},h=d(e,t+1),f=d(e,t-1),b=d(e+1,t),x=d(e-1,t),k=(h?el:0)|(f?tl:0)|(b?nl:0)|(x?il:0);return h&&b&&d(e+1,t+1)&&(k|=rl),h&&x&&d(e-1,t+1)&&(k|=al),f&&b&&d(e+1,t-1)&&(k|=sl),f&&x&&d(e-1,t-1)&&(k|=ol),k}function ju(r){let e=(r&el)!==0,t=(r&tl)!==0,n=(r&nl)!==0,i=(r&il)!==0,a=(r&rl)!==0,o=(r&al)!==0,s=(r&sl)!==0,c=(r&ol)!==0;return[{state:e&&i?o?"1-f":"1-nw":e?"1-n":i?"1-w":"1-i",dir:2},{state:e&&n?a?"2-f":"2-ne":e?"2-n":n?"2-e":"2-i",dir:2},{state:t&&i?c?"3-f":"3-sw":t?"3-s":i?"3-w":"3-i",dir:2},{state:t&&n?s?"4-f":"4-se":t?"4-s":n?"4-e":"4-i",dir:2}]}function cl(r,e,t,n,i){if(n.kind==="area"||n.kind==="mob")return;let a=ll(i,n.path),o=zu(n,a);if(o===0)return;let s=Hu(r,e,t,n,a,o,i);if((o&Eu)!==0&&(o&$r)===0)return ju(s);let c=Bu(n,a);if(c)return[{state:`${c}-${s}`,dir:2}]}var Wi=8,Zi=16,Ka=8192,$u=/^(.+)-(\d+)$/,Nu=`#version 300 es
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
`,Fu=`#version 300 es
precision highp float;
precision highp int;
precision highp sampler2D;

in vec2 v_uv;
in vec4 v_color;
flat in int v_texSlot;

uniform sampler2D u_tex[${Wi}];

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
`;function dl(r){let e=Math.round(Math.max(0,Math.min(1,r[0]))*255),t=Math.round(Math.max(0,Math.min(1,r[1]))*255),n=Math.round(Math.max(0,Math.min(1,r[2]))*255),i=Math.max(0,Math.min(1,r[3]));return`rgba(${e},${t},${n},${i})`}function Zu(r){return typeof HTMLImageElement<"u"&&r instanceof HTMLImageElement?{w:r.naturalWidth||r.width||1,h:r.naturalHeight||r.height||1}:{w:r.width||1,h:r.height||1}}function Wu(r){let e=r.replace(/^\/area\/?/,"");if(!e)return"area";let t=e.split("/");return t.length<=2?t.join("/"):t.slice(-2).join("/")}function Qa(r){return r==="/area/space"||r.startsWith("/area/space/")||r==="/area/template_noop"}function fl(r){return r==="/turf/open/openspace"||r.startsWith("/turf/open/openspace/")}function ul(r){if(!r)return!1;for(let e=0;e<r.length;e++){let t=r[e];if((t.kind==="turf"||t.path.startsWith("/turf"))&&fl(t.path))return!0}return!1}function qa(r,e){return[r[0]*e[0],r[1]*e[1],r[2]*e[2],r[3]]}var Xu=[.68,.72,.8],Gu=[.48,.52,.62];function pl(r){switch(r){case"area":return 1;case"turf":return 2;case"decals":return 2.04;case"disposals":return 2.35;case"pipes":return 2.4;case"cables":return 2.44;case"objects":return 3;case"mobs":return 4;case"helpers":return 10}}function Ja(r){switch(r){case"turf":return{w:32,h:32,ox:0,oy:0};case"decals":return{w:28,h:28,ox:2,oy:2};case"cables":return{w:12,h:12,ox:4,oy:10};case"pipes":return{w:12,h:12,ox:16,oy:10};case"disposals":return{w:14,h:14,ox:9,oy:9};case"helpers":return{w:12,h:12,ox:18,oy:18};case"mobs":return{w:20,h:24,ox:6,oy:4};default:return{w:22,h:22,ox:5,oy:5}}}function Yu(r){switch(r){case"pick":return[.24,.96,.52,.96];case"delete":return[1,.3,.36,.96];case"select":return[1,.78,.26,.96];default:return[1,1,1,.62]}}function Uu(r){switch(r){case"error":return[.96,.24,.3,.95];case"warning":return[.98,.72,.16,.95];case"info":return[.24,.84,.98,.92]}}var Ku={strongWall:[182,198,216],wall:[142,162,186],door:[222,172,74],window:[88,192,236],lava:[228,78,34],water:[34,82,138],space:[10,18,34],plating:[44,52,64],mob:[96,220,140],object:[84,108,134],floor:[52,66,86]},qu={strongWall:[206,206,206],wall:[164,164,164],door:[150,132,98],window:[116,130,142],lava:[140,76,52],water:[58,76,96],space:[20,20,20],plating:[46,46,46],mob:[132,150,132],object:[94,94,94],floor:[68,68,68]};function hl(r,e){if(!r||r.length===0)return e?[14,14,14,255]:[8,15,28,255];let t="",n="",i=!1,a=!1,o=!1,s=!1,c=!1,l=!1,d=!1,h=!1,f=!1,b=!1;for(let T=0;T<r.length;T++){let L=r[T],y=L.path||"",w=y.toLowerCase();if(L.kind==="area"||w.startsWith("/area")){t=y;continue}if(L.kind==="turf"||w.startsWith("/turf")){n=w,w.includes("space")||w.includes("openspace")||w.includes("open_space")?d=!0:w.includes("r_wall")||w.includes("reinforced")?(a=!0,i=!0):w.includes("wall")||w.includes("/closed/")?i=!0:w.includes("lava")?h=!0:w.includes("water")||w.includes("chasm")?f=!0:w.includes("plating")&&(b=!0);continue}if(L.kind==="mob"){l=!0;continue}w.includes("window")||w.includes("grille")?o=!0:w.includes("door")||w.includes("airlock")?s=!0:!w.includes("effect/")&&!w.includes("cable")&&!w.includes("pipe")&&(c=!0)}let x=a?"strongWall":i?"wall":s?"door":o?"window":h?"lava":f?"water":d||!n?"space":b?"plating":l?"mob":c?"object":"floor",[k,P,v]=(e?qu:Ku)[x];if(!e&&t&&!d&&!i&&!s&&!o&&!Qa(t)){let T=si(t,1),L=.24;k=Math.round(k*(1-L)+T[0]*255*L),P=Math.round(P*(1-L)+T[1]*255*L),v=Math.round(v*(1-L)+T[2]*255*L)}return[k,P,v,255]}var Nr=class{constructor(e,t){this._canvas=e;this._atlas=t;this.initWebGL2()?this.backend="webgl2":(this.backend="canvas2d",this.ctx2d=this._canvas.getContext("2d")),this.unwatch=t.watch?.(()=>{this.sceneCache=void 0}),typeof t?.onEvict=="function"&&(this.unsubscribeEvict=t.onEvict(n=>{this.sceneCache=void 0,this.deleteTextureForSource(n)})),this.backend==="webgl2"&&typeof e.addEventListener=="function"&&(this.onContextLostBound=n=>{n.preventDefault(),this.contextLost=!0},this.onContextRestoredBound=()=>{this.contextLost=!1,this.textures.clear(),this.initWebGL2()},e.addEventListener("webglcontextlost",this.onContextLostBound),e.addEventListener("webglcontextrestored",this.onContextRestoredBound))}_canvas;_atlas;backend;gl=null;ctx2d=null;program=null;vao=null;quadVbo=null;instanceVbo=null;uCamera=null;uViewport=null;uTex=null;whiteTex=null;textures=new Map;instanceData=new Float32Array(Ka*Zi);instanceCount=0;batchTextures=[];currentLinearFilter=!1;contextLost=!1;drawList=[];areaLabels=new Map;spriteIds=new WeakMap;nextSpriteId=0;lastTint;variants=new Map;variantPixels=0;sceneCache;unwatch;lastMinimap;minimapCache=null;disposed=!1;unsubscribeEvict;onContextLostBound;onContextRestoredBound;initWebGL2(){let e=null;try{e=this._canvas.getContext("webgl2",{alpha:!1,antialias:!1,depth:!1,stencil:!1,powerPreference:"high-performance",preserveDrawingBuffer:!1})}catch{e=null}if(!e)return!1;let t=(f,b)=>{let x=e.createShader(f);return x?(e.shaderSource(x,b),e.compileShader(x),e.getShaderParameter(x,e.COMPILE_STATUS)?x:(e.deleteShader(x),null)):null},n=t(e.VERTEX_SHADER,Nu),i=t(e.FRAGMENT_SHADER,Fu);if(!n||!i)return n&&e.deleteShader(n),i&&e.deleteShader(i),!1;let a=e.createProgram();if(!a)return e.deleteShader(n),e.deleteShader(i),!1;if(e.attachShader(a,n),e.attachShader(a,i),e.linkProgram(a),e.deleteShader(n),e.deleteShader(i),!e.getProgramParameter(a,e.LINK_STATUS))return e.deleteProgram(a),!1;let o=e.createVertexArray(),s=e.createBuffer(),c=e.createBuffer();if(!o||!s||!c)return o&&e.deleteVertexArray(o),s&&e.deleteBuffer(s),c&&e.deleteBuffer(c),e.deleteProgram(a),!1;e.bindVertexArray(o),e.bindBuffer(e.ARRAY_BUFFER,s),e.bufferData(e.ARRAY_BUFFER,new Float32Array([0,0,1,0,0,1,1,1]),e.STATIC_DRAW),e.enableVertexAttribArray(0),e.vertexAttribPointer(0,2,e.FLOAT,!1,0,0),e.vertexAttribDivisor(0,0),e.bindBuffer(e.ARRAY_BUFFER,c),e.bufferData(e.ARRAY_BUFFER,this.instanceData.byteLength,e.STREAM_DRAW);let l=Zi*4;for(let f=1;f<=4;f++)e.enableVertexAttribArray(f),e.vertexAttribPointer(f,4,e.FLOAT,!1,l,(f-1)*16),e.vertexAttribDivisor(f,1);e.bindVertexArray(null),e.bindBuffer(e.ARRAY_BUFFER,null),e.useProgram(a),this.uCamera=e.getUniformLocation(a,"u_camera"),this.uViewport=e.getUniformLocation(a,"u_viewport"),this.uTex=e.getUniformLocation(a,"u_tex[0]");let d=new Int32Array(Wi);for(let f=0;f<Wi;f++)d[f]=f;e.uniform1iv(this.uTex,d);let h=e.createTexture();return h&&(e.activeTexture(e.TEXTURE0),e.bindTexture(e.TEXTURE_2D,h),e.texParameteri(e.TEXTURE_2D,e.TEXTURE_MIN_FILTER,e.NEAREST),e.texParameteri(e.TEXTURE_2D,e.TEXTURE_MAG_FILTER,e.NEAREST),e.texParameteri(e.TEXTURE_2D,e.TEXTURE_WRAP_S,e.CLAMP_TO_EDGE),e.texParameteri(e.TEXTURE_2D,e.TEXTURE_WRAP_T,e.CLAMP_TO_EDGE),e.texImage2D(e.TEXTURE_2D,0,e.RGBA,1,1,0,e.RGBA,e.UNSIGNED_BYTE,new Uint8Array([255,255,255,255]))),this.whiteTex=h,e.disable(e.DEPTH_TEST),e.disable(e.CULL_FACE),e.enable(e.BLEND),e.blendEquation(e.FUNC_ADD),e.blendFuncSeparate(e.SRC_ALPHA,e.ONE_MINUS_SRC_ALPHA,e.ONE,e.ONE_MINUS_SRC_ALPHA),this.gl=e,this.program=a,this.vao=o,this.quadVbo=s,this.instanceVbo=c,!0}cssSize(){if(typeof this._canvas.getBoundingClientRect=="function"){let n=this._canvas.getBoundingClientRect();if(n&&n.width>0&&n.height>0)return{left:n.left,top:n.top,width:n.width,height:n.height}}let e=this._canvas.clientWidth||this._canvas.width||1,t=this._canvas.clientHeight||this._canvas.height||1;return{left:0,top:0,width:e,height:t}}sizeCanvas(){let e=this.cssSize(),t=this._canvas.ownerDocument?.defaultView?.devicePixelRatio||(typeof window<"u"?window.devicePixelRatio:0)||1,n=Math.min(Math.max(1,t),8192/Math.max(1,e.width,e.height),Math.sqrt(16e6/Math.max(1,e.width*e.height))),i=Math.max(1,Math.round(e.width*n)),a=Math.max(1,Math.round(e.height*n));return this._canvas.width!==i&&(this._canvas.width=i),this._canvas.height!==a&&(this._canvas.height=a),{cssW:e.width,cssH:e.height,backingW:i,backingH:a,dpr:i/Math.max(1,e.width)}}screenToTile(e,t,n){let{left:i,top:a,width:o,height:s}=this.cssSize(),c=Math.max(1,n.zoom),l=e-i,d=t-a,h=n.x+(l-o*.5)/c,f=n.y-(d-s*.5)/c;return{x:Math.floor(h+.5)||0,y:Math.ceil(f-.5)||0}}tileToScreen(e,t,n){let{width:i,height:a}=this.cssSize(),o=Math.max(1,n.zoom),s=i*.5+(e-n.x-.5)*o,c=a*.5+(n.y-t-.5)*o;return{left:s,top:c,size:o}}invalidateAll(){this.sceneCache=void 0,this._atlas.beginViewport?.(""),this.drawList.length=0,this.lastMinimap=void 0,this.minimapCache=null}deleteTextureForSource(e){let t=this.textures.get(e);t&&(this.instanceCount&&this.batchTextures.includes(t.tex)&&this.flushGLBatch(),this.textures.delete(e),this.gl&&!this.gl.isContextLost()&&this.gl.deleteTexture(t.tex))}getOrUploadTexture(e,t){let n=this.gl;if(!n||this.contextLost)return null;let i=this.textures.get(e);if(i){if(i.filterLinear!==t){n.activeTexture(n.TEXTURE0),n.bindTexture(n.TEXTURE_2D,i.tex);let a=t?n.LINEAR:n.NEAREST;n.texParameteri(n.TEXTURE_2D,n.TEXTURE_MIN_FILTER,a),n.texParameteri(n.TEXTURE_2D,n.TEXTURE_MAG_FILTER,a),i.filterLinear=t}}else{this.textures.size>=2048&&this.deleteTextureForSource(this.textures.keys().next().value);let a=n.createTexture();if(!a)return null;let o=Zu(e);n.activeTexture(n.TEXTURE0),n.bindTexture(n.TEXTURE_2D,a),n.pixelStorei(n.UNPACK_FLIP_Y_WEBGL,!1),n.pixelStorei(n.UNPACK_PREMULTIPLY_ALPHA_WEBGL,!1);let s=t?n.LINEAR:n.NEAREST;n.texParameteri(n.TEXTURE_2D,n.TEXTURE_MIN_FILTER,s),n.texParameteri(n.TEXTURE_2D,n.TEXTURE_MAG_FILTER,s),n.texParameteri(n.TEXTURE_2D,n.TEXTURE_WRAP_S,n.CLAMP_TO_EDGE),n.texParameteri(n.TEXTURE_2D,n.TEXTURE_WRAP_T,n.CLAMP_TO_EDGE),n.texImage2D(n.TEXTURE_2D,0,n.RGBA,n.RGBA,n.UNSIGNED_BYTE,e),i={tex:a,width:o.w,height:o.h,filterLinear:t},this.textures.set(e,i)}return i}flushGLBatch(){let e=this.gl;if(!(!e||this.instanceCount===0)){for(let t=0;t<Wi;t++)e.activeTexture(e.TEXTURE0+t),e.bindTexture(e.TEXTURE_2D,t<this.batchTextures.length?this.batchTextures[t]:this.whiteTex);e.bindBuffer(e.ARRAY_BUFFER,this.instanceVbo),e.bufferData(e.ARRAY_BUFFER,this.instanceData.byteLength,e.STREAM_DRAW),e.bufferSubData(e.ARRAY_BUFFER,0,this.instanceData,0,this.instanceCount*Zi),e.drawArraysInstanced(e.TRIANGLE_STRIP,0,4,this.instanceCount),this.instanceCount=0,this.batchTextures.length=0}}pushGLSolid(e,t,n,i,a,o,s){this.instanceCount>=Ka&&this.flushGLBatch();let c=this.instanceCount*Zi,l=this.instanceData;l[c]=e,l[c+1]=t,l[c+2]=n,l[c+3]=i,l[c+4]=a,l[c+5]=o,l[c+6]=-1,l[c+7]=0,l[c+8]=0,l[c+9]=0,l[c+10]=1,l[c+11]=1,l[c+12]=s[0],l[c+13]=s[1],l[c+14]=s[2],l[c+15]=s[3],this.instanceCount++}pushGLSprite(e,t,n,i,a,o,s,c){let l=this.getOrUploadTexture(s.source,this.currentLinearFilter);if(!l)return;let d=this.batchTextures.indexOf(l.tex);d<0&&(this.batchTextures.length>=Wi&&this.flushGLBatch(),d=this.batchTextures.length,this.batchTextures.push(l.tex)),this.instanceCount>=Ka&&(this.flushGLBatch(),d=0,this.batchTextures.push(l.tex));let h=s.u0??s.sx/l.width,f=s.v0??s.sy/l.height,b=s.u1??(s.sx+s.sw)/l.width,x=s.v1??(s.sy+s.sh)/l.height;if(this.currentLinearFilter&&(s.sw<l.width||s.sh<l.height)){let v=Math.min(.5/l.width,(b-h)*.25),T=Math.min(.5/l.height,(x-f)*.25);h+=v,b-=v,f+=T,x-=T}let k=this.instanceCount*Zi,P=this.instanceData;P[k]=e,P[k+1]=t,P[k+2]=n,P[k+3]=i,P[k+4]=a,P[k+5]=o,P[k+6]=d,P[k+7]=0,P[k+8]=h,P[k+9]=f,P[k+10]=b,P[k+11]=x,P[k+12]=c[0],P[k+13]=c[1],P[k+14]=c[2],P[k+15]=c[3],this.instanceCount++}resolveSmoothedSprites(e,t,n,i,a){let o=rn(a.icon)?void 0:this._atlas.getIndex();if(!a.gagsConfig&&a.icon){let s=cl(e,t,n,i,o);if(s&&s.length>0){if(s.length===1){let c=s[0],l=this._atlas.hasSheetState(a.icon,c.state);if(l===!0)return[{sprite:this._atlas.getSprite({...a,state:c.state,dir:c.dir}),dx:c.dx??0,dy:c.dy??0}];if(l===!1){let d=$u.exec(c.state);if(d){let h=Number(d[2]),f=h&15;if(f!==h){let b=`${d[1]}-${f}`;if(this._atlas.hasSheetState(a.icon,b)===!0)return[{sprite:this._atlas.getSprite({...a,state:b,dir:c.dir}),dx:c.dx??0,dy:c.dy??0}]}}}}else if(this._atlas.hasSheetState(a.icon,s[0].state)===!0)return s.map(l=>({sprite:this._atlas.getSprite({...a,state:l.state,dir:l.dir}),dx:l.dx??0,dy:l.dy??0}))}}return[{sprite:this._atlas.getSprite(a),dx:0,dy:0}]}getAreaLabelTexture(e){let t=this.areaLabels.get(e);if(t)return t;let n=this._canvas.ownerDocument;if(!n||typeof n.createElement!="function")return null;let i=n.createElement("canvas"),a=i.getContext("2d");if(!a)return null;let o=Wu(e);a.font="600 11px ui-monospace, SFMono-Regular, Menlo, monospace";let s=Math.ceil(a.measureText(o).width),c=Math.min(220,Math.max(36,s+14)),l=18;if(i.width=c,i.height=l,a.fillStyle="rgba(8, 16, 28, 0.78)",a.fillRect(0,0,c,l),a.strokeStyle=dl(si(e,.85)),a.lineWidth=1,a.strokeRect(.5,.5,c-1,l-1),a.font="600 11px ui-monospace, SFMono-Regular, Menlo, monospace",a.fillStyle="#eef6ff",a.textBaseline="middle",a.textAlign="center",a.fillText(o,c*.5,l*.5+.5,c-8),this.areaLabels.size>=256){let h=this.areaLabels.keys().next().value;this.deleteTextureForSource(this.areaLabels.get(h).canvas),this.areaLabels.delete(h)}let d={canvas:i,width:c,height:l};return this.areaLabels.set(e,d),d}render(e,t){if(this.disposed||this.contextLost)return;let n=e.consumeDirty?.(),{camera:i}=t;if(!(i.zoom>0))return;let a=this.sizeCanvas(),{cssW:o,cssH:s,backingW:c,backingH:l,dpr:d}=a,h=Math.max(1,i.zoom),f=h*d,b=f/32,x=o/h*.5,k=s/h*.5,P=Math.max(1,Math.floor(i.x-x)-2),v=Math.min(e.width,Math.ceil(i.x+x)+2),T=Math.max(1,Math.floor(i.y-k)-2),L=Math.min(e.height,Math.ceil(i.y+k)+2),y=JSON.stringify([e.revision,e.width,e.height,e.z,P,v,T,L,t.multiZPreview,i.zoom>=10,t.filter]);if(n==="all"||n?.size||this.sceneCache?.source!==e||this.sceneCache.key!==y){this._atlas.beginViewport?.(y);let E=this.buildDrawList(e,t,P,v,T,L);this.sceneCache={source:e,key:y,...E}}let{areaGrid:w,areaCentroids:C}=this.sceneCache,M=this.drawList,_={source:e,opts:t,minX:P,maxX:v,minY:T,maxY:L,tilePx:f,iconScale:b,dpr:d,backingW:c,backingH:l,areaGrid:w,areaCentroids:C};return this.backend==="webgl2"&&this.gl&&this.program&&this.vao?this.renderWebGL2(M,_):this.ctx2d&&this.renderCanvas2D(M,_),a}buildDrawList(e,t,n,i,a,o){let{filter:s,camera:c}=t,l=this._atlas.getIndex(),d=this.drawList,h=new Map;d.length=0;let f=(s.areaTint||s.areaLabels)&&s.visible.area,b=f?new Map:null,x=s.areaLabels&&s.visible.area&&c.zoom>=10?new Map:null,k=(M,_,E,H,z,V,$,oe)=>{for(let ee=0;ee<H.length;ee++){let J=H[ee],ue=ai(l,J.path),Ee=sn(J,ue);if(Ee==="area"){if(oe&&f&&pt(J,s,ue)){let te=(E-1)*e.width+(_-1);if(b.set(te,J.path),x&&!Qa(J.path)){let Q=x.get(J.path);Q||(Q={sx:0,sy:0,count:0},x.set(J.path,Q)),Q.sx+=_,Q.sy+=E,Q.count++}}continue}if($&&Ee==="turf"&&fl(J.path)||!pt(J,s,ue))continue;h.has(J)||h.set(J,this._atlas.resolveVisual(J));let le=h.get(J);if(le){if(le.color[3]<=.002)continue;let te=this.resolveSmoothedSprites(M,_,E,J,le),Q=V?qa(le.color,V):le.color,de=!1;for(let N=0;N<te.length;N++){let re=te[N];re.sprite&&(de=!0,d.push({zOffset:z,plane:le.plane,layer:le.layer,y:E,stackIndex:ee,x:_,widthPx:re.sprite.width,heightPx:re.sprite.height,pixelOffX:le.pixelX+re.dx,pixelOffY:le.pixelY+re.dy,sprite:re.sprite,matrix:le.matrix,color:Q}))}if(!de){let N=Ja(Ee),re=Ir(Ee,J.path);d.push({zOffset:z,plane:le.plane,layer:le.layer,y:E,stackIndex:ee,x:_,widthPx:N.w,heightPx:N.h,pixelOffX:N.ox,pixelOffY:N.oy,color:V?qa(re,V):re})}}else{let te=Ja(Ee),Q=Ir(Ee,J.path);d.push({zOffset:z,plane:ue?.plane??0,layer:ue?.layer??pl(Ee),y:E,stackIndex:ee,x:_,widthPx:te.w,heightPx:te.h,pixelOffX:te.ox,pixelOffY:te.oy,color:V?qa(Q,V):Q})}}},P=!!(t.multiZPreview&&e.z>1&&typeof e.hasZLoaded=="function"),v=e.z-1,T=e.z-2,L=P&&e.hasZLoaded(v),y=P&&T>=1&&e.hasZLoaded(T),w=L?{width:e.width,height:e.height,z:v,revision:e.revision,getStack:(M,_)=>e.getStack(M,_,v)}:null,C=y?{width:e.width,height:e.height,z:T,revision:e.revision,getStack:(M,_)=>e.getStack(M,_,T)}:null;for(let M=a;M<=o;M++)for(let _=n;_<=i;_++){let E=e.getStack(_,M);if(!E||E.length===0)continue;let H=!1;if(L&&ul(E)){let z=e.getStack(_,M,v);if(z&&z.length>0){H=!0;let V=!1;if(y&&ul(z)){let $=e.getStack(_,M,T);$&&$.length>0&&(V=!0,k(C,_,M,$,-2,Gu,!1,!1))}k(w,_,M,z,-1,Xu,V,!1)}}k(e,_,M,E,0,null,H,!0)}return d.sort((M,_)=>M.zOffset-_.zOffset||M.plane-_.plane||M.layer-_.layer||_.y-M.y||M.stackIndex-_.stackIndex),{areaGrid:b,areaCentroids:x}}renderWebGL2(e,t){let n=this.gl,{opts:i,tilePx:a,iconScale:o,backingW:s,backingH:c}=t,{camera:l}=i;n.viewport(0,0,s,c),i.neutral?n.clearColor(.063,.063,.063,1):i.lightTheme?n.clearColor(.84,.88,.93,1):n.clearColor(.03,.06,.11,1),n.clear(n.COLOR_BUFFER_BIT),n.useProgram(this.program),n.bindVertexArray(this.vao),n.uniform4f(this.uCamera,l.x,l.y,a,o),n.uniform2f(this.uViewport,s,c),this.currentLinearFilter=a<12,this.instanceCount=0,this.batchTextures.length=0;for(let d=0;d<e.length;d++){let h=e[d];if(h.sprite){let f=h.matrix?this.variant(h.sprite,h.matrix):h.sprite;this.pushGLSprite(h.x,h.y,h.widthPx,h.heightPx,h.pixelOffX,h.pixelOffY,f,h.color)}else this.pushGLSolid(h.x,h.y,h.widthPx,h.heightPx,h.pixelOffX,h.pixelOffY,h.color)}this.emitOverlays(t,{solid:(d,h,f,b,x,k,P)=>this.pushGLSolid(d,h,f,b,x,k,P),sprite:(d,h,f,b,x,k,P,v)=>this.pushGLSprite(d,h,f,b,x,k,P,v)}),this.flushGLBatch(),n.bindVertexArray(null)}variant(e,t){let n=this.spriteIds.get(e);n===void 0&&this.spriteIds.set(e,n=++this.nextSpriteId);let i=n+":"+t.join(","),a=this.variants.get(i);if(a)return a;let{sw:o,sh:s}=e,c=o*s,l=4*1024*1024;if(c<=0||c>l)return e;let d=this._canvas.ownerDocument?.createElement("canvas");if(!d)return e;d.width=o,d.height=s;let h=d.getContext("2d",{willReadFrequently:!0});if(!h)return e;h.drawImage(e.source,e.sx,e.sy,o,s,0,0,o,s);let f=h.getImageData(0,0,o,s);for(no(f.data,t),h.putImageData(f,0,0);this.variants.size>=512||this.variantPixels+c>l;){let x=this.variants.keys().next().value,k=this.variants.get(x);this.deleteTextureForSource(k.source),this.variants.delete(x),this.variantPixels-=k.sw*k.sh}let b={source:d,sx:0,sy:0,sw:o,sh:s,width:e.width,height:e.height};return this.variants.set(i,b),this.variantPixels+=c,b}drawTintedCanvas2D(e,t,n,i,a,o,s){let[c,l,d,h]=n;if(h<=.002)return;if(c!==1||l!==1||d!==1){let b=this.lastTint;if(b?.sprite===t&&b.r===c&&b.g===l&&b.b===d)t=b.result;else{let x=this.variant(t,[c,0,0,0,0,l,0,0,0,0,d,0,0,0,0,1,0,0,0,0]);this.lastTint={sprite:t,r:c,g:l,b:d,result:x},t=x}}let f=e.globalAlpha;e.globalAlpha=h,e.drawImage(t.source,t.sx,t.sy,t.sw,t.sh,i,a,o,s),e.globalAlpha=f}renderCanvas2D(e,t){let n=this.ctx2d,{opts:i,tilePx:a,iconScale:o,backingW:s,backingH:c}=t,{camera:l}=i;n.save(),n.imageSmoothingEnabled=a<12,n.fillStyle=i.neutral?"#101010":i.lightTheme?"#d6e0ed":"#08101c",n.fillRect(0,0,s,c);let d=(f,b,x,k,P,v,T)=>{if(T[3]<=.002)return;let L=s*.5+(f-l.x-.5)*a,y=c*.5+(l.y-b+.5)*a,w=x*o,C=k*o,M=L+P*o,_=y-v*o-C;n.fillStyle=dl(T),n.fillRect(M,_,w,C)},h=(f,b,x,k,P,v,T,L)=>{let y=s*.5+(f-l.x-.5)*a,w=c*.5+(l.y-b+.5)*a,C=x*o,M=k*o,_=y+P*o,E=w-v*o-M,H=Math.round(_),z=Math.round(E);this.drawTintedCanvas2D(n,T,L,H,z,Math.round(_+C)-H,Math.round(E+M)-z)};for(let f=0;f<e.length;f++){let b=e[f];if(b.sprite){let x=b.matrix?this.variant(b.sprite,b.matrix):b.sprite;h(b.x,b.y,b.widthPx,b.heightPx,b.pixelOffX,b.pixelOffY,x,b.color)}else d(b.x,b.y,b.widthPx,b.heightPx,b.pixelOffX,b.pixelOffY,b.color)}this.emitOverlays(t,{solid:d,sprite:h}),n.restore()}emitOverlays(e,t){let{source:n,opts:i,minX:a,maxX:o,minY:s,maxY:c,iconScale:l,dpr:d,areaGrid:h,areaCentroids:f}=e,{camera:b,filter:x}=i,k=d/Math.max(.01,l),P=1/Math.max(.01,l),v=(y,w,C,M,_,E)=>{let H=C*32,z=M*32,V=_;t.solid(y,w,H,V,0,0,E),t.solid(y,w,H,V,0,z-V,E),t.solid(y,w,V,z,0,0,E),t.solid(y,w,V,z,H-V,0,E)},T=(y,w,C,M)=>{let _=Math.min(12,8*k+C);for(let[E,H]of[[0,0],[1,0],[0,1],[1,1]])t.solid(y,w,_,C,E*(32-_),H*(32-C),M),t.solid(y,w,C,_,E*(32-C),H*(32-_),M)},L=(y,w,C,M,_,E,H)=>{let z=C*32,V=M*32,$=_,oe=E*2;for(let ee=0;ee<z;ee+=oe){let J=Math.min(E,z-ee);t.solid(y,w,J,$,ee,0,H),t.solid(y,w,J,$,ee,V-$,H)}for(let ee=0;ee<V;ee+=oe){let J=Math.min(E,V-ee);t.solid(y,w,$,J,0,ee,H),t.solid(y,w,$,J,z-$,ee,H)}};if(x.areaTint&&h&&h.size>0){let y=Math.max(1.5*k,1.5);for(let[w,C]of h){let M=w%n.width+1,_=Math.floor(w/n.width)+1,E=Qa(C);if(t.solid(M,_,32,32,0,0,si(C,E?.08:.26)),!E){let H=si(C,.85),z=_<n.height&&h.get(w+n.width)===C,V=_>1&&h.get(w-n.width)===C,$=M<n.width&&h.get(w+1)===C,oe=M>1&&h.get(w-1)===C;z||t.solid(M,_,32,y,0,32-y,H),V||t.solid(M,_,32,y,0,0,H),$||t.solid(M,_,y,32,32-y,0,H),oe||t.solid(M,_,y,32,0,0,H)}}}if(i.grid&&b.zoom>=8&&a<=o&&s<=c){let y=i.neutral?[0,0,0,.34]:i.lightTheme?[.12,.18,.28,.18]:[.62,.9,1,.16],w=P,C=(o-a+1)*32,M=(c-s+1)*32;for(let _=a;_<=o+1;_++)t.solid(_,s,w,M,0,0,y);for(let _=s;_<=c+1;_++)t.solid(a,_,C,w,0,0,y)}if(n.width>0&&n.height>0&&v(1,1,n.width,n.height,Math.max(1.5*k,1),i.neutral?[.45,.45,.45,1]:[.36,.74,.94,.56]),n.diffTiles&&n.diffTiles.size>0){let y=Math.max(1.5*k,1.5);for(let w of n.diffTiles){let C=w%n.width+1,M=Math.floor(w/n.width)+1;if(!(C<a||C>o||M<s||M>c)){if(i.neutral){v(C,M,1,1,y,[.94,.7,.29,.95]);continue}t.solid(C,M,32,32,0,0,[.14,.88,.78,.26]),v(C,M,1,1,y,[.32,.98,.88,.88])}}}if(n.searchHighlights&&n.searchHighlights.size>0){let y=Math.max(2*k,2);for(let w of n.searchHighlights){let C=w%n.width+1,M=Math.floor(w/n.width)+1;if(!(C<a||C>o||M<s||M>c)){if(i.neutral){v(C,M,1,1,y,[1,.45,.92,1]);continue}t.solid(C,M,32,32,0,0,[.96,.28,.86,.28]),v(C,M,1,1,y,[1,.84,.24,.96])}}}if(n.lintHighlights&&n.lintHighlights.size>0){let y=Math.max(1.5*k,1.5);for(let[w,C]of n.lintHighlights){let M=w%n.width+1,_=Math.floor(w/n.width)+1;if(M<a||M>o||_<s||_>c)continue;let E=Uu(C);t.solid(M,_,32,32,0,0,[E[0],E[1],E[2],.2]),v(M,_,1,1,y,E),t.solid(M,_,9,9,22,22,[.04,.07,.12,.9]),t.solid(M,_,7,7,23,23,E)}}if(f&&f.size>0)for(let[y,w]of f){if(w.count===0)continue;let C=this.getAreaLabelTexture(y);if(!C)continue;let M=w.sx/w.count,_=w.sy/w.count,E=C.width*k,H=C.height*k,z={source:C.canvas,sx:0,sy:0,sw:C.width,sh:C.height,width:C.width,height:C.height,u0:0,v0:0,u1:1,v1:1};t.sprite(M,_,E,H,16-E*.5,16-H*.5,z,[1,1,1,.96])}if(i.ghost&&i.ghost.points.length>0&&this.emitGhostPreview(i.ghost,e,t,v),i.neutral&&i.selection&&i.selection.width>0&&i.selection.height>0){let y=i.selection;y.width*y.height>1&&t.solid(y.x,y.y,y.width*32,y.height*32,0,0,[.25,.51,1,.12]),v(y.x,y.y,y.width,y.height,4*k,[.04,.1,.22,1]),v(y.x,y.y,y.width,y.height,3*k,[.25,.51,1,1])}else if(i.selection&&i.selection.width>0&&i.selection.height>0){let y=i.selection;t.solid(y.x,y.y,y.width*32,y.height*32,0,0,[.34,.8,1,.14]);let w=Math.max(3*k,2.5),C=Math.max(1.5*k,1.5);v(y.x,y.y,y.width,y.height,w,[.03,.08,.14,.85]),L(y.x,y.y,y.width,y.height,C,Math.max(6*k,4),[.46,.94,1,.98])}if(i.hover){let y=i.hover;if(y.x>=a&&y.x<=o&&y.y>=s&&y.y<=c){let w=Yu(y.color);if(i.neutral)T(y.x,y.y,4*k,[0,0,0,.8]),T(y.x,y.y,2*k,y.color==="pick"||y.color==="delete"?w:[1,1,1,1]);else{let C=Math.max(3*k,2.5),M=Math.max(1.5*k,1.5);v(y.x,y.y,1,1,C,[.03,.08,.14,.85]),v(y.x,y.y,1,1,M,w);let _=Math.max(4*k,4);t.solid(y.x,y.y,_,_,-_*.25,-_*.25,w),t.solid(y.x,y.y,_,_,32-_*.75,-_*.25,w),t.solid(y.x,y.y,_,_,-_*.25,32-_*.75,w),t.solid(y.x,y.y,_,_,32-_*.75,32-_*.75,w)}}}n.player&&this.emitPlayerMarker(n.player,t)}emitGhostPreview(e,t,n,i){let{minX:a,maxX:o,minY:s,maxY:c,iconScale:l,dpr:d}=t,h=d/Math.max(.01,l),f=Math.max(1.5*h,1.5),b=e.valid?[.58,1,.72,.72]:[1,.44,.46,.72],x=e.valid?[.24,.94,.56,.2]:[.96,.24,.3,.26],k=e.valid?[.4,1,.66,.94]:[1,.44,.48,.96],P=(v,T,L)=>{if(v<a||v>o||T<s||T>c)return;let y=[];for(let w=0;w<L.length;w++){let C=L[w];if(C.kind==="area")continue;let M=this._atlas.resolveVisual(C);if(M){let z=this._atlas.getSprite(M);if(z){y.push({zOffset:0,plane:M.plane,layer:M.layer,y:T,stackIndex:w,x:v,widthPx:z.width,heightPx:z.height,pixelOffX:M.pixelX,pixelOffY:M.pixelY,sprite:z,matrix:M.matrix,color:[M.color[0]*b[0],M.color[1]*b[1],M.color[2]*b[2],M.color[3]*b[3]]});continue}}let _=sn(C),E=Ja(_),H=Ir(_,C.path);y.push({zOffset:0,plane:M?.plane??0,layer:M?.layer??pl(_),y:T,stackIndex:w,x:v,widthPx:E.w,heightPx:E.h,pixelOffX:E.ox,pixelOffY:E.oy,color:[H[0]*b[0],H[1]*b[1],H[2]*b[2],.65]})}y.sort((w,C)=>w.plane-C.plane||w.layer-C.layer||w.stackIndex-C.stackIndex);for(let w=0;w<y.length;w++){let C=y[w];if(C.sprite){let M=C.matrix?this.variant(C.sprite,C.matrix):C.sprite;n.sprite(C.x,C.y,C.widthPx,C.heightPx,C.pixelOffX,C.pixelOffY,M,C.color)}else n.solid(C.x,C.y,C.widthPx,C.heightPx,C.pixelOffX,C.pixelOffY,C.color)}};if(e.block&&e.block.width>0&&e.block.height>0){let{width:v,height:T,tiles:L}=e.block;for(let y of e.points){for(let w=0;w<T;w++)for(let C=0;C<v;C++){let M=L[w*v+C],_=y.x+C,E=y.y+w;_<a||_>o||E<s||E>c||(M&&M.length>0&&P(_,E,M),n.solid(_,E,32,32,0,0,x))}i(y.x,y.y,v,T,f*1.4,k)}return}for(let v of e.points)if(!(v.x<a||v.x>o||v.y<s||v.y>c)){if(e.mode==="erase"){n.solid(v.x,v.y,32,32,0,0,[.95,.24,.34,.34]);for(let T=0;T<6;T++){let L=6+T*3.2;n.solid(v.x,v.y,4,4,L,L,[1,.78,.74,.92]),n.solid(v.x,v.y,4,4,28-L,L,[1,.78,.74,.92])}i(v.x,v.y,1,1,f,[1,.45,.52,.95]);continue}e.prefabs&&e.prefabs.length>0&&P(v.x,v.y,e.prefabs),n.solid(v.x,v.y,32,32,0,0,x),i(v.x,v.y,1,1,f,k)}}emitPlayerMarker(e,t){let{x:n,y:i,dir:a}=e;t.solid(n,i,18,18,7,7,[.03,.09,.16,.92]),t.solid(n,i,12,12,10,10,[.24,.95,.88,.98]),t.solid(n,i,6,6,13,13,[1,.9,.42,1]);let o=0,s=0;a&1&&(s+=1),a&2&&(s-=1),a&4&&(o+=1),a&8&&(o-=1),o===0&&s===0&&(s=-1),t.solid(n,i,8,8,12+o*10,12+s*10,[.03,.09,.16,.95]),t.solid(n,i,6,6,13+o*10,13+s*10,[1,.86,.3,1])}renderMinimap(e,t,n,i,a,o=!1){if(this.disposed||t.width<=0||t.height<=0)return;let s=e.getContext("2d");if(!s)return;let c=e.width||e.clientWidth||180,l=e.height||e.clientHeight||180;e.width!==c&&(e.width=c),e.height!==l&&(e.height=l);let d=!this.minimapCache||this.minimapCache.source!==t||this.minimapCache.width!==t.width||this.minimapCache.height!==t.height||this.minimapCache.z!==t.z||this.minimapCache.revision!==t.revision||this.minimapCache.neutral!==o,h=[c,l,i,a,n.x,n.y,n.zoom,t.player?.x,t.player?.y].join(":");if(!d&&this.lastMinimap?.target===e&&this.lastMinimap.key===h)return;if(this.lastMinimap={target:e,key:h},d){let _=e.ownerDocument??this._canvas.ownerDocument,E=this.minimapCache?.canvas;if(!E&&_&&typeof _.createElement=="function"&&(E=_.createElement("canvas")),E){E.width=t.width,E.height=t.height;let H=E.getContext("2d");if(H&&typeof H.createImageData=="function"){let z=H.createImageData(t.width,t.height),V=z.data;for(let $=1;$<=t.height;$++){let ee=(t.height-$)*t.width;for(let J=1;J<=t.width;J++){let ue=hl(t.getStack(J,$),o),Ee=(ee+(J-1))*4;V[Ee]=ue[0],V[Ee+1]=ue[1],V[Ee+2]=ue[2],V[Ee+3]=ue[3]}}H.putImageData(z,0,0),this.minimapCache={source:t,canvas:E,width:t.width,height:t.height,z:t.z,revision:t.revision,neutral:o}}}}s.save(),s.fillStyle=o?"#0e0e0e":"#050b14",s.fillRect(0,0,c,l);let f=Math.min(c/t.width,l/t.height),b=t.width*f,x=t.height*f,k=(c-b)*.5,P=(l-x)*.5;if(s.imageSmoothingEnabled=!1,this.minimapCache)s.drawImage(this.minimapCache.canvas,k,P,b,x);else for(let _=1;_<=t.height;_++){let E=t.height-_;for(let H=1;H<=t.width;H++){let z=hl(t.getStack(H,_),o);s.fillStyle=`rgb(${z[0]},${z[1]},${z[2]})`,s.fillRect(k+(H-1)*f,P+E*f,Math.ceil(f),Math.ceil(f))}}if(s.strokeStyle=o?"transparent":"rgba(110, 199, 232, 0.35)",s.lineWidth=1,s.strokeRect(k+.5,P+.5,b-1,x-1),t.player){let _=k+(t.player.x-.5)*f,E=P+(t.height-t.player.y+.5)*f;s.fillStyle="#ffe066",s.fillRect(_-2,E-2,4,4)}let v=Math.max(1,n.zoom),T=Math.max(1,i/v),L=Math.max(1,a/v),y=k+(n.x-.5-T*.5)*f,w=P+(t.height-n.y+.5-L*.5)*f,C=T*f,M=L*f;s.fillStyle=o?"transparent":"rgba(92, 242, 255, 0.14)",s.fillRect(y,w,C,M),s.strokeStyle=o?"#5c94ff":"#5cf2ff",s.lineWidth=1.5,s.strokeRect(y,w,C,M),s.restore()}dispose(){if(this.disposed)return;this.disposed=!0,this.unsubscribeEvict&&(this.unsubscribeEvict(),this.unsubscribeEvict=void 0),this.onContextLostBound&&typeof this._canvas.removeEventListener=="function"&&this._canvas.removeEventListener("webglcontextlost",this.onContextLostBound),this.onContextRestoredBound&&typeof this._canvas.removeEventListener=="function"&&this._canvas.removeEventListener("webglcontextrestored",this.onContextRestoredBound);let e=this.gl;if(e&&!e.isContextLost()){for(let t of this.textures.values())e.deleteTexture(t.tex);this.whiteTex&&e.deleteTexture(this.whiteTex),this.quadVbo&&e.deleteBuffer(this.quadVbo),this.instanceVbo&&e.deleteBuffer(this.instanceVbo),this.vao&&e.deleteVertexArray(this.vao),this.program&&e.deleteProgram(this.program)}this.textures.clear(),this.batchTextures.length=0,this.drawList.length=0,this.areaLabels.clear(),this.minimapCache=null,this.lastMinimap=void 0,this.unwatch?.(),this.sceneCache=void 0,this.variants.clear(),this.lastTint=void 0,this.gl=null,this.ctx2d=null,this.program=null,this.vao=null,this.quadVbo=null,this.instanceVbo=null,this.whiteTex=null}};var Ju=`station|曙光站|Dawn Station|曙光站|暁ステーション|새벽 기지|Станция «Заря»|Estación Aurora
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
liveLinkStudioBtn|联动服主台实机|Link Studio Server|聯動服主台實機|Studio サーバー連携|Studio 서버 연동|Связать с сервером Studio|Vincular servidor Studio
liveLinkStudioTip|使用当前 Studio 登录态一键联动服主台实机，无需手动输入地址或 Admin Token|Use your active Studio login to attach to this Operator instance with zero manual token entry|使用目前 Studio 登入態一鍵聯動服主台實機，無需手動輸入位址或 Admin Token|現在の Studio ログイン状態で自動認証し、トークン入力なしで接続します|현재 Studio 로그인 상태로 토큰 입력 없이 즉시 연결합니다|Использовать текущую авторизацию Studio без ручного ввода токена|Usa tu sesión de Studio para vincular sin introducir token manual
liveDetach|断开联动|Detach|斷開聯動|連携解除|연결 해제|Отключить|Desvincular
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
noDmeBannerDismiss|关闭提示|Dismiss notice|關閉提示|閉じる|닫기|Скрыть|Cerrar aviso
browse|浏览…|Browse…|瀏覽…|参照…|찾아보기…|Обзор…|Examinar…
browseLocalDmm|浏览本地 .dmm 文件…|Browse local .dmm…|瀏覽本機 .dmm 檔案…|ローカル .dmm を開く…|로컬 .dmm 파일 열기…|Открыть локальный .dmm…|Abrir .dmm local…
switchWorkspace|选择项目文件夹 (.dme)…|Switch project folder (.dme)…|選取專案資料夾 (.dme)…|プロジェクトフォルダ (.dme)…|프로젝트 폴더 선택 (.dme)…|Выбрать папку проекта (.dme)…|Elegir carpeta del proyecto (.dme)…
workspaceSwitched|已切换工作区：{path}|Workspace switched: {path}|已切換工作區：{path}|ワークスペース切替：{path}|작업 공간 전환됨: {path}|Рабочая папка изменена: {path}|Espacio cambiado: {path}
pickerUnavailable|当前环境不可用系统文件选择器（远程服务或无桌面环境）|Native file picker is unavailable here (remote server or headless)|目前環境無法使用系統檔案選取器（遠端服務或無桌面環境）|ネイティブファイル選択は利用できません（リモートまたはヘッドレス）|기본 파일 선택기를 사용할 수 없습니다(원격 서버 또는 헤드리스)|Системный выбор файлов недоступен (удалённый сервер или без GUI)|Selector de archivos nativo no disponible (servidor remoto o sin GUI)
switchWorkspaceForSave|所选路径在当前工作区之外（{path}）。是否切换工作区到该目录？|Selected path is outside the current workspace ({path}). Switch workspace to that folder?|所選路徑位於目前工作區之外（{path}）。是否切換工作區至該目錄？|選択したパスは現在のワークスペース外です（{path}）。そのフォルダへ切り替えますか？|선택한 경로가 현재 작업 공간 밖에 있습니다({path}). 해당 폴더로 전환할까요?|Выбранный путь вне рабочей папки ({path}). Переключить рабочую папку?|La ruta elegida está fuera del espacio actual ({path}). ¿Cambiar a esa carpeta?
multiZPreview|多 Z 透视|Multi-Z Preview|多 Z 透視|マルチZ透過|다중 Z 투시|Обзор Z-слоёв|Vista multi-Z
multiZPreviewTip|透过 /turf/open/openspace 预览下层 Z 地图（Z-1 / Z-2 深度叠层）|Preview lower Z-levels through /turf/open/openspace tiles (Z-1 / Z-2 depth composite)|透過 /turf/open/openspace 預覽下層 Z 地圖（Z-1 / Z-2 深度疊層）|/turf/open/openspace を通して下層 Z（Z-1・Z-2）を透過プレビュー|/turf/open/openspace 아래의 하위 Z 층(Z-1 / Z-2)을 미리 봅니다|Просмотр нижних Z-уровней сквозь /turf/open/openspace (Z-1 / Z-2)|Previsualiza niveles Z inferiores a través de /turf/open/openspace (Z-1 / Z-2)
stationPresetsTitle|站点预设 (_maps/*.json)|Station Presets (_maps/*.json)|站點預設 (_maps/*.json)|ステーションプリセット (_maps/*.json)|정거장 프리셋 (_maps/*.json)|Пресеты станций (_maps/*.json)|Preajustes de estación (_maps/*.json)
mergeQueueTitle|多 Z 合并顺序 (Z1 → ZN)|Multi-Z Merge Order (Z1 → ZN)|多 Z 合併順序 (Z1 → ZN)|マルチZ統合順 (Z1 → ZN)|다중 Z 병합 순서 (Z1 → ZN)|Порядок объединения Z (Z1 → ZN)|Orden de fusión multi-Z (Z1 → ZN)
mergeAddZ|+ Z|+ Z|+ Z|+ Z|+ Z|+ Z|+ Z
mergeAddZTip|加入或移出多 Z 合并队列|Add or remove this file from the multi-Z merge queue|加入或移出多 Z 合併佇列|マルチZ統合キューに追加・解除|다중 Z 병합 대기열에 추가/제거|Добавить или убрать файл из очереди объединения Z|Añadir o quitar de la cola de fusión multi-Z
mergeClear|清空队列|Clear queue|清空佇列|キューを空に|대기열 비우기|Очистить очередь|Vaciar cola
mergeOpenBtn|合并打开 ({n} 张图)|Merge & Open ({n} maps)|合併開啟 ({n} 張圖)|統合して開く ({n} 枚)|병합하여 열기 ({n}개)|Объединить и открыть ({n})|Fusionar y abrir ({n} mapas)
mergeLocalFiles|合并本地多张 .dmm…|Merge local .dmm files…|合併本機多張 .dmm…|ローカル複数 .dmm を統合…|로컬 여러 .dmm 병합…|Объединить локальные .dmm…|Fusionar .dmm locales…
mergeOpenedToast|已合并打开 {n} 张地图（{w}×{h} · {z} Z 层）|Merged {n} maps ({w}×{h} · {z} Z-levels)|已合併開啟 {n} 張地圖（{w}×{h} · {z} Z 層）|{n} 枚のマップを統合しました（{w}×{h} · {z} Z階層）|{n}개 지도를 병합했습니다({w}×{h} · {z} Z층)|Объединено карт: {n} ({w}×{h} · уровней Z: {z})|Fusionados {n} mapas ({w}×{h} · {z} niveles Z)
saveMergedWorkspace|保存到工作区 (.dmm)|Save to Workspace (.dmm)|儲存至工作區 (.dmm)|ワークスペースに .dmm 保存|작업 공간에 .dmm 저장|Сохранить .dmm в проект|Guardar .dmm en el proyecto
saveMergedBtn|写入工作区|Save to Workspace|寫入工作區|ワークスペースへ保存|작업 공간에 저장|Сохранить в проект|Guardar en proyecto
saveMergedOverwrite|若目标文件已存在则覆盖（自动备份原文件）|Overwrite if target file already exists (auto-backup)|若目標檔案已存在則覆蓋（自動備份原檔）|既存ファイルがあれば上書き（自動バックアップ）|대상 파일이 이미 있으면 덮어쓰기(자동 백업)|Перезаписать, если файл существует (с резервной копией)|Sobrescribir si ya existe (copia de seguridad automática)
saveMergedPathHint|请输入工作区内的相对 .dmm 路径|Enter a relative .dmm path inside the workspace|請輸入工作區內的相對 .dmm 路徑|ワークスペース内の相対 .dmm パスを入力してください|작업 공간 내 상대 .dmm 경로를 입력하세요|Укажите относительный путь .dmm внутри проекта|Introduce una ruta .dmm relativa dentro del proyecto
saveMergedSuccess|已保存多 Z 地图到 {path}（{z} Z 层）|Saved multi-Z map to {path} ({z} Z-levels)|已儲存多 Z 地圖至 {path}（{z} Z 層）|マルチZマップを {path} に保存しました（{z} Z階層）|다중 Z 지도를 {path}에 저장했습니다({z} Z층)|Карта сохранена в {path} (уровней Z: {z})|Mapa multi-Z guardado en {path} ({z} niveles Z)
backendWebgl2Tip|当前渲染后端：WebGL2 GPU 硬件加速实例化图集渲染|Active renderer: WebGL2 GPU-accelerated instanced sprite batching|目前渲染後端：WebGL2 GPU 硬體加速實例化圖集渲染|現在の描画エンジン：WebGL2 GPU ハードウェア加速インスタンス描画|현재 렌더러: WebGL2 GPU 하드웨어 가속 인스턴스 스프라이트 렌더링|Активный рендерер: WebGL2 с аппаратным ускорением GPU|Renderizador activo: WebGL2 con aceleración por GPU
backendCanvas2dTip|当前渲染后端：Canvas2D 软件兼容回退模式（当前环境未启用 WebGL2）|Active renderer: Canvas2D software fallback (WebGL2 unavailable in this context)|目前渲染後端：Canvas2D 軟體相容回退模式（目前環境未啟用 WebGL2）|現在の描画エンジン：Canvas2D ソフトウェアフォールバック（WebGL2 非対応環境）|현재 렌더러: Canvas2D 소프트웨어 폴백 모드(WebGL2 미지원 환경)|Активный рендерер: Canvas2D (программный режим, WebGL2 недоступен)|Renderizador activo: Canvas2D por software (WebGL2 no disponible)
moveUpShort|上移|Move up|上移|上へ|위로|Вверх|Subir
moveDownShort|下移|Move down|下移|下へ|아래로|Вниз|Bajar
dragPanelTip|拖动移动位置，双击复位|Drag to move, double-click to reset|拖曳移動位置，雙擊復位|ドラッグで移動、ダブルクリックで位置をリセット|드래그하여 이동, 더블클릭으로 위치 초기화|Перетащите для перемещения, двойной щелчок — сброс|Arrastra para mover, doble clic para restablecer`,Qu=new Map(Ju.split(`
`).map(r=>{let[e,...t]=r.split("|");return[e,t]}));function g(r){let e=["zh-Hans","en","zh-Hant","ja","ko","ru","es"].indexOf(document.documentElement.lang),t=Qu.get(r);return t?.[e]||t?.[e===2?0:1]||t?.[0]||D(r)}var ep=30,ml=8,bl="dmrun.world2.favorites",gl="dmrun.world2.recent",vl=60,Fr=["/turf","/obj","/mob","/area"];function li(r,e,t,n){let i=r.width||24,a=r.getContext("2d");if(!a)return;if(a.clearRect(0,0,i,i),a.imageSmoothingEnabled=!1,e&&e.sw>0&&e.sh>0){let l=Math.min(i/e.sw,i/e.sh),d=Math.max(1,Math.round(e.sw*l)),h=Math.max(1,Math.round(e.sh*l)),f=Math.floor((i-d)/2),b=Math.floor((i-h)/2);try{a.drawImage(e.source,e.sx,e.sy,e.sw,e.sh,f,b,d,h);return}catch{}}let o=n?.kind??ot(t),s=o==="area"?Vi(t,.55):o==="turf"?t.includes("wall")||t.includes("closed")?"#4a5c72":t.includes("space")?"#0b1424":"#2f4a5c":o==="mob"?"#7b4e8d":t.includes("cable")?"#d9822b":t.includes("pipe")||t.includes("atmospherics")?"#3694c9":t.includes("door")||t.includes("airlock")?"#4ca89b":"#3d5e7a";a.fillStyle=s,a.fillRect(2,2,i-4,i-4),a.strokeStyle="rgba(255,255,255,0.22)",a.lineWidth=1,a.strokeRect(2.5,2.5,i-5,i-5);let c=o==="turf"?"T":o==="obj"?"O":o==="mob"?"M":o==="area"?"A":"?";a.fillStyle="rgba(255,255,255,0.85)",a.font=`600 ${Math.max(9,Math.round(i*.45))}px ui-monospace, monospace`,a.textAlign="center",a.textBaseline="middle",a.fillText(c,i/2,i/2+.5)}function yl(r){try{let e=localStorage.getItem(r);if(!e)return[];let t=JSON.parse(e);return Array.isArray(t)?t.filter(n=>typeof n=="string"):[]}catch{return[]}}function wl(r,e){try{localStorage.setItem(r,JSON.stringify(Array.from(e)))}catch{}}var Zr=class{constructor(e,t,n,i){this.atlas=e;this.callbacks=t;this.look=i;this.rowHeight=i?.rowHeight??ep,this.searchInput=ne("","search"),this.searchInput.className="wb-tree-search",this.searchInput.placeholder=g("treeSearchPlaceholder"),this.searchInput.setAttribute("aria-label",g("treeSearchPlaceholder")),this.searchInput.spellcheck=!1,this.countLabel=p("span","wb-tree-count mono","0"),this.pillsRow=p("div","wb-tree-pills"),this.buildPills(),this.spacer=p("div","wb-tree-spacer"),this.content=p("div","wb-tree-items"),this.spacer.append(this.content),this.viewport=p("div","wb-tree-viewport",this.spacer),this.viewport.setAttribute("role","tree");let a=p("div","wb-tree-search-wrap",this.searchInput,this.countLabel);this.root=p("div","wb-tree-panel",a,this.pillsRow,this.viewport),this.searchInput.addEventListener("input",()=>{clearTimeout(this.searchTimer),this.searchTimer=window.setTimeout(()=>{this.query=this.searchInput.value.trim().toLowerCase(),this.recomputeVisible(),this.viewport.scrollTop=0,this.renderVisible()},90)},{signal:n}),this.viewport.addEventListener("scroll",()=>{this.scrollRaf||(this.scrollRaf=requestAnimationFrame(()=>{this.scrollRaf=0,this.renderVisible()}))},{passive:!0,signal:n});let o=new ResizeObserver(()=>this.renderVisible());o.observe(this.viewport),this.unwatchAtlas=this.atlas.watch(()=>{this.thumbRaf||(this.thumbRaf=requestAnimationFrame(()=>{this.thumbRaf=0,this.refreshVisibleThumbs()}))}),n.addEventListener("abort",()=>{clearTimeout(this.searchTimer),cancelAnimationFrame(this.scrollRaf),cancelAnimationFrame(this.thumbRaf),o.disconnect(),this.unwatchAtlas()},{once:!0})}atlas;callbacks;look;root;searchInput;countLabel;pillsRow;viewport;spacer;content;index;fallbackPaths=new Set;nodeMap=new Map;rootNodes=[];expanded=new Set(Fr);favorites=new Set(yl(bl));recent=yl(gl);category="all";query="";activePath="";rows=[];rowHeight;below=new WeakMap;scrollRaf=0;thumbRaf=0;searchTimer=0;unwatchAtlas;buildPills(){let e=[["all",g("catAll")],["turf","Turf"],["obj","Obj"],["mob","Mob"],["area","Area"],["favorites",g("catFavorites")],["recent",g("catRecent")]];this.pillsRow.replaceChildren(...e.map(([t,n])=>{let i=this.look&&(t==="favorites"||t==="recent")?this.look.mark(t):n,a=p("button","wb-pill",i);return i!==n&&(a.title=n),a.type="button",a.dataset.cat=t,a.setAttribute("aria-pressed",String(this.category===t)),a.onclick=()=>{this.category=t;for(let o of this.pillsRow.querySelectorAll("button"))o.setAttribute("aria-pressed",String(o.dataset.cat===t));this.recomputeVisible(),this.viewport.scrollTop=0,this.renderVisible()},a}))}setData(e,t){this.index=e,this.fallbackPaths=new Set(t),this.rebuildTree(),this.refreshLocale(),this.recomputeVisible(),this.renderVisible()}refreshLocale(){this.look&&(this.buildPills(),this.searchInput.placeholder=this.look.placeholder(this.index?.type_count??this.nodeMap.size),this.searchInput.setAttribute("aria-label",this.searchInput.placeholder))}find(e,t){let n=e.toLowerCase().split(/\s+/).filter(Boolean),i=n.at(-1)??"";return[...this.nodeMap.values()].filter(a=>n.every(o=>a.searchHaystack.includes(o))).map(a=>({node:a,rank:a.segment===i?0:a.segment.startsWith(i)?1:2})).sort((a,o)=>a.rank-o.rank||a.node.path.length-o.node.path.length).slice(0,t).map(({node:a})=>({path:a.path,name:a.meta?.name}))}recentPaths(){return this.recent.filter(e=>this.nodeMap.has(e))}isFavorite(e){return this.favorites.has(e)}toggleFavorite(e){this.favorites.has(e)?this.favorites.delete(e):this.favorites.add(e),wl(bl,this.favorites),this.category==="favorites"&&this.recomputeVisible(),this.renderVisible()}setActivePath(e,t=!1){if(this.activePath=e,t&&e){let n=this.recent.indexOf(e);n>=0&&this.recent.splice(n,1),this.recent.unshift(e),this.recent.length>vl&&(this.recent.length=vl),wl(gl,this.recent),this.category==="recent"&&this.recomputeVisible()}this.renderVisible()}revealPath(e){this.activePath=e;let t=this.nodeMap.get(e);if(!t)return;let n=t.parentPath;for(;n;)this.expanded.add(n),n=this.nodeMap.get(n)?.parentPath??null;let i=()=>this.rows.findIndex(o=>o.node.path===e),a=i();if(a<0){this.query="",this.searchInput.value="",this.category="all";for(let o of this.pillsRow.querySelectorAll("button"))o.setAttribute("aria-pressed",String(o.dataset.cat==="all"));this.recomputeVisible(),a=i()}else this.recomputeVisible(),a=i();if(a>=0){let o=Math.max(0,a*this.rowHeight-this.viewport.clientHeight/2+this.rowHeight/2);this.viewport.scrollTop=o}this.renderVisible()}rebuildTree(){this.nodeMap.clear();let e=new Set(Fr);if(this.index?.types)for(let n of Object.keys(this.index.types))n.startsWith("/")&&e.add(n);for(let n of this.fallbackPaths)n.startsWith("/")&&e.add(n);let t=n=>{let i=this.nodeMap.get(n);if(i)return i;let a=this.index?.types[n],o=a?.kind??ot(n),s=n.lastIndexOf("/"),c=s>=0?n.slice(s+1):n,l=null;Fr.includes(n)||(a?.parent&&a.parent.startsWith("/")&&a.parent!==n?l=a.parent:s>0&&(l=n.slice(0,s)));let d=(n+(a?.name?" "+a.name:"")+(a?.desc?" "+a.desc:"")).toLowerCase(),h={path:n,segment:c||n,kind:o,parentPath:l,meta:a,children:[],searchHaystack:d};return this.nodeMap.set(n,h),l&&t(l).children.push(h),h};for(let n of e)(n==="/turf"||n.startsWith("/turf/")||n==="/obj"||n.startsWith("/obj/")||n==="/mob"||n.startsWith("/mob/")||n==="/area"||n.startsWith("/area/"))&&t(n);for(let n of this.nodeMap.values())n.children.length>1&&n.children.sort((i,a)=>i.segment.localeCompare(a.segment));if(this.rootNodes=Fr.map(n=>this.nodeMap.get(n)).filter(n=>!!n),this.nodeMap.size<120)for(let n of this.rootNodes){this.expanded.add(n.path);for(let i of n.children)this.expanded.add(i.path)}}recomputeVisible(){let e=[],t=this.query;if(this.category==="favorites"){let n=Array.from(this.favorites).map(i=>this.nodeMap.get(i)).filter(i=>!!i&&(!t||i.searchHaystack.includes(t))).sort((i,a)=>i.path.localeCompare(a.path));for(let i of n)e.push({node:i,depth:0,hasChildren:!1,expanded:!1,flatMode:!0})}else if(this.category==="recent")for(let n of this.recent){let i=this.nodeMap.get(n);i&&(t&&!i.searchHaystack.includes(t)||e.push({node:i,depth:0,hasChildren:!1,expanded:!1,flatMode:!0}))}else if(t){let n=t.split(/\s+/).filter(Boolean),i=[];for(let a of this.nodeMap.values()){if(this.category!=="all"&&a.kind!==this.category)continue;let o=!0;for(let l=0;l<n.length;l++)if(!a.searchHaystack.includes(n[l])){o=!1;break}if(!o)continue;let s=0,c=a.segment.toLowerCase();c===t?s+=100:c.startsWith(t)?s+=60:c.includes(t)&&(s+=30),a.meta?.name?.toLowerCase().includes(t)&&(s+=20),this.favorites.has(a.path)&&(s+=15),i.push({node:a,score:s})}i.sort((a,o)=>o.score-a.score||a.node.path.length-o.node.path.length||a.node.path.localeCompare(o.node.path));for(let a=0;a<i.length;a++)e.push({node:i[a].node,depth:0,hasChildren:!1,expanded:!1,flatMode:!0})}else{let n=this.category==="all"?this.rootNodes:this.rootNodes.filter(a=>a.kind===this.category),i=(a,o)=>{let s=a.children.length>0,c=this.expanded.has(a.path);if(e.push({node:a,depth:o,hasChildren:s,expanded:c,flatMode:!1}),s&&c)for(let l=0;l<a.children.length;l++)i(a.children[l],o+1)};for(let a of n)i(a,0)}this.rows=e,this.countLabel.textContent=String(e.length),this.spacer.style.height=`${e.length*this.rowHeight}px`}renderVisible(){let e=this.rows.length;if(e===0){this.content.style.transform="translateY(0px)",this.content.replaceChildren(p("div","wb-tree-empty muted",g("noMatchingTypes")));return}let t=this.viewport.clientHeight||420,n=this.viewport.scrollTop,i=Math.max(0,Math.floor(n/this.rowHeight)-ml),a=Math.min(e,Math.ceil((n+t)/this.rowHeight)+ml);this.content.style.transform=`translateY(${i*this.rowHeight}px)`;let o=document.createDocumentFragment();for(let s=i;s<a;s++){let c=this.rows[s],{node:l}=c,d=p("div","wb-tree-row");if(d.setAttribute("role","treeitem"),d.dataset.path=l.path,d.dataset.kind=l.kind,l.path===this.activePath&&d.classList.add("is-selected"),d.style.height=`${this.rowHeight}px`,d.style.paddingInlineStart=`${c.flatMode?6:c.depth*13+4}px`,d.title=l.meta?.name?`${l.meta.name}
${l.path}${l.meta.desc?`
`+l.meta.desc:""}`:l.path,d.draggable=!0,d.addEventListener("dragstart",v=>{v.dataTransfer?.setData("application/x-dmrun-prefab",JSON.stringify({path:l.path})),v.dataTransfer?.setData("text/plain",l.path)}),!c.flatMode){let v=p("button","wb-tree-twisty",c.hasChildren?this.look?this.look.mark(c.expanded?"open":"closed"):c.expanded?"▾":"▸":"");v.type="button",v.tabIndex=-1,c.hasChildren||(v.style.visibility="hidden"),v.onclick=T=>{T.stopPropagation(),this.expanded.has(l.path)?this.expanded.delete(l.path):this.expanded.add(l.path),this.recomputeVisible(),this.renderVisible()},d.append(v)}let h=p("canvas","wb-tree-thumb");h.width=24,h.height=24,h.dataset.thumbPath=l.path,this.drawThumb(h,l.path,l.meta);let f=p("div","wb-tree-label"),b=p("span","wb-tree-name",(c.flatMode,l.segment));if(f.append(b),c.flatMode){let v=p("span","wb-tree-sub mono",l.path);f.append(v)}else if(l.meta?.name&&l.meta.name.toLowerCase()!==l.segment.toLowerCase()){let v=p("span","wb-tree-sub",l.meta.name);f.append(v)}let x=this.favorites.has(l.path),k=p("button","wb-tree-act"+(x?" is-fav":""),this.look?.mark("star")??(x?"★":"☆"));k.type="button",k.tabIndex=-1,k.title=g("toggleFavorite"),k.onclick=v=>{v.stopPropagation(),this.toggleFavorite(l.path)};let P=p("button","wb-tree-act",this.look?.mark("pin")??"+");P.type="button",P.tabIndex=-1,P.title=g("pinHotbar"),P.onclick=v=>{v.stopPropagation(),this.callbacks.onPinToHotbar(l.path)},d.onclick=()=>{this.setActivePath(l.path,!0),this.callbacks.onSelect(l.path)},d.ondblclick=()=>{!c.flatMode&&c.hasChildren&&(this.expanded.has(l.path)?this.expanded.delete(l.path):this.expanded.add(l.path),this.recomputeVisible(),this.renderVisible())},d.append(h,f),this.look&&!c.flatMode&&c.hasChildren&&!c.expanded&&d.append(p("span","dk-count",this.countBelow(l))),d.append(k,P),o.append(d)}this.content.replaceChildren(o)}refreshVisibleThumbs(){let e=this.content.querySelectorAll("canvas[data-thumb-path]");for(let t of e){let n=t.dataset.thumbPath;n&&this.drawThumb(t,n,this.index?.types[n])}}drawThumb(e,t,n){let i=this.atlas.getTypeThumbnail(t);this.look?this.look.thumb(e,i):li(e,i,t,n)}countBelow(e){let t=this.below.get(e);return t===void 0&&(t=e.children.reduce((n,i)=>n+1+this.countBelow(i),0),this.below.set(e,t)),t}};var tp=[[9,"↖","NW (9)"],[1,"↑","N (1)"],[5,"↗","NE (5)"],[8,"←","W (8)"],null,[4,"→","E (4)"],[10,"↙","SW (10)"],[2,"↓","S (2)"],[6,"↘","SE (6)"]];function xl(r){let e=r.trim();return e.length>=2&&e.startsWith('"')&&e.endsWith('"')?e.slice(1,-1):e}function Xi(r){let e=r.trim();return e==="null"?"null":e.startsWith('"')&&e.endsWith('"')?e:`"${e.replace(/\\/g,"\\\\").replace(/"/g,'\\"')}"`}function es(r){if(!r)return"#ffffff";let e=xl(r).trim();return/^#[0-9a-fA-F]{6}$/.test(e)?e.toLowerCase():/^#[0-9a-fA-F]{3}$/.test(e)?("#"+e[1]+e[1]+e[2]+e[2]+e[3]+e[3]).toLowerCase():/^#[0-9a-fA-F]{8}$/.test(e)?e.slice(0,7).toLowerCase():"#ffffff"}function Wr(r,e){let t=[{name:"name",default:e?.name?Xi(e.name):'""',declared_on:"/atom",val_type:"text"},{name:"desc",default:e?.desc?Xi(e.desc):"null",declared_on:"/atom",val_type:"text"},{name:"icon",default:e?.icon?`'${e.icon}'`:"null",declared_on:"/atom",val_type:"resource"},{name:"icon_state",default:e?.icon_state?Xi(e.icon_state):'""',declared_on:"/atom",val_type:"text"},{name:"dir",default:String(e?.dir??2),declared_on:"/atom",val_type:"dir"},{name:"color",default:e?.color?Xi(e.color):"null",declared_on:"/atom",val_type:"color"},{name:"alpha",default:String(e?.alpha??255),declared_on:"/atom",val_type:"number"},{name:"layer",default:String(e?.layer??2),declared_on:"/atom",val_type:"number"},{name:"plane",default:String(e?.plane??0),declared_on:"/atom",val_type:"number"},{name:"pixel_x",default:String(e?.pixel_x??0),declared_on:"/atom",val_type:"number"},{name:"pixel_y",default:String(e?.pixel_y??0),declared_on:"/atom",val_type:"number"},{name:"density",default:e?.density?"1":"0",declared_on:"/atom",val_type:"bool"},{name:"opacity",default:e?.opacity?"1":"0",declared_on:"/atom",val_type:"bool"},{name:"invisibility",default:String(e?.invisibility??0),declared_on:"/atom",val_type:"number"}];return(r.includes("atmospherics")||e?.piping_layer!=null)&&t.push({name:"piping_layer",default:String(e?.piping_layer??2),declared_on:"/obj/machinery/atmospherics",val_type:"number"}),t}var ci=class{constructor(e,t,n){this.atlas=e;this.cb=t;this.signal=n;this.headerEl=p("div","wb-insp-head"),this.stackSection=p("div","wb-insp-stack"),this.varSection=p("div","wb-insp-vars"),this.root=p("div","wb-insp-panel",this.headerEl,this.stackSection,this.varSection),this.unwatchAtlas=this.atlas.watch(()=>{this.thumbRaf||(this.thumbRaf=requestAnimationFrame(()=>{this.thumbRaf=0,this.refreshThumbs()}))}),n.addEventListener("abort",()=>{cancelAnimationFrame(this.thumbRaf),this.unwatchAtlas()},{once:!0})}atlas;cb;signal;root;headerEl;stackSection;varSection;tile=null;selectedStackIdx=0;varFilter="";typeVarsCache=new Map;inflightVars=new Map;unwatchAtlas;thumbRaf=0;datalistSeq=0;clearTypeVarsCache(){this.typeVarsCache.clear(),this.inflightVars.clear()}setTile(e){let t=!this.tile||!e||this.tile.x!==e.x||this.tile.y!==e.y;this.tile=e?{x:e.x,y:e.y}:null,t&&(this.selectedStackIdx=0),this.render()}refresh(){this.render()}async ensureTypeVars(e){let t=this.typeVarsCache.get(e);if(t)return t;let n=this.inflightVars.get(e);if(n)return n;let i=this.cb.getIndex(),a=i?.types[e],o=(async()=>{if(!X.demo)try{let c=await X.request("atelier/project/types-vars",{method:"POST",body:{paths:[e],...i?.dme?{dme:i.dme}:{}},signal:this.signal}),l;if(c&&"vars"in c&&Array.isArray(c.vars)?l=c.vars:c&&"types"in c&&c.types&&c.types[e]?.vars&&(l=c.types[e].vars),l&&l.length>0)return this.typeVarsCache.set(e,l),l}catch{}let s=Wr(e,a);return this.typeVarsCache.set(e,s),s})();this.inflightVars.set(e,o);try{return await o}finally{this.inflightVars.delete(e)}}getDefaultsMap(e){let t=this.typeVarsCache.get(e);if(!t)return;let n={};for(let i of t)n[i.name]=i.default;return n}render(){let e=this.cb.getDoc();if(!this.tile||!e.contains(this.tile.x,this.tile.y)){this.headerEl.replaceChildren(p("div","wb-insp-title",p("strong","",g("tileInspector"))),Ve(g("selectTileHint"))),this.stackSection.replaceChildren(),this.varSection.replaceChildren();return}let{x:t,y:n}=this.tile,i=e.getStack(t,n),a=i?.find(d=>d.kind==="area"),o=e.diffTiles.has(e.tileIndex(t,n)),s=a?p("span","wb-area-badge mono",a.path.split("/").slice(-2).join("/")):null;s&&a&&(s.title=a.path,s.style.borderColor=Vi(a.path,.8),s.style.background=Vi(a.path,.2));let c=p("button","wb-mini-btn",g("stamp"));c.type="button",c.title=g("stamp")+" (Shift+Alt+Click)",c.onclick=()=>this.cb.onCopyTileStamp(t,n);let l=p("button","wb-mini-btn",g("sanitizeTile"));if(l.type="button",l.title=g("sanitizeTileTip"),l.onclick=async()=>{if(!i)return;await Promise.all(i.map(h=>this.ensureTypeVars(h.path)));let d=e.sanitizeTile(t,n,h=>this.getDefaultsMap(h));d>0?(this.cb.onMutated(),Z(g("sanitizedCount").replace("{n}",String(d)))):Z(g("sanitizeNone"))},this.headerEl.replaceChildren(p("div","wb-insp-head-top",p("strong","",g("tileInspector")),Ut(`(${t}, ${n}, Z${e.z})`),o?p("span","wb-dirty-pill",g("editedBadge")):null),p("div","wb-insp-head-meta",s,c,l)),!i||i.length===0){this.stackSection.replaceChildren(Ve(g("hole"))),this.varSection.replaceChildren();return}this.selectedStackIdx>=i.length&&(this.selectedStackIdx=Math.max(0,i.length-1)),this.renderStackList(t,n,i),this.renderVarEditor(t,n,i,this.selectedStackIdx)}renderStackList(e,t,n){let i=this.cb.getDoc(),a=this.cb.getFilter(),o=this.cb.getIndex(),s=p("button","wb-mini-btn primary-ghost","+ "+g("addAtom"));s.type="button",s.title=g("addAtomTip"),s.onclick=()=>{let h=this.cb.getActiveBrush();if(i.addStackItem(e,t,h)){let f=i.getStack(e,t);if(f){let b=f.findIndex(x=>x.path===h.path);b>=0&&(this.selectedStackIdx=b)}this.cb.onMutated()}};let c=ne("","text");c.className="wb-insp-add-input mono",c.placeholder="/obj/...",c.spellcheck=!1,c.onkeydown=h=>{if(h.key==="Enter"){let f=c.value.trim();f.startsWith("/")&&i.addStackItem(e,t,B(f))&&(c.value="",this.cb.onMutated())}};let l=p("div","wb-stack-list"),d=[];for(let h=n.length-1;h>=0;h--)n[h].kind!=="turf"&&n[h].kind!=="area"&&d.push(h);for(let h=0;h<n.length;h++)n[h].kind==="turf"&&d.push(h);for(let h=0;h<n.length;h++)n[h].kind==="area"&&d.push(h);for(let h of d){let f=n[h],b=o?.types[f.path],x=pt(f,a,b),k=We(f,a,b),P=h===this.selectedStackIdx,v=p("div","wb-stack-item"+(P?" is-selected":"")+(x?"":" is-hidden"));v.dataset.kind=f.kind;let T=p("canvas","wb-stack-thumb");T.width=24,T.height=24,T.dataset.stackIdx=String(h);let L=this.atlas.resolveVisual(f),y=L?this.atlas.getSprite(L):this.atlas.getTypeThumbnail(f.path);li(T,y,f.path,b);let w=f.path.slice(f.path.lastIndexOf("/")+1)||f.path,C=f.vars.length,M=p("div","wb-stack-info",p("div","wb-stack-name",p("span","wb-kind-tag",f.kind.slice(0,1).toUpperCase()),p("span","",b?.name||w),C>0?p("span","wb-var-count mono",`${C}v`):null,x?null:p("span","wb-vis-tag",g("hiddenTag")),k?p("span","wb-vis-tag","🔒"):null),p("div","wb-stack-path mono",f.path));M.title=f.path;let _=p("div","wb-stack-acts"),E=p("button","wb-icon-mini","◎");E.type="button",E.title=g("pickAsBrush"),E.onclick=oe=>{oe.stopPropagation(),this.cb.onPickPrefab(f)};let H=p("button","wb-icon-mini","↑");H.type="button",H.title=g("moveUp"),H.disabled=h>=n.length-1||f.kind==="turf"||f.kind==="area",H.onclick=oe=>{oe.stopPropagation(),i.reorderStack(e,t,h,h+1)&&(this.selectedStackIdx=h+1,this.cb.onMutated())};let z=p("button","wb-icon-mini","↓");z.type="button",z.title=g("moveDown"),z.disabled=h<=0||f.kind==="turf"||f.kind==="area",z.onclick=oe=>{oe.stopPropagation(),i.reorderStack(e,t,h,h-1)&&(this.selectedStackIdx=h-1,this.cb.onMutated())};let V=p("button","wb-icon-mini","⧉");V.type="button",V.title=g("duplicateAtom"),V.disabled=f.kind==="turf"||f.kind==="area",V.onclick=oe=>{oe.stopPropagation(),i.duplicateStackItem(e,t,h)&&(this.selectedStackIdx=h+1,this.cb.onMutated())};let $=p("button","wb-icon-mini danger","×");$.type="button",$.title=g("remove"),$.disabled=f.kind==="turf"&&n.filter(oe=>oe.kind==="turf").length<=1||f.kind==="area"&&n.filter(oe=>oe.kind==="area").length<=1,$.onclick=oe=>{oe.stopPropagation(),i.deleteStackItem(e,t,h)&&(this.selectedStackIdx=Math.max(0,Math.min(this.selectedStackIdx,n.length-2)),this.cb.onMutated())},_.append(E,H,z,V,$),v.append(T,M,_),v.onclick=()=>{this.selectedStackIdx=h,this.render()},l.append(v)}this.stackSection.replaceChildren(p("div","wb-section-bar",p("h3","",`${g("tileStack")} (${n.length})`),s),l,p("div","wb-insp-quick-add",c))}renderVarEditor(e,t,n,i){let a=this.cb.getDoc(),o=n[i];if(!o){this.varSection.replaceChildren();return}let c=this.cb.getIndex()?.types[o.path],l=this.typeVarsCache.get(o.path);if(!l){let z=o.path;this.ensureTypeVars(z).then(()=>{if(this.signal.aborted)return;let V=this.tile?a.getStack(this.tile.x,this.tile.y):null;V?.[this.selectedStackIdx]?.path===z&&this.renderVarEditor(this.tile.x,this.tile.y,V,this.selectedStackIdx)})}let d=l??Wr(o.path,c),h=new Map;for(let z of d)h.set(z.name,z);let f=new Map;for(let z of o.vars)f.set(z.key,z.value);let b=ne(this.varFilter,"search");b.className="wb-var-filter",b.placeholder=g("filterVars"),b.oninput=()=>{this.varFilter=b.value,w()};let x=p("button","wb-mini-btn",g("sanitizePrefab"));x.type="button",x.disabled=o.vars.length===0,x.onclick=()=>{let z={};for(let $ of d)z[$.name]=$.default;let V=a.sanitizePrefab(e,t,i,z);V>0?(this.cb.onMutated(),Z(g("sanitizedCount").replace("{n}",String(V)))):Z(g("sanitizeNone"))};let k=p("div","wb-var-rows"),P=(z,V)=>{a.mutateVar(e,t,i,z,V)&&this.cb.onMutated()},v=f.get("icon"),T=v?v.trim().replace(/^['"]|['"]$/g,""):c?.icon??void 0,L=T?this.atlas.getSheetStates(T):void 0,y=(z,V,$)=>{let oe=V!==void 0,ee=V??$?.default??"",J=p("div","wb-var-row"+(oe?" is-edited":"")),ue=p("button","wb-var-reset","↺");ue.type="button",ue.title=g("resetDefault"),ue.hidden=!oe,ue.onclick=()=>P(z,null);let Ee=p("div","wb-var-head",p("span","wb-var-name mono",z),$?p("span","wb-var-def mono",`= ${$.default}`):null,ue);$?.declared_on&&(Ee.title=`${z} (${$.val_type}) · ${$.declared_on}`);let le=p("div","wb-var-ctrl");if(z==="dir"||$?.val_type==="dir"){let te=Number(ee.trim()),Q=p("div","wb-compass");for(let de of tp){if(!de){Q.append(p("span","wb-compass-mid mono",Number.isFinite(te)?String(te):"·"));continue}let[N,re,pe]=de,Se=p("button","wb-compass-btn"+(te===N?" is-active":""),re);Se.type="button",Se.title=pe,Se.onclick=()=>P(z,String(N)),Q.append(Se)}le.append(Q)}else if(z==="color"||$?.val_type==="color"){let te=ne(es(ee),"color");te.className="wb-color-swatch";let Q=ne(ee,"text");Q.className="mono",te.oninput=()=>{Q.value=`"${te.value}"`},te.onchange=()=>P(z,`"${te.value}"`),Q.onchange=()=>{let de=Q.value.trim();P(z,de===""?null:de)},le.append(p("div","wb-color-row",te,Q))}else if(z==="piping_layer"){let te=Number(ee.trim()),Q=p("div","wb-pipe-pills");for(let de of[1,2,3,4,5]){let N=p("button","wb-pipe-pill"+(te===de?" is-active":""),`L${de}`);N.type="button",N.onclick=()=>P(z,String(de)),Q.append(N)}le.append(Q)}else if(z==="alpha"){let te=Math.max(0,Math.min(255,Number(ee.trim())||255)),Q=ne(String(te),"range");Q.min="0",Q.max="255";let de=ne(String(te),"number");de.min="0",de.max="255",de.className="mono wb-alpha-num",Q.oninput=()=>{de.value=Q.value},Q.onchange=()=>P(z,Q.value),de.onchange=()=>{let N=Math.max(0,Math.min(255,Math.round(Number(de.value)||0)));P(z,String(N))},le.append(p("div","wb-alpha-row",Q,de))}else if(z==="icon_state"){let te=`wb-icon-states-${++this.datalistSeq}`,Q=ne(xl(ee),"text");if(Q.className="mono",Q.spellcheck=!1,L&&L.length>0){let de=p("datalist");de.id=te;for(let N of L.slice(0,300))de.append(new Option(N,N));Q.setAttribute("list",te),le.append(de)}Q.onchange=()=>{let de=Q.value.trim();de?P(z,Xi(de)):P(z,'""')},le.append(Q)}else if($?.val_type==="bool"){let te=ee.trim()==="1"||ee.trim().toLowerCase()==="true",Q=p("button","wb-pipe-pill"+(te?"":" is-active"),"0 (FALSE)"),de=p("button","wb-pipe-pill"+(te?" is-active":""),"1 (TRUE)");Q.type=de.type="button",Q.onclick=()=>P(z,"0"),de.onclick=()=>P(z,"1"),le.append(p("div","wb-pipe-pills",Q,de))}else{let te=ne(ee,"text");te.className="mono",te.spellcheck=!1,te.onchange=()=>{let Q=te.value.trim();P(z,Q===""?null:Q)},le.append(te)}return J.append(Ee,le),J},w=()=>{let z=this.varFilter.trim().toLowerCase(),V=document.createDocumentFragment(),oe=Array.from(f.keys()).filter(J=>!z||J.toLowerCase().includes(z));if(oe.length>0){V.append(p("div","wb-var-group-title",`${g("editedVars")} (${oe.length})`));for(let J of oe)V.append(y(J,f.get(J),h.get(J)))}let ee=d.filter(J=>!f.has(J.name)&&(!z||J.name.toLowerCase().includes(z)||J.default.toLowerCase().includes(z)));if(ee.length>0){V.append(p("div","wb-var-group-title",`${g("inheritedVars")} (${ee.length})`));let J=ee.slice(0,120);for(let ue of J)V.append(y(ue.name,void 0,ue));ee.length>J.length&&V.append(Ve(g("moreVarsHint").replace("{n}",String(ee.length-J.length))))}!oe.length&&!ee.length&&V.append(Ve(g("noMatchingVars"))),k.replaceChildren(V)};w();let C=ne("","text");C.placeholder=g("varKey"),C.className="mono",C.spellcheck=!1;let M=ne("","text");M.placeholder=g("varValue"),M.className="mono",M.spellcheck=!1;let _=p("button","wb-mini-btn","+");_.type="button",_.title=g("addCustomVar");let E=()=>{let z=C.value.trim(),V=M.value.trim();if(!/^[A-Za-z_]\w*$/.test(z)){Z(g("invalidVarName"),!0);return}P(z,V||"null"),C.value="",M.value=""};_.onclick=E,M.onkeydown=z=>{z.key==="Enter"&&E()};let H=p("div","wb-var-target mono",o.path);H.title=o.path,this.varSection.replaceChildren(p("div","wb-section-bar",p("h3","",g("varEditor")),x),H,b,k,p("div","wb-var-add-row",C,M,_))}refreshThumbs(){if(!this.tile)return;let t=this.cb.getDoc().getStack(this.tile.x,this.tile.y);if(!t)return;let n=this.cb.getIndex(),i=this.stackSection.querySelectorAll("canvas[data-stack-idx]");for(let a of i){let o=Number(a.dataset.stackIdx),s=t[o];if(!s)continue;let c=this.atlas.resolveVisual(s),l=c?this.atlas.getSprite(c):this.atlas.getTypeThumbnail(s.path);li(a,l,s.path,n?.types[s.path])}}};var kl="button, input, select, textarea, a, [role='button'], [data-no-drag]",Ye=6;function np(r){try{let e=localStorage.getItem(r);if(!e)return null;let t=JSON.parse(e);return!t||typeof t!="object"?null:t}catch{return null}}function Xr(){let r=ni.services.svg,e=r("svg",{viewBox:"0 0 10 14",width:"10",height:"14",fill:"currentColor","aria-hidden":"true"},r("circle",{cx:"3",cy:"3",r:"1.15"}),r("circle",{cx:"7",cy:"3",r:"1.15"}),r("circle",{cx:"3",cy:"7",r:"1.15"}),r("circle",{cx:"7",cy:"7",r:"1.15"}),r("circle",{cx:"3",cy:"11",r:"1.15"}),r("circle",{cx:"7",cy:"11",r:"1.15"}));return p("span","wb-drag-grip",e)}function ts(r,e,t,n,i,a){e.classList.add("wb-drag-handle");let o=!1,s=0,c=0,l=np(n),d=!1,h=!1,f=-1,b=0,x=0,k=0,P=0,v=(E,H)=>{let z=t.clientWidth,V=t.clientHeight,$=r.offsetWidth,oe=r.offsetHeight;if(z<=0||V<=0||$<=0||oe<=0)return!1;let ee=Math.max(Ye,z-$-Ye),J=Math.max(Ye,V-oe-Ye);return s=Math.max(Ye,Math.min(ee,Math.round(E))),c=Math.max(Ye,Math.min(J,Math.round(H))),r.style.left=`${s}px`,r.style.top=`${c}px`,r.style.right="auto",r.style.bottom="auto",r.style.transform="none",r.classList.add("is-custom-pos"),o=!0,!0},T=()=>{let E=t.clientWidth,H=t.clientHeight,z=r.offsetWidth,V=r.offsetHeight,$=Math.max(Ye,E-z-Ye),oe=Math.max(Ye,H-V-Ye),ee=$>Ye?(s-Ye)/($-Ye):0,J=oe>Ye?(c-Ye)/(oe-Ye):0,ue={leftRatio:Number(Math.max(0,Math.min(1,ee)).toFixed(4)),topRatio:Number(Math.max(0,Math.min(1,J)).toFixed(4)),x:s,y:c};try{localStorage.setItem(n,JSON.stringify(ue))}catch{}},L=()=>{if(!l)return;let E=t.clientWidth,H=t.clientHeight,z=r.offsetWidth,V=r.offsetHeight;if(E<=0||H<=0||z<=0||V<=0)return;let $=Math.max(Ye,E-z-Ye),oe=Math.max(Ye,H-V-Ye),ee=null,J=null;if(typeof l.leftRatio=="number"&&Number.isFinite(l.leftRatio)){let ue=Math.max(0,Math.min(1,l.leftRatio));ee=Ye+ue*Math.max(0,$-Ye)}else typeof l.x=="number"&&Number.isFinite(l.x)&&(ee=l.x);if(typeof l.topRatio=="number"&&Number.isFinite(l.topRatio)){let ue=Math.max(0,Math.min(1,l.topRatio));J=Ye+ue*Math.max(0,oe-Ye)}else typeof l.y=="number"&&Number.isFinite(l.y)&&(J=l.y);if(ee===null||J===null){l=null;return}v(ee,J)&&(l=null)},y=()=>{if(l){L();return}o&&v(s,c)},w=()=>{o=!1,l=null,r.style.left="",r.style.top="",r.style.right="",r.style.bottom="",r.style.transform="",r.classList.remove("is-custom-pos","is-dragging"),e.classList.remove("is-dragging");try{localStorage.removeItem(n)}catch{}a?.()};e.addEventListener("pointerdown",E=>{if(E.button!==0||E.target?.closest(kl))return;let z=t.getBoundingClientRect(),V=r.getBoundingClientRect();if(!(z.width<=0||z.height<=0)){d=!0,h=!1,f=E.pointerId,b=E.clientX,x=E.clientY,k=V.left-z.left,P=V.top-z.top;try{e.setPointerCapture(E.pointerId)}catch{}e.classList.add("is-dragging"),r.classList.add("is-dragging"),E.preventDefault()}},{signal:i}),e.addEventListener("pointermove",E=>{if(!d||E.pointerId!==f)return;let H=E.clientX-b,z=E.clientY-x;!h&&Math.hypot(H,z)<2||(h=!0,l=null,v(k+H,P+z))},{signal:i});let C=E=>{if(!d||E.pointerId!==f)return;let H=h;if(d=!1,h=!1,f=-1,e.classList.remove("is-dragging"),r.classList.remove("is-dragging"),e.hasPointerCapture?.(E.pointerId))try{e.releasePointerCapture(E.pointerId)}catch{}H&&T()};e.addEventListener("pointerup",C,{signal:i}),e.addEventListener("pointercancel",C,{signal:i}),e.addEventListener("dblclick",E=>{E.target?.closest(kl)||(E.preventDefault(),w())},{signal:i});let M=new ResizeObserver(()=>y());M.observe(t),M.observe(r),window.addEventListener("resize",y,{signal:i});let _=requestAnimationFrame(()=>y());return i.addEventListener("abort",()=>{cancelAnimationFrame(_),M.disconnect()},{once:!0}),{reset:w,clamp:y}}var Sl="dmrun.world2.hotbar.v1",$n=9,Ml={1:"↑",2:"↓",4:"→",8:"←",5:"↗",6:"↘",9:"↖",10:"↙"},ip=[{id:"common",nameKey:"hbCommon",items:[{label:"Floor",candidates:["/turf/open/floor/iron","/turf/open/floor/plasteel","/turf/simulated/floor/plasteel"],fallbackPattern:/\/turf\/.*floor/},{label:"Plating",candidates:["/turf/open/floor/plating","/turf/simulated/floor/plating"],fallbackPattern:/\/turf\/.*plating/},{label:"Wall",candidates:["/turf/closed/wall","/turf/simulated/wall"],fallbackPattern:/\/turf\/.*wall$/},{label:"R-Wall",candidates:["/turf/closed/wall/r_wall","/turf/simulated/wall/r_wall"],fallbackPattern:/\/turf\/.*r_wall/},{label:"Space",candidates:["/turf/open/space","/turf/space"],fallbackPattern:/\/turf\/.*space/},{label:"Airlock",candidates:["/obj/machinery/door/airlock","/obj/machinery/door/airlock/public"],fallbackPattern:/\/obj\/machinery\/door\/airlock/},{label:"Light",candidates:["/obj/machinery/light","/obj/machinery/light/small"],fallbackPattern:/\/obj\/machinery\/light/},{label:"Table",candidates:["/obj/structure/table","/obj/structure/table/reinforced"],fallbackPattern:/\/obj\/structure\/table/},{label:"Chair",candidates:["/obj/structure/chair","/obj/structure/chair/office"],fallbackPattern:/\/obj\/structure\/chair/}]},{id:"structure",nameKey:"hbStructure",items:[{label:"Wall",candidates:["/turf/closed/wall","/turf/simulated/wall"],fallbackPattern:/\/turf\/.*wall$/},{label:"R-Wall",candidates:["/turf/closed/wall/r_wall","/turf/simulated/wall/r_wall"],fallbackPattern:/\/turf\/.*r_wall/},{label:"Window",candidates:["/obj/structure/window/reinforced/fulltile","/obj/structure/window/fulltile","/obj/structure/window"],fallbackPattern:/\/obj\/structure\/window/},{label:"Grille",candidates:["/obj/structure/grille"],fallbackPattern:/\/obj\/structure\/grille/},{label:"Airlock",candidates:["/obj/machinery/door/airlock"],fallbackPattern:/\/obj\/machinery\/door\/airlock$/},{label:"GlassDoor",candidates:["/obj/machinery/door/airlock/public/glass","/obj/machinery/door/airlock/glass"],fallbackPattern:/\/obj\/machinery\/door\/airlock.*glass/},{label:"Firelock",candidates:["/obj/machinery/door/firedoor"],fallbackPattern:/\/obj\/machinery\/door\/firedoor/},{label:"ExtLock",candidates:["/obj/machinery/door/airlock/external"],fallbackPattern:/\/obj\/machinery\/door\/airlock\/external/},{label:"Lattice",candidates:["/obj/structure/lattice","/obj/structure/lattice/catwalk"],fallbackPattern:/\/obj\/structure\/lattice/}]},{id:"atmos",nameKey:"hbAtmos",items:[{label:"Supply",candidates:["/obj/machinery/atmospherics/pipe/smart/manifold4w/supply/hidden/layer4","/obj/machinery/atmospherics/pipe/simple/supply/hidden"],fallbackPattern:/\/obj\/machinery\/atmospherics\/pipe.*supply/},{label:"Scrub",candidates:["/obj/machinery/atmospherics/pipe/smart/manifold4w/scrubbers/hidden/layer2","/obj/machinery/atmospherics/pipe/simple/scrubbers/hidden"],fallbackPattern:/\/obj\/machinery\/atmospherics\/pipe.*scrub/},{label:"Pipe",candidates:["/obj/machinery/atmospherics/pipe/smart/manifold4w/general/visible","/obj/machinery/atmospherics/pipe/simple/general/visible"],fallbackPattern:/\/obj\/machinery\/atmospherics\/pipe/},{label:"Vent",candidates:["/obj/machinery/atmospherics/components/unary/vent_pump/on/layer4","/obj/machinery/atmospherics/unary/vent_pump/on"],fallbackPattern:/vent_pump/},{label:"Scrubber",candidates:["/obj/machinery/atmospherics/components/unary/vent_scrubber/on/layer2","/obj/machinery/atmospherics/unary/vent_scrubber/on"],fallbackPattern:/vent_scrubber/},{label:"AirAlarm",candidates:["/obj/machinery/airalarm/directional/north","/obj/machinery/airalarm"],fallbackPattern:/airalarm/},{label:"Disposal",candidates:["/obj/structure/disposalpipe/segment"],fallbackPattern:/\/obj\/structure\/disposalpipe\/segment/},{label:"Trunk",candidates:["/obj/structure/disposalpipe/trunk"],fallbackPattern:/\/obj\/structure\/disposalpipe\/trunk/},{label:"Bin",candidates:["/obj/machinery/disposal/bin","/obj/machinery/disposal"],fallbackPattern:/\/obj\/machinery\/disposal/}]},{id:"power",nameKey:"hbPower",items:[{label:"Cable",candidates:["/obj/structure/cable","/obj/structure/cable/yellow"],fallbackPattern:/\/obj\/structure\/cable/},{label:"APC",candidates:["/obj/machinery/power/apc/auto_name/directional/north","/obj/machinery/power/apc"],fallbackPattern:/\/obj\/machinery\/power\/apc/},{label:"Terminal",candidates:["/obj/machinery/power/terminal"],fallbackPattern:/\/obj\/machinery\/power\/terminal/},{label:"SMES",candidates:["/obj/machinery/power/smes/engineering","/obj/machinery/power/smes"],fallbackPattern:/\/obj\/machinery\/power\/smes/},{label:"Light",candidates:["/obj/machinery/light"],fallbackPattern:/\/obj\/machinery\/light/},{label:"FireAlarm",candidates:["/obj/machinery/firealarm/directional/north","/obj/machinery/firealarm"],fallbackPattern:/firealarm/},{label:"Console",candidates:["/obj/machinery/computer/communications","/obj/machinery/computer"],fallbackPattern:/\/obj\/machinery\/computer/},{label:"Closet",candidates:["/obj/structure/closet","/obj/structure/closet/crate"],fallbackPattern:/\/obj\/structure\/closet/},{label:"Area",candidates:["/area/station/hallway/primary","/area/station/maintenance/department","/area/space"],fallbackPattern:/\/area\/station/}]}];function Pl(r){let e=r.slice(r.lastIndexOf("/")+1)||r;return e.length>10?e.slice(0,9)+"…":e}function rp(r,e,t){for(let n of r)if(e.has(n))return n;if(t&&e.size>0){for(let n of e)if(t.test(n))return n}return r[0]}var Gr=class{constructor(e,t,n,i){this.atlas=e;this.cb=t;this.look=i;this.pageTabsEl=p("div","wb-hb-pages"),this.slotsEl=p("div","wb-hb-slots");let a=p("button","wb-hb-nav","‹");a.type="button",a.title=g("prevPage")+" ([)",a.onclick=()=>this.stepPage(-1);let o=p("button","wb-hb-nav","›");o.type="button",o.title=g("nextPage")+" (])",o.onclick=()=>this.stepPage(1);let s=p("button","wb-hb-store",g("storeSlot"));s.type="button",s.title=g("storeSlotTip"),s.onclick=()=>this.storeCurrentBrush();let c=p("button","wb-hb-nav","+");c.type="button",c.title=g("newHotbarPage"),c.onclick=()=>this.addCustomPage();let l=Xr();l.title=g("dragPanelTip");let d=p("div","wb-hb-head",l,a,this.pageTabsEl,o,c,s);d.title=g("dragPanelTip"),this.headEl=d,this.root=p("div","wb-hotbar",d,this.slotsEl),this.loadPages(),this.render(),this.unwatchAtlas=this.atlas.watch(()=>{this.thumbRaf||(this.thumbRaf=requestAnimationFrame(()=>{this.thumbRaf=0,this.refreshThumbs()}))}),n.addEventListener("abort",()=>{cancelAnimationFrame(this.thumbRaf),this.unwatchAtlas()},{once:!0})}atlas;cb;look;root;headEl;pageTabsEl;slotsEl;pages=[];activePageIdx=0;activeSlotIdx=-1;draggingSlotIdx=null;unwatchAtlas;thumbRaf=0;userCustomized=!1;buildDefaultPages(e){return ip.map(t=>({id:t.id,name:g(t.nameKey),builtin:!0,slots:t.items.slice(0,$n).map(n=>{let i=rp(n.candidates,e,n.fallbackPattern);return{kind:"prefab",prefab:B(i),label:n.label}})}))}loadPages(){try{let e=localStorage.getItem(Sl);if(e){let t=JSON.parse(e);if(Array.isArray(t)&&t.length>0){this.pages=t.map(n=>({id:String(n.id||Math.random()),name:String(n.name||"Page"),builtin:!!n.builtin,slots:Array.from({length:$n},(i,a)=>n.slots?.[a]??null)})),this.userCustomized=!0;return}}}catch{}this.pages=this.buildDefaultPages(new Set)}savePages(){this.userCustomized=!0;try{localStorage.setItem(Sl,JSON.stringify(this.pages))}catch{}}syncAvailablePaths(e){this.userCustomized||e.size===0||(this.pages=this.buildDefaultPages(e),this.render())}stepPage(e){this.pages.length!==0&&(this.activePageIdx=(this.activePageIdx+e+this.pages.length)%this.pages.length,this.activeSlotIdx=-1,this.render())}selectSlot(e){let t=this.pages[this.activePageIdx];if(!t||e<0||e>=$n)return;let n=t.slots[e];if(!n){t.slots[e]=this.cloneSlot(this.cb.captureCurrent()),this.activeSlotIdx=e,this.savePages(),this.render(),Z(g("slotSaved").replace("{n}",String(e+1)));return}this.activeSlotIdx=e,this.cb.onActivateSlot(this.cloneSlot(n)),this.render()}pinPath(e){let t=this.pages[this.activePageIdx];if(!t)return;let n={kind:"prefab",prefab:B(e),label:Pl(e)},i=t.slots.findIndex(o=>o===null),a=i>=0?i:this.activeSlotIdx>=0?this.activeSlotIdx:$n-1;t.slots[a]=n,this.activeSlotIdx=a,this.savePages(),this.render(),Z(g("slotSaved").replace("{n}",String(a+1)))}storeCurrentBrush(){let e=this.pages[this.activePageIdx];if(!e)return;let t=this.cloneSlot(this.cb.captureCurrent()),n=e.slots.findIndex(a=>a===null),i=n>=0?n:this.activeSlotIdx>=0?this.activeSlotIdx:0;e.slots[i]=t,this.activeSlotIdx=i,this.savePages(),this.render(),Z(g("slotSaved").replace("{n}",String(i+1)))}pageList(){return this.pages.map((e,t)=>({name:e.name,active:t===this.activePageIdx,builtin:!!e.builtin}))}showPage(e){this.activePageIdx=e,this.activeSlotIdx=-1,this.render()}removePage(e){this.pages.length<=1||(this.pages.splice(e,1),this.activePageIdx=Math.max(0,Math.min(this.activePageIdx,this.pages.length-1)),this.savePages(),this.render())}addCustomPage(){let e=this.pages.length+1,t={id:`custom-${Date.now()}`,name:`${g("customPage")} ${e}`,builtin:!1,slots:new Array($n).fill(null)};this.pages.push(t),this.activePageIdx=this.pages.length-1,this.activeSlotIdx=-1,this.savePages(),this.render()}cloneSlot(e){return e.kind==="prefab"?{kind:"prefab",prefab:he(e.prefab),label:e.label}:{kind:"stamp",stack:St(e.stack)??[],label:e.label}}render(){this.pageTabsEl.replaceChildren(...this.pages.map((i,a)=>{let o=p("button","wb-hb-tab"+(a===this.activePageIdx?" is-active":""),i.name);return o.type="button",o.onclick=()=>this.showPage(a),i.builtin||(o.oncontextmenu=s=>{s.preventDefault(),this.removePage(a)},o.title=g("rightClickRemovePage")),o}));let e=this.pages[this.activePageIdx],t=this.cb.getIndex(),n=document.createDocumentFragment();for(let i=0;i<$n;i++){let a=e?.slots[i]??null,o=p("button","wb-hb-slot"+(i===this.activeSlotIdx?" is-active":"")+(a?"":" is-empty"));o.type="button",o.dataset.slot=String(i),o.draggable=!!a;let s=p("span","wb-hb-key mono",String(i+1));if(a){let c=p("canvas","wb-hb-thumb");c.width=28,c.height=28,c.dataset.hbSlot=String(i),this.paintSlotThumb(c,a,t);let l=p("span","wb-hb-label",a.label),d=null;if(a.kind==="prefab"){let h=rt(a.prefab,"dir");h&&Ml[h]&&(d=p("span","wb-hb-dir",Ml[h])),o.title=`${a.prefab.path} (${g("rightClickClear")})`}else d=p("span","wb-hb-dir","⧉"),o.title=`${a.label} · ${a.stack.length} atoms (${g("rightClickClear")})`;o.append(s),d&&o.append(d),o.append(c,l)}else o.title=g("emptySlotTip"),o.append(s,p("span","wb-hb-plus","+"));o.onclick=()=>this.selectSlot(i),o.oncontextmenu=c=>{c.preventDefault(),e&&e.slots[i]&&(e.slots[i]=null,this.activeSlotIdx===i&&(this.activeSlotIdx=-1),this.savePages(),this.render())},a&&(o.ondragstart=c=>{this.draggingSlotIdx=i,o.classList.add("is-dragging"),c.dataTransfer&&(c.dataTransfer.effectAllowed="copyMove",c.dataTransfer.setData("application/x-dmrun-hotbar-slot",String(i)),a.kind==="prefab"&&(c.dataTransfer.setData("application/x-dmrun-prefab",JSON.stringify({path:a.prefab.path})),c.dataTransfer.setData("text/plain",a.prefab.path)))},o.ondragend=()=>{this.draggingSlotIdx=null,o.classList.remove("is-dragging");for(let c of this.slotsEl.querySelectorAll(".is-drop"))c.classList.remove("is-drop")}),o.ondragover=c=>{if(c.preventDefault(),c.dataTransfer){let l=this.draggingSlotIdx!==null||Array.from(c.dataTransfer.types??[]).includes("application/x-dmrun-hotbar-slot");c.dataTransfer.dropEffect=l?"move":"copy"}this.draggingSlotIdx!==i&&o.classList.add("is-drop")},o.ondragleave=()=>o.classList.remove("is-drop"),o.ondrop=c=>{if(c.preventDefault(),o.classList.remove("is-drop"),!e)return;let l=c.dataTransfer?.getData("application/x-dmrun-hotbar-slot");if(l!==void 0&&l!==""||this.draggingSlotIdx!==null){let f=l!==void 0&&l!==""?Number(l):this.draggingSlotIdx;if(this.draggingSlotIdx=null,Number.isInteger(f)&&f>=0&&f<$n&&f!==i){let b=e.slots[f];e.slots[f]=e.slots[i],e.slots[i]=b,this.activeSlotIdx===f?this.activeSlotIdx=i:this.activeSlotIdx===i&&(this.activeSlotIdx=f),this.savePages(),this.render()}return}let h=c.dataTransfer?.getData("application/x-dmrun-prefab");if(h)try{let f=JSON.parse(h);f.path&&f.path.startsWith("/")&&(e.slots[i]={kind:"prefab",prefab:B(f.path),label:Pl(f.path)},this.activeSlotIdx=i,this.savePages(),this.render())}catch{}},n.append(o)}this.slotsEl.replaceChildren(n)}paintSlotThumb(e,t,n){let i=t.kind==="prefab"?t.prefab:t.stack.find(s=>s.kind==="obj"||s.kind==="mob")??t.stack.find(s=>s.kind==="turf")??t.stack[0];if(!i)return;let a=this.atlas.resolveVisual(i),o=a?this.atlas.getSprite(a):this.atlas.getTypeThumbnail(i.path);this.look?this.look.thumb(e,o):li(e,o,i.path,n?.types[i.path])}refreshThumbs(){let e=this.pages[this.activePageIdx];if(!e)return;let t=this.cb.getIndex(),n=this.slotsEl.querySelectorAll("canvas[data-hb-slot]");for(let i of n){let a=Number(i.dataset.hbSlot),o=e.slots[a];o&&this.paintSlotThumb(i,o,t)}}};var Yr=100;function ap(r,e,t){return e?t==="exact"?r===e:t==="subtype"?r===e||r.startsWith(e+"/"):r.toLowerCase().includes(e.toLowerCase()):!0}function sp(r,e,t){if(!e&&!t)return!0;let n=e.toLowerCase(),i=t.toLowerCase();for(let a of r.vars){let o=!n||a.key.toLowerCase()===n,s=!i||a.value.toLowerCase().includes(i);if(o&&s)return!0}return!1}function op(r,e,t=5e4){let n=e.pathQuery.trim(),i=e.varKey.trim(),a=e.varValue.trim();if(!n&&!i&&!a)return{hits:[],truncated:!1};let o=e.allLoadedZ?r.getLoadedZLevels():[r.z],s=[],c=!1;for(let l of o)for(let d=1;d<=r.height;d++)for(let h=1;h<=r.width;h++){let f=r.getStack(h,d,l);if(f)for(let b=0;b<f.length;b++){let x=f[b];if(ap(x.path,n,e.matchMode)&&sp(x,i,a)){if(s.length>=t)return c=!0,{hits:s,truncated:c};s.push({x:h,y:d,z:l,stackIdx:b,prefab:x})}}}return{hits:s,truncated:c}}var Ur=class{constructor(e,t){this.cb=e;this.pathInput=ne("","search"),this.pathInput.className="mono",this.pathInput.placeholder="/obj/machinery/door/airlock",this.pathInput.spellcheck=!1,this.modeSelect=It([["contains",g("matchContains")],["subtype",g("matchSubtype")],["exact",g("matchExact")]],"contains"),this.varKeyInput=ne("","text"),this.varKeyInput.className="mono",this.varKeyInput.placeholder=g("varKeyOptional"),this.varKeyInput.spellcheck=!1,this.varValInput=ne("","text"),this.varValInput.className="mono",this.varValInput.placeholder=g("varValOptional"),this.varValInput.spellcheck=!1,this.allZCheck=ne("","checkbox");let n=p("label","check wb-srch-check",this.allZCheck,g("searchAllZ")),i=p("button","primary wb-mini-btn",g("searchRun"));i.type="button",i.onclick=()=>this.runSearch();let a=p("button","wb-mini-btn",g("clearHighlight"));a.type="button",a.onclick=()=>this.clearHighlights();let o=p("button","wb-icon-mini","×");o.type="button",o.title="Esc",o.onclick=()=>this.close(),this.replaceModeSelect=It([["path",g("replacePath")],["set_var",g("replaceSetVar")],["del_var",g("replaceDelVar")],["delete",g("replaceDeleteAtom")]],"path"),this.replaceValA=ne("","text"),this.replaceValA.className="mono",this.replaceValA.placeholder="/obj/...",this.replaceValA.spellcheck=!1,this.replaceValB=ne("","text"),this.replaceValB.className="mono",this.replaceValB.placeholder=g("varValue"),this.replaceValB.spellcheck=!1,this.replaceValB.hidden=!0,this.replaceModeSelect.onchange=()=>this.updateReplaceInputs();let s=p("button","wb-mini-btn danger",g("batchReplaceBtn"));s.type="button",s.onclick=()=>this.runBatchReplace(),this.summaryEl=p("div","wb-srch-summary muted",g("searchReady")),this.resultsEl=p("div","wb-srch-results"),this.pagerEl=p("div","wb-srch-pager");let c=f=>{f.key==="Enter"?(f.preventDefault(),this.runSearch()):f.key==="Escape"&&(f.preventDefault(),this.close())};for(let f of[this.pathInput,this.varKeyInput,this.varValInput])f.addEventListener("keydown",c,{signal:t});let l=p("div","wb-srch-head",p("strong","",g("globalSearchTitle")),o),d=p("div","wb-srch-form",p("div","wb-srch-row",this.pathInput,this.modeSelect),p("div","wb-srch-row",this.varKeyInput,this.varValInput),p("div","wb-srch-row wb-srch-actions",n,a,i)),h=p("details","wb-srch-replace",p("summary","",g("batchReplaceTitle")),p("div","wb-srch-replace-body",this.replaceModeSelect,this.replaceValA,this.replaceValB,s));this.root=p("section","wb-search-modal",l,d,h,this.summaryEl,this.resultsEl,this.pagerEl),this.root.hidden=!0}cb;root;pathInput;modeSelect;varKeyInput;varValInput;allZCheck;replaceModeSelect;replaceValA;replaceValB;summaryEl;resultsEl;pagerEl;hits=[];truncated=!1;page=0;activeHitIdx=-1;get isOpen(){return!this.root.hidden}get hitCount(){return this.hits.length}find(e,t){this.pathInput.value=e,this.modeSelect.value=t,this.modeSelect.dispatchEvent(new Event("change")),this.varKeyInput.value=this.varValInput.value="",this.open(),this.runSearch()}step(e){if(!this.hits.length)return;this.activeHitIdx=this.activeHitIdx<0&&e<0?this.hits.length-1:(this.activeHitIdx+e+this.hits.length)%this.hits.length,this.page=Math.floor(this.activeHitIdx/Yr);let t=this.hits[this.activeHitIdx];this.cb.onJumpTo(t.x,t.y,t.z),this.renderResults(),this.resultsEl.querySelector(".is-active")?.scrollIntoView({block:"nearest"})}open(e){this.root.hidden=!1,this.cb.onVisibility?.(!0),e&&!this.pathInput.value&&(this.pathInput.value=e),this.pathInput.focus(),this.pathInput.select()}close(){this.root.hidden=!0,this.cb.onVisibility?.(!1)}toggle(e){this.isOpen?this.close():this.open(e)}updateReplaceInputs(){let e=this.replaceModeSelect.value;e==="path"?(this.replaceValA.hidden=!1,this.replaceValA.placeholder="/turf/... or /obj/...",this.replaceValB.hidden=!0):e==="set_var"?(this.replaceValA.hidden=!1,this.replaceValA.placeholder=g("varKey"),this.replaceValB.hidden=!1,this.replaceValB.placeholder=g("varValue")):e==="del_var"?(this.replaceValA.hidden=!1,this.replaceValA.placeholder=g("varKey"),this.replaceValB.hidden=!0):(this.replaceValA.hidden=!0,this.replaceValB.hidden=!0)}clearHighlights(){this.cb.getDoc().searchHighlights.clear(),this.hits=[],this.page=0,this.activeHitIdx=-1,this.summaryEl.textContent=g("searchReady"),this.resultsEl.replaceChildren(),this.pagerEl.replaceChildren(),this.cb.onHighlightsChanged()}memo(){return this.hits.length?{hits:this.hits,truncated:this.truncated,page:this.page,active:this.activeHitIdx}:void 0}recall({hits:e,truncated:t,page:n,active:i}){this.hits=e,this.truncated=t,this.page=n,this.activeHitIdx=i,this.syncHighlightsForActiveZ(),this.renderResults()}syncHighlightsForActiveZ(){let e=this.cb.getDoc();e.searchHighlights.clear();for(let t of this.hits)t.z===e.z&&e.searchHighlights.add(e.tileIndex(t.x,t.y));this.cb.onHighlightsChanged()}runSearch(){let e=this.cb.getDoc(),t={pathQuery:this.pathInput.value,matchMode:this.modeSelect.value,varKey:this.varKeyInput.value,varValue:this.varValInput.value,allLoadedZ:this.allZCheck.checked},{hits:n,truncated:i}=op(e,t);this.hits=n,this.truncated=i,this.page=0,this.activeHitIdx=-1,this.syncHighlightsForActiveZ(),this.renderResults()}renderResults(){let e=this.hits.length;if(e===0){this.summaryEl.textContent=g("searchNoHits"),this.resultsEl.replaceChildren(Ve(g("searchNoHits"))),this.pagerEl.replaceChildren();return}let t=Math.ceil(e/Yr);this.page=Math.max(0,Math.min(this.page,t-1));let n=this.page*Yr,i=Math.min(e,n+Yr);this.summaryEl.textContent=g("searchHitCount").replace("{n}",String(e))+(this.truncated?" (50,000+)":"");let a=document.createDocumentFragment();for(let o=n;o<i;o++){let s=this.hits[o],c=s.prefab.vars.length?s.prefab.vars.slice(0,3).map(d=>`${d.key}=${d.value}`).join("; ")+(s.prefab.vars.length>3?" …":""):"",l=p("button","wb-srch-hit"+(o===this.activeHitIdx?" is-active":""),Ut(`(${s.x},${s.y},Z${s.z})`),p("span","wb-srch-hit-path mono",s.prefab.path),c?p("span","wb-srch-hit-vars mono",c):null);l.type="button",l.title=s.prefab.path+(c?`
${c}`:""),l.onclick=()=>{this.activeHitIdx=o,this.cb.onJumpTo(s.x,s.y,s.z),this.renderResults()},a.append(l)}if(this.resultsEl.replaceChildren(a),t>1){let o=p("button","wb-mini-btn","‹");o.type="button",o.disabled=this.page<=0,o.onclick=()=>{this.page--,this.renderResults()};let s=p("button","wb-mini-btn","›");s.type="button",s.disabled=this.page>=t-1,s.onclick=()=>{this.page++,this.renderResults()},this.pagerEl.replaceChildren(o,Ut(`${this.page+1} / ${t}`),s)}else this.pagerEl.replaceChildren()}runBatchReplace(){if(this.hits.length===0){Z(g("searchNoHits"),!0);return}let e=this.replaceModeSelect.value,t=this.replaceValA.value.trim(),n=this.replaceValB.value.trim();if(e==="path"&&!/^\/[A-Za-z_][\w/]*$/.test(t)){Z(g("invalidReplacePath"),!0);return}if((e==="set_var"||e==="del_var")&&!/^[A-Za-z_]\w*$/.test(t)){Z(g("invalidVarName"),!0);return}let i=this.cb.getDoc(),a=new Map;for(let s of this.hits){let c=`${s.z}:${s.x}:${s.y}`,l=a.get(c);l||(l=[],a.set(c,l)),l.push(s)}let o=0;i.beginBatch("batch_replace");for(let s of a.values()){let{x:c,y:l,z:d}=s[0],h=i.getStack(c,l,d);if(!h)continue;let f=h.map(x=>({kind:x.kind,path:x.path,vars:x.vars.map(k=>({key:k.key,value:k.value}))}));s.sort((x,k)=>k.stackIdx-x.stackIdx);let b=!1;for(let x of s){let k=x.stackIdx;if(k<0||k>=f.length)continue;let P=f[k];if(e==="path")f[k]={kind:ot(t),path:t,vars:P.vars},b=!0,o++;else if(e==="set_var")f[k]=Qe(P,t,n||"null"),b=!0,o++;else if(e==="del_var")P.vars.some(v=>v.key===t)&&(f[k]=Qe(P,t,null),b=!0,o++);else if(e==="delete"){if(P.kind==="turf"||P.kind==="area")continue;f.splice(k,1),b=!0,o++}}b&&i.setTileStack(c,l,f,d)}i.commitBatch(),o>0?(this.cb.onMutated(),this.runSearch(),Z(g("batchReplacedCount").replace("{n}",String(o)))):Z(g("sanitizeNone"))}};var we=1,ce=2,fe=4,ye=8,El=[{dir:we,opp:ce,dx:0,dy:1},{dir:ce,opp:we,dx:0,dy:-1},{dir:fe,opp:ye,dx:1,dy:0},{dir:ye,opp:fe,dx:-1,dy:0}],Al=/^\/obj\/structure\/cable(?:\/|$)/,lp=/^\/obj\/machinery\/atmospherics\/(?:pipe|components|unary|binary|trinary)(?:\/|$)/,cp=/^\/obj\/machinery\/atmospherics\/pipe\/(?:smart|simple|manifold|manifold4w)(?:\/|$)/,dp=/^\/obj\/machinery\/atmospherics\/pipe\/smart(?:\/|$)/,up=/^\/obj\/structure\/disposalpipe(?:\/|$)/,pp=/^\/obj\/structure\/disposalpipe\/(?:segment|junction)(?:\/|$)/,di=/\/layer_?([1-5])$/i;function cn(r,e){return`${r},${e}`}function Il(r){if(!r)return"";let e=r.trim();return e.length>=2&&(e.startsWith('"')&&e.endsWith('"')||e.startsWith("'")&&e.endsWith("'"))?e.slice(1,-1).replace(/\\(["'\\])/g,"$1"):e}function is(r){let e=r.trim();return e==="null"?"null":e.length>=2&&e.startsWith('"')&&e.endsWith('"')?e:`"${e.replace(/\\/g,"\\\\").replace(/"/g,'\\"')}"`}function hp(r){switch(r){case we:return ce;case ce:return we;case fe:return ye;case ye:return fe;default:return 0}}function ns(r){let e=[];return r&we&&e.push(we),r&ce&&e.push(ce),r&fe&&e.push(fe),r&ye&&e.push(ye),e}function fp(r,e){return r<=e?`${r}-${e}`:`${e}-${r}`}function ls(r,e,t,n,i){let a=[{x:r,y:e}],o=t-r,s=n-e,c=i??Math.abs(o)>=Math.abs(s),l=r,d=e,h=()=>{let b=o>0?1:-1;for(;l!==t;)l+=b,a.push({x:l,y:d})},f=()=>{let b=s>0?1:-1;for(;d!==n;)d+=b,a.push({x:l,y:d})};return c?(h(),f()):(f(),h()),a}function Dl(r,e,t){if(r.length===0)return[{x:e,y:t}];let n=r.slice(),i=n[n.length-1];if(i.x===e&&i.y===t)return n;if(n.length>=2){let o=n[n.length-2];if(o.x===e&&o.y===t)return n.pop(),n}let a=ls(i.x,i.y,e,t);for(let o=1;o<a.length;o++){let s=a[o];if(n.length>=2){let c=n[n.length-2];if(c.x===s.x&&c.y===s.y){n.pop();continue}}n.push(s)}return n}function rs(r){switch(r&15){case 0:return["0-2"];case we:return["0-1"];case ce:return["0-2"];case fe:return["0-4"];case ye:return["0-8"];case we|ce:return["1-2"];case fe|ye:return["4-8"];case we|fe:return["1-4"];case we|ye:return["1-8"];case ce|fe:return["2-4"];case ce|ye:return["2-8"];case we|ce|fe:return["1-2","2-4"];case we|ce|ye:return["1-2","2-8"];case we|fe|ye:return["4-8","1-4"];case ce|fe|ye:return["4-8","2-4"];case 15:return["1-2","4-8"];default:return["0-2"]}}function mp(r,e){let t=Il(Br(r,"icon_state"))||(e?.types[r.path]?.icon_state??""),n=/^([01248])-([01248])$/.exec(t.trim());if(n){let o=Number(n[1]),s=Number(n[2]),c=Math.min(o,s),l=Math.max(o,s);if(l>0)return{d1:c,d2:l,state:`${c}-${l}`,prefab:r}}let i=rt(r,"d1"),a=rt(r,"d2");if(i!==void 0&&a!==void 0){let o=Math.min(i,a),s=Math.max(i,a);if(s>0)return{d1:o,d2:s,state:`${o}-${s}`,prefab:r}}return null}function Tl(r){return Il(r).trim().toLowerCase()}function bp(r){return Al.test(r)}function Rl(r,e){if(!bp(r.path))return!1;let t=Tl(Br(r,"color")),n=Tl(e.color);if(r.path===e.basePath)return!(t&&n&&t!==n);let i=r.path==="/obj/structure/cable",a=e.basePath==="/obj/structure/cable";return i||a?!(t&&n&&t!==n):!1}function as(r,e){let t=[{key:"icon_state",value:is(e)}];return r.color&&r.color.trim()&&t.push({key:"color",value:is(r.color.trim())}),B(r.basePath,t)}function Ll(r,e,t,n){let i=[],a=[],o=[],s=new Set;for(let d of r){if(!Rl(d,t)){i.push(he(d));continue}let h=mp(d,n);if(!h){i.push(he(d));continue}h.d1>0&&h.d2>0?s.has(h.state)||(s.add(h.state),a.push(h)):h.d1===0&&h.d2>0&&o.push(h)}let c=0;for(let d of o)c|=d.d2;let l=[];if(a.length===0){let d=(e|c)&15,h=rs(d);for(let f of h)l.push(as(t,f))}else{let d=0,h=new Map,f=(v,T)=>{h.has(v)||h.set(v,new Set),h.has(T)||h.set(T,new Set),h.get(v).add(T),h.get(T).add(v)};for(let v of a)l.push(he(v.prefab)),d|=v.d1|v.d2,f(v.d1,v.d2);let b=(v,T)=>{let L=fp(v,T);s.has(L)||(s.add(L),l.push(as(t,L)),d|=v|T,f(v,T))},x=(e|c)&~d&15,k=ns(x);if(k.length===1){let v=k[0],T=hp(v),L=0;d&T?L=T:(v===fe||v===ye)&&d&ce?L=ce:(v===we||v===ce)&&d&fe?L=fe:L=ns(d)[0]??0,L>0?b(v,L):b(0,v)}else if(k.length===2)b(k[0],k[1]);else if(k.length>=3)for(let v of rs(x)){let[T,L]=v.split("-").map(Number);b(T,L)}let P=ns(e&d);if(P.length>=2){let v=L=>{let y=new Set([L]),w=[L];for(;w.length;){let C=w.shift();for(let M of h.get(C)??[])y.has(M)||(y.add(M),w.push(M))}return y},T=v(P[0]);for(let L=1;L<P.length;L++)T.has(P[L])||(b(P[0],P[L]),T=v(P[0]))}}return cs(i,l)}function zl(r,e){let t=e?.types[r.path],n=Oi(r,t);return n!==void 0&&n>=1&&n<=5?n:2}function ss(r){return dp.test(r)}function gp(r){return lp.test(r)}function vp(r){return cp.test(r)}function yp(r){switch(r&15){case 0:case we:case ce:case we|ce:return{shape:"simple",dir:ce};case fe:case ye:case fe|ye:return{shape:"simple",dir:fe};case we|fe:return{shape:"simple",dir:5};case ce|fe:return{shape:"simple",dir:6};case we|ye:return{shape:"simple",dir:9};case ce|ye:return{shape:"simple",dir:10};case ce|fe|ye:return{shape:"manifold",dir:we};case we|fe|ye:return{shape:"manifold",dir:ce};case we|ce|ye:return{shape:"manifold",dir:fe};case we|ce|fe:return{shape:"manifold",dir:ye};case 15:return{shape:"manifold4w",dir:ce};default:return{shape:"simple",dir:ce}}}function wp(r,e,t,n,i,a,o){let s=r.path,c=rt(r,"dir")??e?.types[s]?.dir??ce;if(!ss(s)&&/\/manifold4w(?:\/|$)/.test(s))return 15;if(!ss(s)&&/\/manifold(?:\/|$)/.test(s))return c===we||c===ce||c===fe||c===ye?15&~c:15&~ce;if(c===5||c===6||c===9||c===10)return c;let l=c===fe||c===ye,d=l?fe:we,h=l?ye:ce;if(t&&n!==void 0&&i!==void 0&&a){let f=l?[n+1,i]:[n,i+1],b=l?[n-1,i]:[n,i-1],x=!o?.has(cn(f[0],f[1]))&&t.contains(f[0],f[1])&&os(t.getStack(f[0],f[1]),a,e),k=!o?.has(cn(b[0],b[1]))&&t.contains(b[0],b[1])&&os(t.getStack(b[0],b[1]),a,e);if(x&&!k)return d;if(k&&!x)return h}return d|h}function xp(r,e,t){let n;if(/\/(?:simple|manifold4w|manifold)(?:\/|$)/.test(r)?n=r.replace(/\/(?:simple|manifold4w|manifold)(?=\/|$)/,`/${e}`):n=`${r.replace(/\/+$/,"")}/${e}`,!t||t.types[n])return n;let i=n.replace(di,"");if(t.types[i])return i;let a=`/obj/machinery/atmospherics/pipe/${e}`;return t.types[a]?a:n}function kp(r,e,t){let n=di.exec(r);if(n){let i=r.slice(0,n.index),a=`${i}/layer${e}`;if(t?.types[a])return{path:a,pathEncodesLayer:!0};if(Number(n[1])===e)return{path:r,pathEncodesLayer:!0};if(!t||t.types[i])return{path:i,pathEncodesLayer:!1}}else if(t&&e!==2){let i=`${r}/layer${e}`;if(t.types[i])return{path:i,pathEncodesLayer:!0}}return{path:r,pathEncodesLayer:!1}}function Bl(r,e,t,n){let i=n?.path??e.basePath,{shape:a,dir:o}=yp(r),s=ss(i),c,l=!1;if(s){let f=kp(i,e.pipingLayer,t);c=f.path,l=f.pathEncodesLayer}else{let f=i,b=di.exec(f);b&&Number(b[1])!==e.pipingLayer&&(f=f.slice(0,b.index)),c=xp(f,a,t)}let d=n?{kind:ot(c),path:c,vars:n.vars.map(f=>({key:f.key,value:f.value}))}:B(c);d=Qe(d,"dir",String(o));let h=t?.types[c]?.piping_layer;return e.pipingLayer!==2?d=Qe(d,"piping_layer",String(e.pipingLayer)):l||typeof h=="number"&&h!==2?d=Qe(d,"piping_layer","2"):d=Qe(d,"piping_layer",null),e.color&&e.color.trim()&&!n&&(d=Qe(d,"pipe_color",is(e.color.trim()))),d}function _l(r,e,t,n,i,a,o,s,c){let l=[],d,h=0;for(let x of r)vp(x.path)&&zl(x,i)===t.pipingLayer?(h|=wp(x,i,a,o,s,t,c),d||(d=x)):l.push(he(x));if(n&&!d)return r.map(he);let f=(e|h)&15,b=Bl(f,t,i,n?d:void 0);return cs(l,[b])}function Sp(r){return up.test(r)}function Mp(r){return pp.test(r)}function Pp(r,e){let t=r.replace(/\/(?:segment|junction|broken)(?:\/.*)?$/,"")||"/obj/structure/disposalpipe",n=r.includes("/segment")?r:e?.types[`${t}/segment`]?`${t}/segment`:"/obj/structure/disposalpipe/segment",i=e?.types[`${t}/junction`]?`${t}/junction`:"/obj/structure/disposalpipe/junction";return{segment:n,junction:i}}function Tp(r,e){let t=r.path,n=rt(r,"dir")??e?.types[t]?.dir??ce;if(/\/junction(?:\/|$)/.test(t))switch(n){case we:return we|ce|fe;case ce:return we|ce|ye;case fe:return fe|ye|ce;case ye:return fe|ye|we;default:return we|ce|fe}return n===5||n===6||n===9||n===10?n:n===fe||n===ye?fe|ye:we|ce}function Ol(r,e,t){let{segment:n,junction:i}=Pp(e.basePath,t);switch(r&15){case 0:case we:case ce:case we|ce:return[B(n,[{key:"dir",value:String(ce)}])];case fe:case ye:case fe|ye:return[B(n,[{key:"dir",value:String(fe)}])];case we|fe:return[B(n,[{key:"dir",value:"5"}])];case ce|fe:return[B(n,[{key:"dir",value:"6"}])];case we|ye:return[B(n,[{key:"dir",value:"9"}])];case ce|ye:return[B(n,[{key:"dir",value:"10"}])];case we|ce|fe:return[B(i,[{key:"dir",value:String(we)}])];case we|ce|ye:return[B(i,[{key:"dir",value:String(ce)}])];case fe|ye|ce:return[B(i,[{key:"dir",value:String(fe)}])];case fe|ye|we:return[B(i,[{key:"dir",value:String(ye)}])];case 15:return[B(n,[{key:"dir",value:String(ce)}]),B(n,[{key:"dir",value:String(fe)}])];default:return[B(n,[{key:"dir",value:String(ce)}])]}}function Cl(r,e,t,n,i){let a=[],o=!1,s=0;for(let d of r)Mp(d.path)?(o=!0,s|=Tp(d,i)):a.push(he(d));if(n&&!o)return r.map(he);let c=(e|s)&15,l=Ol(c,t,i);return cs(a,l)}function cs(r,e){let t=r.slice(),n=t.findIndex(i=>i.kind==="turf"||i.kind==="area");return n>=0?t.splice(n,0,...e):t.push(...e),t}function os(r,e,t){return r?e.kind==="cable"?r.some(n=>Rl(n,e)):e.kind==="pipe"?r.some(n=>gp(n.path)&&zl(n,t)===e.pipingLayer):r.some(n=>Sp(n.path)):!1}function Vl(r){let e=[],t=new Map,n=new Map;for(let i of r){let a=Math.round(i.x),o=Math.round(i.y),s=cn(a,o);if(!t.has(s)){let c={x:a,y:o};t.set(s,c),e.push(c),n.set(s,0)}}for(let i of e){let a=cn(i.x,i.y),o=n.get(a)??0;for(let s of El)t.has(cn(i.x+s.dx,i.y+s.dy))&&(o|=s.dir);n.set(a,o)}return{ordered:e,byKey:t,masks:n}}function Kr(r,e){let t=r.startsWith(e)?r.slice(e.length).replace(/^\/+/,""):r;return t?t.replace(/\//g," · "):r.split("/").at(-1)||r}function qr(r){let e=[{kind:"cable",basePath:"/obj/structure/cable",pipingLayer:2,label:"Default Cable"},{kind:"cable",basePath:"/obj/structure/cable/yellow",pipingLayer:2,color:"#ffd447",label:"Yellow"},{kind:"cable",basePath:"/obj/structure/cable/red",pipingLayer:2,color:"#ff4d4d",label:"Red (HV)"},{kind:"cable",basePath:"/obj/structure/cable/blue",pipingLayer:2,color:"#4da6ff",label:"Blue"},{kind:"cable",basePath:"/obj/structure/cable/green",pipingLayer:2,color:"#4dff88",label:"Green"}],t=[{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/smart/manifold4w/supply/hidden",pipingLayer:4,color:"#0099ff",label:"Smart Supply (hidden)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/smart/manifold4w/scrubbers/hidden",pipingLayer:2,color:"#ff3333",label:"Smart Scrubbers (hidden)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/smart/manifold4w/general/visible",pipingLayer:3,label:"Smart General (visible)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/simple/supply/hidden",pipingLayer:2,label:"Classic Supply (hidden)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/simple/scrubbers/hidden",pipingLayer:2,label:"Classic Scrubbers (hidden)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/simple/general/visible",pipingLayer:2,label:"Classic General (visible)"}],n=[{kind:"disposal",basePath:"/obj/structure/disposalpipe/segment",pipingLayer:2,label:"Disposal Segment"}];if(!r?.types)return{cable:e,pipe:t,disposal:n};let i=Object.keys(r.types),a=[],o=new Set,s=["/obj/structure/cable","/obj/structure/cable/yellow","/obj/structure/cable/red","/obj/structure/cable/blue","/obj/structure/cable/green","/obj/structure/cable/orange","/obj/structure/cable/cyan","/obj/structure/cable/white"],c=M=>{if(o.has(M)||!r.types[M])return;o.add(M);let _=r.types[M];a.push({kind:"cable",basePath:M,pipingLayer:2,color:_?.color??void 0,label:M==="/obj/structure/cable"?"cable (default)":Kr(M,"/obj/structure/cable")})};for(let M of s)c(M);for(let M of i){if(a.length>=12)break;if(!Al.test(M))continue;let _=M.slice(20);!_||_.split("/").length>3||/\/(?:debug|abstract|broken|multiz|coil)/i.test(_)||c(M)}let l=[],d=new Set,h="/obj/machinery/atmospherics/pipe/smart/manifold4w",f=[`${h}/supply/hidden`,`${h}/scrubbers/hidden`,`${h}/general/hidden`,`${h}/general/visible`,`${h}/supply/visible`,`${h}/scrubbers/visible`,`${h}/cyan/hidden`,`${h}/orange/hidden`,`${h}/yellow/hidden`,`${h}/green/hidden`,`${h}/purple/hidden`,`${h}/dark/hidden`],b=M=>{let _=M.replace(di,""),E=r.types[_]?_:M;if(d.has(E))return;d.add(E);let H=r.types[E],z=H?.piping_layer,V=di.exec(E),$=typeof z=="number"&&z>=1&&z<=5?z:V?Number(V[1]):E.includes("/supply")?4:E.includes("/scrubbers")?2:3;l.push({kind:"pipe",basePath:E,pipingLayer:$,color:H?.color??void 0,label:`Smart · ${Kr(E,h)}`})};for(let M of f)r.types[M]&&b(M);for(let M of i){if(l.length>=14)break;(M===h||M.startsWith(`${h}/`))&&b(M)}let x=[],k=new Set,P="/obj/machinery/atmospherics/pipe/simple",v=[`${P}/supply/hidden`,`${P}/scrubbers/hidden`,`${P}/hidden/supply`,`${P}/hidden/scrubbers`,`${P}/general/hidden`,`${P}/general/visible`,`${P}/visible`,`${P}/hidden`,P],T=M=>{let _=M.replace(di,""),E=r.types[_]?_:M;if(k.has(E)||!r.types[E])return;k.add(E);let H=r.types[E],z=H?.piping_layer,V=typeof z=="number"&&z>=1&&z<=5?z:2;x.push({kind:"pipe",basePath:E,pipingLayer:V,color:H?.color??void 0,label:`Classic · ${Kr(E,P)}`})};for(let M of v)T(M);for(let M of i){if(x.length>=10)break;if(M===P||M.startsWith(`${P}/`)){if(/\/(?:insulated|heat_exchanging|abstract|broken)/i.test(M))continue;T(M)}}let L=[...l,...x],y=[],w=new Set,C=["/obj/structure/disposalpipe/segment",...i.filter(M=>/^\/obj\/structure\/disposalpipe\/segment(?:\/|$)/.test(M))];for(let M of C)if(!(w.has(M)||!r.types[M])&&(w.add(M),y.push({kind:"disposal",basePath:M,pipingLayer:2,label:Kr(M,"/obj/structure/disposalpipe")}),y.length>=6))break;return{cable:a.length?a:e,pipe:L.length?L:t,disposal:y.length?y:n}}function Hl(r,e,t,n){let i=e.filter(f=>r.contains(Math.round(f.x),Math.round(f.y)));if(i.length===0)return 0;let{ordered:a,byKey:o,masks:s}=Vl(i),c=new Map;for(let f of a){let b=cn(f.x,f.y),x=s.get(b)??0;for(let k of El){let P=f.x+k.dx,v=f.y+k.dy;if(!r.contains(P,v))continue;let T=cn(P,v);if(o.has(T))continue;let L=r.getStack(P,v);if(os(L,t,n)){x|=k.dir;let y=c.get(T);y?y.addMask|=k.opp:c.set(T,{x:P,y:v,addMask:k.opp})}}s.set(b,x)}let l=new Set(o.keys()),d=[];for(let f of a){let b=r.getStack(f.x,f.y);if(!b)continue;let x=s.get(cn(f.x,f.y))??0,k;t.kind==="cable"?k=Ll(b,x,t,n):t.kind==="pipe"?k=_l(b,x,t,!1,n,r,f.x,f.y,l):k=Cl(b,x,t,!1,n),d.push({x:f.x,y:f.y,nextStack:k})}for(let f of c.values()){let b=r.getStack(f.x,f.y);if(!b)continue;let x;t.kind==="cable"?x=Ll(b,f.addMask,t,n):t.kind==="pipe"?x=_l(b,f.addMask,t,!0,n,r,f.x,f.y,l):x=Cl(b,f.addMask,t,!0,n),d.push({x:f.x,y:f.y,nextStack:x})}let h=0;r.beginBatch(`smart_${t.kind}`);try{for(let f of d)r.setTileStack(f.x,f.y,f.nextStack)&&h++}finally{r.commitBatch()}return h}function Lp(r,e,t){if(!r.length)return[];let{ordered:n,masks:i}=Vl(r),a=[];for(let o of n){let s=i.get(cn(o.x,o.y))??0,c;e.kind==="cable"?c=rs(s).map(l=>as(e,l)):e.kind==="pipe"?c=[Bl(s,e,t)]:c=Ol(s,e,t),a.push({x:o.x,y:o.y,prefabs:c})}return a}function ds(r,e,t){let n=Lp(r,e,t),i=[];for(let a of n)for(let o of a.prefabs)i.push(o);return i}function Nn(){if(window.parent===window)return!1;try{return new URLSearchParams(window.location.search).get("embed")==="1"}catch{return!1}}function Jr(r){let e=r.trim().toLowerCase();return e==="127.0.0.1"||e==="localhost"||e==="[::1]"||e==="::1"}function ui(){return typeof document<"u"&&document.querySelector?.('meta[name="dmrun-studio-remote"]')?.getAttribute("content")?.trim()==="1"?!0:typeof window>"u"||!window.location?.hostname?!1:!Jr(window.location.hostname)}function Fn(r){if(!r||!ui())return!1;try{let e=typeof window<"u"&&window.location?.origin?window.location.origin:void 0,t=e?new URL(r,e):new URL(r);return Jr(t.hostname)}catch{return!1}}function Ui(r){if(!r)return"";try{let e=typeof window<"u"&&window.location?.origin?window.location.origin:void 0,t=e?new URL(r,e):new URL(r);if(Jr(t.hostname)){if(ui())return"";t.searchParams.set("autoconnect","1"),t.searchParams.set("player","Mapper")}return t.href}catch{return r}}function Gi(r){if(!r||!r.trim())return"";try{let e=typeof window<"u"&&window.location?.origin?window.location.origin:void 0,t=e?new URL(r.trim(),e):new URL(r.trim());if(t.protocol==="http:"||t.protocol==="https:")return t.href}catch{}return""}function us(r,e,t=ui()){let n=[Gi(r.public_url),Gi(e?.public_url),Gi(r.http_url),Gi(r.target_url),Gi(r.url)].filter(Boolean);if(n.length===0)return"";if(t){let i=n.find(a=>{try{return!Jr(new URL(a).hostname)}catch{return!1}});if(i)return i}return n[0]}function Yi(r){if(r==null)return"null";if(typeof r=="string")return r;if(typeof r=="number"||typeof r=="boolean")return String(r);try{return JSON.stringify(r)}catch{return String(r)}}function jl(r){if(!r||typeof r!="object")return null;let e=r,t=typeof e.path=="string"?e.path:typeof e.type=="string"?e.type:typeof e.type_path=="string"?e.type_path:"";if(!t)return null;let n=[];if(Array.isArray(e.vars)){for(let i of e.vars)if(i&&typeof i=="object"){let a=i,o=typeof a.key=="string"?a.key:typeof a.name=="string"?a.name:"";o&&n.push({key:o,value:Yi(a.value)})}}else if(e.vars&&typeof e.vars=="object")for(let[i,a]of Object.entries(e.vars))n.push({key:i,value:Yi(a)});return{kind:typeof e.kind=="string"&&e.kind?e.kind:ot(t),path:t,vars:n}}function $l(r){let e=[];if(Array.isArray(r))e=r;else if(r&&typeof r=="object"){let n=r,i=n.atoms??n.objects??n.items??n.contents;if(Array.isArray(i))e=i;else{let a=[];Array.isArray(n.movables)&&a.push(...n.movables),n.turf&&typeof n.turf=="object"&&a.push(n.turf),n.area&&typeof n.area=="object"&&a.push(n.area),e=a}}if(!Array.isArray(e))return[];let t=[];for(let n of e){if(!n||typeof n!="object")continue;let i=n,a=i.id??i.obj_id??i.ref;if(a==null)continue;let o=String(i.path??i.type??i.type_path??"/datum");t.push({id:typeof a=="number"||typeof a=="string"?a:String(a),path:o,name:typeof i.name=="string"?i.name:void 0,icon_state:typeof i.icon_state=="string"?i.icon_state:void 0,dir:typeof i.dir=="number"?i.dir:void 0,kind:typeof i.kind=="string"?i.kind:ot(o)})}return t}function Nl(r){let e=r&&typeof r=="object"?r:{},t=String(e.id??e.obj_id??""),n=String(e.path??e.type??e.type_path??""),i=typeof e.name=="string"?e.name:"",a=typeof e.kind=="string"&&e.kind?e.kind:ot(n),o=new Map,s=(l,d)=>{if(!(!l||typeof l!="object")){if(Array.isArray(l)){for(let h of l){if(!h||typeof h!="object")continue;let f=h,b=typeof f.name=="string"?f.name:typeof f.key=="string"?f.key:"";if(!b)continue;let x=Yi(f.value),k=f.default!==void 0?Yi(f.default):void 0,P=typeof f.is_own=="boolean"?f.is_own:typeof f.modified=="boolean"?f.modified:typeof f.overridden=="boolean"?f.overridden:d,v=o.get(b);o.set(b,{name:b,value:x,defaultValue:k??v?.defaultValue??(P?void 0:x),isOwn:P||!!v?.isOwn})}return}for(let[h,f]of Object.entries(l)){let b=Yi(f),x=o.get(h);d?o.set(h,{name:h,value:b,defaultValue:x?.defaultValue,isOwn:!0}):x?x.defaultValue=b:o.set(h,{name:h,value:b,defaultValue:b,isOwn:!1})}}};s(e.default_vars??e.defaults,!1),s(e.vars,!1),s(e.own_vars??e.overrides??e.modified_vars,!0);let c=Array.from(o.values()).sort((l,d)=>l.isOwn!==d.isOwn?l.isOwn?-1:1:l.name.localeCompare(d.name));return{id:t,path:n,name:i,kind:a,vars:c}}var _p={error:"error",cancel:"cancel",demo:"liveDemoUnavailable",started:"liveStartedToast",startFailed:"liveStartError",attached:"liveAttachedToast",addressMissing:"liveAttachUrlHint",stopped:"liveStoppedToast",checkpointSaved:"liveCheckpointSaved",rewound:"liveRewound",noCheckpoint:"liveNoCheckpoint",nothingToPush:"liveNothingToPush",pushed:"livePushedToast",spawned:"liveVvSpawned",deleted:"liveVvDeleted"},Cp={startTimeout:["Live start request timed out after {n}s — check Studio logs or workspace .dme and retry.","Live start request timed out after {n}s — check Studio logs or workspace .dme and retry."],attachTimeout:["Live attach request timed out after {n}s.","Live attach request timed out after {n}s."],exited:["Live VM exited (code {code})","Live VM exited (code {code})"],resumedBeforeDetach:["断开挂载前已自动恢复在线服务器运行","Automatically resumed attached live server before detaching"],leavePaused:["当前挂载的在线服务器仍处于暂停状态，关闭页面不会自动恢复运行！","The attached live server is still PAUSED; closing this tab will NOT resume it!"],remoteLoopback:["无法在远程浏览器中打开回环地址 {url}","Cannot open loopback address {url} from a remote browser"],remoteLoopbackHelp:["当前 Studio 部署在远程服务器，但该实机没有配置公开访问地址（public_url）。请在「服主台 → 实例设置」中填写该服务器的公开 URL（如 https://spacestation14cn.com/play/），或通过「连接服主台实例」重新附加。","Studio is hosted remotely, but this live target has no public_url configured. Set public_url in Operator → Instance Settings (e.g. https://your-domain/play/) and re-attach via the Operator instance button."],varSet:["VV {name} = {value}","VV {name} = {value}"],pickPlayer:["请先在「角色工具」中明确选择目标玩家，避免误操作影响其他在线玩家。","Select a target player in Actor Tools first so other online players are not affected."],manyPlayers:["当前有多个在线玩家，请先在「角色工具」中指定目标玩家后再操作。","Multiple players are online — choose an explicit target player in Actor Tools first."],pickToLocate:["请先选择要定位的玩家。","Select a player to locate first."],notOnTile:["{who} 当前不在地图格上（可能在容器或大厅中）。","{who} is not currently on a map tile."],outsideSnapshot:["{who} 当前位于 ({x}, {y}, Z{z})，不在当前拉取快照范围内（{x1}..{x2}, {y1}..{y2}, Z{liveZ}）。","{who} is at ({x}, {y}, Z{z}), outside this snapshot ({x1}..{x2}, {y1}..{y2}, Z{liveZ})."],located:["已定位到 {who} ({x}, {y}, Z{z})","Located {who} at ({x}, {y}, Z{z})"],waitingForClient:["已打开实时画面，正在等待客户端自动连入…","Opened Live View — waiting for client to auto-connect…"],noClientYet:["实时客户端尚未连入，请等待画面连接后再点击一次「{action}」",'No live client connected yet — click "{action}" again once Live View connects.'],human:["操控角色","Control Character"],ghost:["自由视角","Free Ghost"],teleport:["传送到此格","Teleport Here"],possess:["附身控制","Possess"],humanDone:["已切换操控角色 {path} @ ({x}, {y}, Z{z}) — 可直接使用 WASD 移动","Controlling {path} @ ({x}, {y}, Z{z}) — use WASD to move"],ghostDone:["已切换自由观察视角 @ ({x}, {y}, Z{z})","Free Ghost camera active @ ({x}, {y}, Z{z})"],teleportDone:["已传送到 ({x}, {y}, Z{z})","Teleported to ({x}, {y}, Z{z})"],possessDone:["已附身控制 #{id} ({path})","Possessing #{id} ({path})"],nativeNoAddress:["当前远程实机仅绑定回环地址，未配置 public_url。请在服主台设置公开地址后再打开原生窗口。","Remote instance has no public_url configured — set public_url in Operator first."],nativeOpened:["已打开原生客户端窗口（{name}）","Opened native client window ({name})"],noMapReported:["当前实机未上报源码 .dmm 路径，可直接用「↓ 从实机拉回」拉取整层快照。","Live server did not report a source .dmm file path; use Pull from Live to capture a snapshot."],station:["主站 Z{z}","Station Z{z}"],server:["在线服务器","Live Server"],pullTitle:["从实机世界拉回地图","Pull Map from Live Server"],pullFromMap:["当前实机地图：{name}（{w}×{h}，共 {n} 个 Z 层）","Live Map: {name} ({w}×{h}, {n} Z-levels)"],pullFromServer:["当前实机：{name}（{w}×{h}，共 {n} 个 Z 层）","Live Server: {name} ({w}×{h}, {n} Z-levels)"],pullPreviewHint:["点击预览中的色块可直接选中对应遗迹或区域","Click any box on the Z-level preview to select an area/ruin"],pullByArea:["按遗迹 / 区域拉回（适合拉瓦兰、太空遗迹）","By Ruin / Area (Lavaland & Space Ruins)"],pullLevel:["整层快照 ({w}×{h})","Full Z-Level Snapshot ({w}×{h})"],pullPlayer:["以在线玩家为中心拉回","Around Online Player"],pullView:["当前选区 / 视口 ({x1}..{x2}, {y1}..{y2})","Current Selection / Viewport ({x1}..{x2}, {y1}..{y2})"],pullKeepAll:["调试模式：原样拉回（保留生物、物品、血迹用于复现问题）","Debug: Full Live State (keep mobs, items, blood)"],pullStrip:["制图模式：过滤运行期噪点（排除生物、血迹、子弹、特效）","Mapping: Clean Runtime Noise (strip mobs, blood, effects)"],pullToSnapshot:["打开为独立虚拟快照（仅导出，绝不覆盖原图）","Open as Virtual Snapshot (Export-Only, safe)"],pullToMap:["合并到当前画布对应坐标（便于看修改差异）","Apply onto Current Canvas (same coords, shows diff)"],pullFilterAreas:["筛选遗迹或区域名、路径…","Filter ruin or area name / path…"],pullPadNone:["边距 0 格","Padding 0"],pullPad:["边距 +{n} 格","Padding +{n}"],pullPlayerLabel:["选择在线玩家","Online Player"],pullSizeLabel:["拉取尺寸","Region Size"],pullStart:["开始拉回","Pull from Live"],pullNoPlayers:["暂无在线玩家","No online players"],pullScanning:["正在扫描 Z 层区域分布…","Scanning Z-level areas…"],pullNoAreas:["该层无命名区域（可拉整层）","No named areas (pull full Z)"],pullRuinMark:["[遗迹] ","[遗迹] "],pullScanningList:["正在扫描该 Z 层的所有遗迹与区域…","Scanning areas & ruins on this Z-level…"],pullUseLevel:["改用「整层快照」拉回","Switch to Full Z-Level"],pullUsePlayer:["改用「以玩家为中心」","Switch to Around Player"],pullNoMatch:["未找到匹配的区域。","No matching areas found."],pullNoAreasList:["该 Z 层没有检测到特殊遗迹/命名区域，可切换「整层快照」直接拉满整层。","No named areas/ruins found on this Z-level; switch to Full Z-Level Snapshot."],pullRuin:["遗迹","RUIN"],pullTiles:["{n}格","{n}格"],pullOldServer:["当前运行中的游戏服务端尚未重启加载 /admin/map/areas 接口（本局结束或重启后会自动列出所有 Z 层名称与拉瓦兰/太空遗迹）。现在可点击下方按钮直接使用「整层快照」或「以玩家为中心」拉回：","Running game server binary does not expose /admin/map/areas yet (restart/next round enables Z-level names & ruin listing). Use Full Z-Level or Around Player below:"],pullPickFirst:["请先选择要拉回的目标区域或在线玩家。","Select a target area or online player first."],pullSummary:["拉取坐标：X {x1}..{x2}, Y {y1}..{y2}, Z={z} ({w}×{h}，分 {n} 块无卡顿拉取)","Target: X {x1}..{x2}, Y {y1}..{y2}, Z={z} ({w}×{h}, {n} chunk{s})"],pullLevelLabel:["目标实机 Z 层","Target Live Z-Level"],pullScopeLabel:["拉回方式","Pull Scope"],pullFilterLabel:["实体过滤","Capture Filter"],pullTargetLabel:["打开方式","Destination"],pullStarting:["准备拉取…","Starting capture…"],pullProgress:["正在拉回区块 {done} / {total} ({pct}%)…","Capturing chunk {done} / {total} ({pct}%)…"],pulledSnapshot:["已将实机 Z{z} ({w}×{h}，{n} 格) 打开为只读导出快照","Opened live Z{z} ({w}×{h}, {n} tiles) as export-only snapshot"],pulledTiles:["已拉回 {n} 格到当前画布 (X {x1}..{x2}, Y {y1}..{y2}, Z{z})","Pulled {n} tiles into canvas (X {x1}..{x2}, Y {y1}..{y2}, Z{z})"]};function Fl(r,e={}){let t=Cp[r];return Ep(t?me(...t):g(_p[r]),e)}function me(r,e){return document.documentElement.lang?.toLowerCase().startsWith("zh")?r:e}function Ep(r,e){return r.replace(/\{(\w+)\}/g,(t,n)=>n in e?String(e[n]):t)}var Qr=class{constructor(e,t){this.signal=e;this.text=t;this.tabLink=ps(p("a","wb-icon-mini","↗")),this.frame.name="dmrun-live-preview",this.frame.setAttribute("allow","fullscreen; pointer-lock"),this.notice.hidden=!0}signal;text;notice=p("div","wb-live-split-notice");frame=p("iframe","wb-live-iframe");address=p("span","wb-live-split-url mono","");tabLink;loadedUrl="";show(e){if(!e)return;this.address.textContent=e;let t=Fn(e);if(this.notice.hidden=!t,this.frame.hidden=this.tabLink.hidden=t,t){this.tabLink.removeAttribute("href"),this.clear(),this.notice.replaceChildren(p("strong","",this.text("remoteLoopback",{url:e})),p("p","muted",this.text("remoteLoopbackHelp")));return}let n=Ui(e);this.tabLink.href=n,this.loadedUrl!==n&&(this.loadedUrl=n,this.frame.src=n)}clear(){this.loadedUrl="",this.frame.src="about:blank"}reload(e){if(!this.loadedUrl)return;let t=this.loadedUrl;this.frame.src="about:blank",requestAnimationFrame(()=>{!this.signal.aborted&&e()&&(this.frame.src=t)})}focus(e){e()&&requestAnimationFrame(()=>{if(!(this.signal.aborted||!e()))try{this.frame.focus(),this.frame.contentWindow?.focus()}catch{}})}};function ps(r){return r.target="_blank",r.rel="noopener noreferrer",r.onclick=e=>{if(!Nn()||(e.preventDefault(),!r.href))return;let t=window.location.origin&&window.location.origin!=="null"?window.location.origin:"*";window.parent.postMessage({type:"dmrun:open-external-url",url:r.href},t)},r}function Zl(r,e){let t=r.getContext("2d");if(!t)return;let{space:n,area:i,hovered:a,z:o,level:s,rect:c}=e,l=r.width,d=r.height,h=Math.max(1,n.maxX),f=Math.max(1,n.maxY),b=v=>(v-1)/h*l,x=v=>(f-v)/f*d,k=(v,T,L,y)=>{t.beginPath(),t.moveTo(v,T),t.lineTo(L,y),t.stroke()};t.fillStyle="#0b111b",t.fillRect(0,0,l,d),t.strokeStyle="rgba(148, 163, 184, 0.1)",t.lineWidth=1;for(let v=32;v<h;v+=32)k(Math.round(b(v))+.5,0,Math.round(b(v))+.5,d);for(let v=32;v<f;v+=32)k(0,Math.round(x(v))+.5,l,Math.round(x(v))+.5);let P=e.areas.filter(v=>!v.is_default_space);for(let v of P){let T=b(v.min_x),L=x(v.max_y),y=Math.max(2,(v.max_x-v.min_x+1)/h*l),w=Math.max(2,(v.max_y-v.min_y+1)/f*d);[t.fillStyle,t.strokeStyle,t.lineWidth]=Ap(v,i,a),t.fillRect(T,L,y,w),t.strokeRect(T+.5,L+.5,Math.max(1,y-1),Math.max(1,w-1))}for(let v of e.clients)v.z!==o||typeof v.x!="number"||typeof v.y!="number"||(t.fillStyle="#22c55e",t.beginPath(),t.arc(b(v.x+.5),x(v.y-.5),3.5,0,Math.PI*2),t.fill(),t.strokeStyle="#052e16",t.lineWidth=1,t.stroke());if(c&&c.z===o){let v=Math.max(3,c.width/h*l),T=Math.max(3,c.height/f*d);t.save(),t.strokeStyle="#38bdf8",t.lineWidth=2,t.setLineDash([4,3]),t.strokeRect(b(c.x)+1,x(c.y+c.height-1)+1,Math.max(2,v-2),Math.max(2,T-2)),t.restore()}t.fillStyle="rgba(226, 232, 240, 0.75)",t.font="10px ui-monospace, SFMono-Regular, monospace",t.fillText(`Z${o}${s!==void 0&&s!==`Z${o}`?` · ${s}`:""}`,6,13),!(!e.note||!e.loading&&P.length)&&(e.loading&&(t.fillStyle="rgba(15, 23, 42, 0.72)",t.fillRect(0,d/2-14,l,28)),t.fillStyle=e.loading?"#cbd5e1":"rgba(148, 163, 184, 0.75)",t.textAlign="center",t.fillText(e.note,l/2,d/2+4),t.textAlign="start")}function Ap(r,e,t){return e?.area_id===r.area_id?["rgba(56, 189, 248, 0.42)","#7dd3fc",1.5]:t?.area_id===r.area_id?r.is_ruin?["rgba(251, 191, 36, 0.45)","#fde68a",1.25]:["rgba(56, 189, 248, 0.34)","#bae6fd",1.25]:r.is_ruin?["rgba(245, 158, 11, 0.28)","rgba(251, 191, 36, 0.72)",1]:["rgba(45, 212, 191, 0.2)","rgba(45, 212, 191, 0.55)",1]}function hs(r,e,t,{maxX:n,maxY:i}){let a=r.getBoundingClientRect();if(!a.width||!a.height)return null;let o=1+(e.clientX-a.left)/a.width*n,s=i-(e.clientY-a.top)/a.height*i,c=null;for(let l of t)l.is_default_space||o<l.min_x-2||o>l.max_x+2||s<l.min_y-2||s>l.max_y+2||(!c||l.width*l.height<c.width*c.height)&&(c=l);return c}function Wl(r,e,t,n,i){let a=e.isLiveSnapshot?Math.max(1,e.liveOriginX||1):1,o=e.isLiveSnapshot?Math.max(1,e.liveOriginY||1):1,s=r.maxX>0?r.maxX:1024,c=r.maxY>0?r.maxY:1024,l=r.maxZ>0?r.maxZ:256;return{x:Math.max(1,Math.min(s,Math.round(t)+a-1)),y:Math.max(1,Math.min(c,Math.round(n)+o-1)),z:Math.max(1,Math.min(l,ea(r,e,i)))}}function ea({stationZ:r},e,t){return e.isLiveSnapshot&&typeof e.liveZ=="number"&&e.liveZ>=1?e.liveZ:r.length>0?r[Math.max(0,Math.min(r.length-1,Math.round(t)-1))]:t}function Xl(r,e,t,n){let i=r.stationZ.indexOf(t);return i>=0?i+1:t===ea(r,e,n)?n:t}function Gl(r,e,t){return e.length>0?e:Array.from({length:Math.max(1,r.maxZ)},(n,i)=>{let a=i+1,o=r.stationZ.includes(a);return{z:a,name:o?t(a):`Z${a}`,traits:o?["Station"]:[],is_station:o}})}var Ip=1500,Dp=3e3,Yl=25e3,Rp=1e4,zp=5e3,Bp=250,dn=64,na=class{constructor(e,t){this.cb=e;this.signal=t;this.frame=new Qr(t,(i,a)=>this.view.text(i,a)),t.addEventListener("abort",()=>{this.stopPolling(),this.stopBootTimer(),this.startAbort?.abort(),this.startAbort=null},{once:!0}),window.addEventListener("beforeunload",i=>{!this.attached||!this.paused||(i.preventDefault(),i.returnValue=this.view.text("leavePaused"))},{signal:t}),window.addEventListener("dmrun-studio-attach-instance",i=>{let{instanceId:a}=i.detail??{};typeof a=="string"&&a.trim()&&this.requestInstance(a.trim())},{signal:t});let n=document.documentElement.dataset.pendingLiveInstance?.trim()||Op();n&&(delete document.documentElement.dataset.pendingLiveInstance,queueMicrotask(()=>{t.aborted||this.requestInstance(n)}))}cb;signal;frame;view;phase="idle";mode="";paused=!0;tick=0;url="";error="";logs=[];busy=!1;stopping=!1;gameOpen=!1;instanceId="";instanceName="";instances=[];wantedInstance="";address="http://127.0.0.1:8380";space={maxX:255,maxY:255,maxZ:1,stationZ:[]};currentMap=null;levels=[];snapshots=[];snapshot="";nextSnapshot=1;clients=[];player="";playersOpen=!1;tile=null;atoms=[];objectId=null;object=null;tileLoading=!1;objectLoading=!1;tileError="";asked=!1;pendingInstance="";clientsInFlight=!1;clientsAskedAt=0;pollTimer=0;pollInFlight=!1;bootTimer=0;bootStartedAt=0;elapsed=0;startAbort=null;operation=0;get active(){return this.phase==="booting"||this.phase==="ready"}get ready(){return this.phase==="ready"}get attached(){return this.phase==="ready"&&this.mode==="attached"}get gameShown(){return this.gameOpen&&this.phase==="ready"&&!!this.url}get mapFiles(){return this.currentMap?.map_files?.filter(e=>!!e?.trim())??[]}get zLevels(){return Gl(this.space,this.levels,e=>this.view.text("station",{z:e}))}get bootSeconds(){let e=this.bootStartedAt>0?Math.max(this.elapsed,Date.now()-this.bootStartedAt):this.elapsed;return Math.max(0,Math.floor(e/1e3))}get selectedClient(){return this.clients.find(({ckey:e})=>e===this.player)??null}get canControl(){return!this.busy&&!!this.url&&(!!this.player||this.mode==="managed"&&this.clients.length<=1)}look(){this.asked&&this.phase!=="idle"||X.demo||(this.asked=!0,this.fetchStatus(!0))}requestInstance(e){let t=e.trim();if(!(!t||this.signal.aborted)&&(document.documentElement.dataset.pendingLiveInstance===t&&delete document.documentElement.dataset.pendingLiveInstance,this.wantedInstance=t,this.view.open(),!X.demo)){if(this.phase==="ready"&&this.instanceId===t){this.pendingInstance="";return}if(!this.asked){this.pendingInstance=t,this.asked=!0,this.fetchStatus(!0);return}if(this.pollInFlight){this.pendingInstance=t;return}this.pendingInstance="",this.attachInstance(t)}}startManaged(){let e=this.cb.getDoc(),t=this.cb.getIndex()?.dme;return this.begin({...t?{dme:t}:{},...e.path?{map_path:e.path}:{},start_paused:!0},{state:"booting"},"started","startTimeout")}async attachInstance(e){if(this.busy||this.stopping||this.refusesDemo())return;let t=(e??this.wantedInstance??this.instances[0]?.id??"").trim();if(!t)return Z(this.view.text("addressMissing"),!0);await this.begin({instance_id:t},{state:"ready"},"attached","attachTimeout")}async attachAddress(e,t){if(this.busy||this.stopping||this.refusesDemo())return;let n=e.trim(),i=t.trim();if(!n)return Z(this.view.text("addressMissing"),!0);await this.begin({target_url:n,...i?{admin_token:i}:{}},{state:"ready",http_url:n},"attached","attachTimeout")}refusesDemo(){return X.demo&&Z(this.view.text("demo"),!0),!!X.demo}async begin(e,t,n,i){if(this.busy||this.stopping||this.refusesDemo())return;let a=++this.operation,o=this.timedSignal(Yl);this.startAbort=o.controller,this.busy=!0,this.error="",this.logs=[],this.bootStartedAt=Date.now(),this.elapsed=0,this.phase="booting",this.startBootTimer(),this.view.drawControls(),this.cb.onStateChanged();try{let s=await X.request("atelier/live/start",{method:"POST",body:e,signal:o.controller.signal});if(this.signal.aborted||a!==this.operation)return;this.applyStatus(s??t),this.active&&(this.startPolling(),Z(this.view.text(n)))}catch(s){if(this.signal.aborted||a!==this.operation)return;this.phase="error",this.error=o.isTimedOut()?this.view.text(i,{n:Math.round(Yl/1e3)}):s.message||this.view.text("startFailed"),this.stopPolling(),this.stopBootTimer(),Z(this.error,!0)}finally{o.cleanup(),this.startAbort===o.controller&&(this.startAbort=null),a===this.operation&&(this.busy=!1,this.view.drawControls(),this.view.drawObjects(),this.cb.onStateChanged())}}dismissError(){this.phase="idle",this.error="",this.view.drawControls(),this.cb.onStateChanged()}async stop(){if(this.stopping)return;this.operation++,this.stopping=!0,this.stopPolling(),this.stopBootTimer(),this.startAbort?.abort(),this.startAbort=null,this.busy=!0,this.view.drawControls();let e=this.timedSignal(Rp),{signal:t}=e.controller;try{if(!X.demo){if(this.attached&&this.paused)try{await X.request("atelier/live/resume",{method:"POST",body:{},signal:t}),this.paused=!1,Z(this.view.text("resumedBeforeDetach"))}catch{}await X.request("atelier/live/stop",{method:"POST",body:{},signal:t})}}catch(n){e.isTimedOut()||this.fail(n)}finally{e.cleanup(),this.stopping=this.busy=!1,this.reset(),this.view.drawControls(),this.view.drawObjects(),this.cb.onStateChanged(),Z(this.view.text("stopped"))}}reset(){this.phase="idle",this.paused=!0,this.tick=0,this.bootStartedAt=0,this.elapsed=0,this.url="",this.frame.clear(),this.logs=[],this.space.stationZ=[],this.currentMap=null,this.levels=[],this.error="",this.closeGame(),this.atoms=[],this.objectId=null,this.object=null}showGame(e){this.gameOpen=e&&this.phase==="ready"&&!!this.url,this.view.drawGame(),this.gameOpen&&this.frame.show(this.url),this.view.drawControls(),this.cb.onStateChanged()}closeGame(){this.gameOpen&&(this.gameOpen=!1,this.view.drawGame())}async fetchStatus(e=!1){if(this.pollInFlight||this.signal.aborted||X.demo)return;let t=this.operation;this.pollInFlight=!0;try{let n=await X.request("atelier/live/status",{signal:this.signal});if(this.signal.aborted||t!==this.operation)return;this.applyStatus(n??{})}catch(n){if(this.signal.aborted||t!==this.operation||e)return;let{status:i}=n;(i===404||i===501)&&this.stopPolling()}finally{this.pollInFlight=!1}}applyStatus(e){let t=(e.state??e.status??"").toLowerCase(),n={phase:this.phase,key:this.drawnKey()},i=t==="idle"||e.active===!1;Array.isArray(e.studio_instances)&&this.takeInstances(e.studio_instances),e.mode==="attached"||e.mode==="managed"?this.mode=e.mode:i&&(this.mode=""),typeof e.instance_id=="string"?this.instanceId=e.instance_id:i&&(this.instanceId=""),typeof e.instance_name=="string"?this.instanceName=e.instance_name:i&&(this.instanceName="");let a=e.boot_logs??e.logs;if(Array.isArray(a)&&(this.logs=a.slice(-200)),t==="exited"){let{exit_code:l}=e;this.end("error",e.error||(l!=null?this.view.text("exited",{code:l}):this.view.text("startFailed")))}else t==="error"||t==="failed"||e.error?this.end("error",e.error||this.view.text("startFailed")):t==="starting"||t==="booting"||t==="compiling"?(this.phase="booting",this.error="",typeof e.elapsed_ms=="number"&&Number.isFinite(e.elapsed_ms)&&e.elapsed_ms>=0?(this.elapsed=e.elapsed_ms,this.bootStartedAt=Date.now()-e.elapsed_ms):this.bootStartedAt||(this.bootStartedAt=Date.now()),this.startPolling(),this.startBootTimer()):t==="ready"||t==="paused"||t==="running"||e.active===!0?(this.phase="ready",this.error="",this.stopBootTimer(),this.bootStartedAt=0,this.elapsed=0,this.startPolling()):this.end("idle","");typeof e.paused=="boolean"?this.paused=e.paused:t==="paused"?this.paused=!0:(t==="running"||e.running===!0)&&(this.paused=!1),this.takeTick(e);let o=this.instances.find(({id:l,base_url:d})=>this.instanceId&&l===this.instanceId||e.http_url&&d&&Jl(d)===Jl(e.http_url)),s=us(e,o);s?this.url=s:this.phase==="idle"&&(this.url="",this.frame.clear());let c=e.snapshots??e.checkpoints;if(Array.isArray(c)&&(this.snapshots=c,c.length>0&&!c.includes(this.snapshot)&&(this.snapshot=c[c.length-1])),this.takeWorld(e),this.gameOpen&&this.phase==="ready"&&this.url&&this.frame.show(this.url),(this.phase==="idle"||this.phase==="error")&&(this.clients=[],this.player="",this.playersOpen=!1),n.phase!=="ready"&&this.phase==="ready"){let l=this.cb.getSelectedTile();l&&this.inspectTile(l.x,l.y),this.refreshClients(!0)}this.view.drawControls(n.phase!==this.phase||n.key!==this.drawnKey()),n.phase!==this.phase&&(this.view.drawObjects(),this.cb.onStateChanged()),this.attachPending()}drawnKey(){return[this.url,this.currentMap?.name??"",this.levels.length,this.space.maxZ,...this.instances.map(({id:e,name:t})=>`${e}:${t}`)].join("|")}takeInstances(e){this.instances=e.filter(t=>!!t?.id),this.instances.length&&(this.instances.some(({id:t})=>t===this.wantedInstance)||(this.wantedInstance=this.instances[0].id),this.address==="http://127.0.0.1:8380"&&(this.address=this.instances[0].base_url||this.address))}takeTick(e){let t=e.tick??e.ticks??e.tick_count;typeof t=="number"&&Number.isFinite(t)&&(this.tick=t)}takeWorld(e){let{space:t}=this,n=this.phase==="idle";Array.isArray(e.station_z_levels)?t.stationZ=e.station_z_levels.map(Number).filter(i=>Number.isFinite(i)&&i>=1):n&&(t.stationZ=[]),t.maxX=ta(e.maxx??e.world_maxx)??t.maxX,t.maxY=ta(e.maxy??e.world_maxy)??t.maxY,t.maxZ=ta(e.maxz??e.world_maxz)??t.maxZ,e.current_map&&typeof e.current_map=="object"?this.currentMap=e.current_map:n&&(this.currentMap=null),Array.isArray(e.z_levels)&&e.z_levels.length>0?this.levels=e.z_levels.filter(i=>i&&ta(i.z)).map(i=>({z:Math.floor(i.z),name:String(i.name||`Z${i.z}`),traits:Array.isArray(i.traits)?i.traits.map(String):[],is_station:!!i.is_station})):n&&(this.levels=[])}end(e,t){this.phase=e,this.error=t,this.stopPolling(),this.stopBootTimer(),this.bootStartedAt=0,this.elapsed=0,this.closeGame()}attachPending(){if(!this.pendingInstance||X.demo||this.signal.aborted)return;let e=this.pendingInstance;this.pendingInstance="",!(this.phase==="ready"&&this.instanceId===e)&&(this.wantedInstance=e,this.attachInstance(e))}startPolling(){this.pollTimer||this.signal.aborted||(this.pollTimer=window.setInterval(()=>{if(this.signal.aborted||!this.active)return this.stopPolling();this.fetchStatus(!1),this.phase==="ready"&&Date.now()-this.clientsAskedAt>=Dp&&this.refreshClients(!1)},Ip))}stopPolling(){clearInterval(this.pollTimer),this.pollTimer=0}startBootTimer(){this.bootTimer||this.signal.aborted||(this.bootTimer=window.setInterval(()=>{if(this.signal.aborted||this.phase!=="booting")return this.stopBootTimer();this.view.drawBoot()},1e3))}stopBootTimer(){clearInterval(this.bootTimer),this.bootTimer=0}timedSignal(e){let t=new AbortController,n=!1,i=()=>t.abort();this.signal.aborted?t.abort():this.signal.addEventListener("abort",i,{once:!0});let a=window.setTimeout(()=>{n=!0,t.abort()},e);return{controller:t,isTimedOut:()=>n,cleanup:()=>{clearTimeout(a),this.signal.removeEventListener("abort",i)}}}async togglePause(){let e=!this.paused;e&&!await this.mayPause({do:"pause"})||await this.post(e?"pause":"resume")&&(this.paused=e,this.view.drawControls())}async step(e){!await this.mayPause({do:"step",ticks:e})||!await this.post("step",{ticks:e})||(this.paused=!0,await this.fetchStatus(!0),this.inspectAgain())}async mayPause(e){return!this.attached||this.paused||this.view.ask(e)}async saveCheckpoint(e){let t=e.trim()||`pre-test-${this.nextSnapshot++}`;return await this.post("snapshot/save",{name:t},this.view.text("checkpointSaved",{name:t}))?(this.snapshots.includes(t)||(this.snapshots=[...this.snapshots,t]),this.snapshot=t,!0):!1}async rewind(e=this.snapshot||this.snapshots[this.snapshots.length-1]){if(!e)return Z(this.view.text("noCheckpoint"),!0);await this.post("snapshot/restore",{name:e},this.view.text("rewound",{name:e}))&&(this.paused=!0,await this.fetchStatus(!0),this.inspectAgain())}async push(){let e=this.editsToPush();if(e.length===0)return Z(this.view.text("nothingToPush"));let t=e.map(n=>({...n,...this.toLive(n.x,n.y,n.z),...n.repeat&&{repeat:n.repeat.map(([i,a,o])=>{let s=this.toLive(i,a,o);return[s.x,s.y,s.z]})}}));await this.post("patch",{edits:t},this.view.text("pushed",{n:t.length}))&&this.inspectAgain()}editsToPush(){let e=this.cb.getDoc(),t=e.buildDiffEdits(!1);if(t.length>0)return t;let n=this.cb.getSelectedTile(),i=this.cb.getSelectionRect()??(n&&{...n,width:1,height:1});if(!i)return[];for(let a=0;a<Math.min(dn,i.height);a++)for(let o=0;o<Math.min(dn,i.width);o++){let s=i.x+o,c=i.y+a,l=e.getStack(s,c);l&&t.push({x:s,y:c,z:e.z,stack:l.map(he)})}return t}async post(e,t={},n){if(this.busy||this.signal.aborted)return!1;this.busy=!0,this.view.drawControls();try{let i=await X.request("atelier/live/"+e,{method:"POST",body:t,signal:this.signal});return this.signal.aborted?!1:(i&&typeof i=="object"&&(typeof i.paused=="boolean"&&(this.paused=i.paused),this.takeTick(i),Array.isArray(i.snapshots)&&(this.snapshots=i.snapshots)),n&&Z(n),!0)}catch(i){return this.fail(i),!1}finally{this.busy=!1,this.view.drawControls()}}async openServerMap(){let[e]=this.mapFiles;if(!e||!this.cb.onOpenWorkspaceMap)return Z(this.view.text("noMapReported"),!0);try{await this.cb.onOpenWorkspaceMap(e)}catch(t){this.fail(t)}}async areas(e){let t=await X.request("atelier/live/areas",{query:{z:e},signal:this.signal});return Array.isArray(t?.areas)?t.areas:[]}async capture(e){let t=Math.max(1,this.space.maxX),n=Math.max(1,this.space.maxY),i=Math.max(1,Math.min(t,Math.round(e.x))),a=Math.max(1,Math.min(n,Math.round(e.y))),o=Math.max(1,Math.min(t-i+1,Math.round(e.width))),s=Math.max(1,Math.min(n-a+1,Math.round(e.height))),c=new Array(o*s).fill(null),l=[];for(let h=0;h<s;h+=dn)for(let f=0;f<o;f+=dn)l.push({x:i+f,y:a+h,width:Math.min(dn,o-f),height:Math.min(dn,s-h)});let d=0;for(let[h,f]of l.entries()){if(this.signal.aborted||e.signal.aborted)throw new Error(this.view.text("cancel"));e.onProgress(h,l.length);let b=await X.request("atelier/live/capture",{method:"POST",body:{x:f.x,y:f.y,z:e.z,width:f.width,height:f.height,...e.stripRuntimeNoise&&{strip_runtime_noise:!0}},signal:e.signal}),x=Array.isArray(b?.tiles)?b.tiles:Array.isArray(b?.edits)?b.edits:[];for(let k of x){if(!k||Array.isArray(k)||typeof k!="object"||!("stack"in k))continue;let{x:P,y:v,stack:T}=k,L=Math.round(Number(P))-i,y=Math.round(Number(v))-a;if(!(L>=0&&L<o&&y>=0&&y<s))continue;let w=(Array.isArray(T)?T:[]).map(jl).filter(C=>C!==null);w.length&&(c[y*o+L]=w,d++)}e.onProgress(h+1,l.length)}return{tiles:c,captured:d}}toLive(e,t,n){return Wl(this.space,this.cb.getDoc(),e,t,n)}toLiveZ(e){return ea(this.space,this.cb.getDoc(),e)}toMapZ(e,t){return Xl(this.space,this.cb.getDoc(),e,t)}async refreshClients(e=!1){if(!(this.phase!=="ready"||X.demo||this.signal.aborted||this.clientsInFlight&&!e)){this.clientsInFlight=!0,this.clientsAskedAt=Date.now();try{let t=await X.request("atelier/live/clients",{signal:this.signal});if(this.signal.aborted||this.phase!=="ready")return;let n=Kl(this.clients);this.clients=Array.isArray(t?.clients)?t.clients:[],this.selectedClient||(this.player=this.mode==="managed"&&this.clients.length===1?this.clients[0].ckey:""),this.view.drawPlayers(n!==Kl(this.clients))}catch{}finally{this.clientsInFlight=!1}}}locate(){let e=this.selectedClient;if(!e)return Z(this.view.text("pickToLocate"),!0);let t=e.key||e.ckey,{x:n,y:i,z:a}=e;if(typeof n!="number"||typeof i!="number"||typeof a!="number")return Z(this.view.text("notOnTile",{who:t}),!0);let o=this.cb.getDoc(),s=o.isLiveSnapshot?Math.max(1,o.liveOriginX||1):1,c=o.isLiveSnapshot?Math.max(1,o.liveOriginY||1):1;if(o.isLiveSnapshot){let b=s+o.width-1,x=c+o.height-1,k=o.liveZ??1;if(a!==k||n<s||n>b||i<c||i>x)return Z(this.view.text("outsideSnapshot",{who:t,x:n,y:i,z:a,x1:s,x2:b,y1:c,y2:x,liveZ:k}),!0)}let l=o.zLevels.length>0?Math.max(...o.zLevels):1,d=o.isLiveSnapshot?1:Math.max(1,Math.min(l,this.toMapZ(a,o.z))),h=Math.max(1,Math.min(o.width,Math.round(n)-s+1)),f=Math.max(1,Math.min(o.height,Math.round(i)-c+1));this.cb.onJumpToTile?.(h,f,d),this.inspectTile(h,f,d),Z(this.view.text("located",{who:t,x:n,y:i,z:a}))}control(e){let t=this.controlTarget(),n=!this.cb.getDoc().isLiveSnapshot&&this.space.stationZ.length===0;return this.invoke({action:e,...t,...n?{relative_z:!0}:{},resume:e!=="teleport"},this.view.text(e),i=>this.view.text(`${e}Done`,{path:i.mob_path||"/mob",x:i.x??t.x,y:i.y??t.y,z:i.z??t.z}))}controlTarget(){let e=this.cb.getDoc(),{x:t,y:n,z:i}=this.targetTile();return this.toLive(Math.max(1,Math.min(e.width,Math.round(t))),Math.max(1,Math.min(e.height,Math.round(n))),i||e.z)}targetTile(){if(this.cb.getControlTargetTile)return this.cb.getControlTargetTile();let{z:e}=this.cb.getDoc(),t=this.cb.getSelectedTile();if(t&&(this.cb.isSelectedTileExplicit?.()??!0))return{...t,z:e};let n=this.cb.getViewportCaptureBounds();return{x:n.x+Math.max(0,n.width-1)/2,y:n.y+Math.max(0,n.height-1)/2,z:n.z}}async possess(e){let t=Number(e);Number.isFinite(t)&&await this.invoke({action:"possess",mob_id:t,resume:!0},this.view.text("possess"),n=>this.view.text("possessDone",{id:n.mob_id??t,path:n.mob_path||"/mob"}))}async invoke(e,t,n){if(this.busy||this.signal.aborted||this.phase!=="ready")return;let i=this.player||(this.mode==="managed"&&this.clients.length<=1?this.clients[0]?.ckey??"":void 0);if(i===void 0)return this.askForPlayer("pickPlayer");let a=i?{...e,ckey:i}:e,o=async()=>{let s=await X.request("atelier/live/control",{method:"POST",body:a,signal:this.signal})??{};this.signal.aborted||(typeof s.paused=="boolean"&&(this.paused=s.paused),Z(n(s)),this.frame.focus(()=>this.gameOpen),this.inspectAgain(),this.refreshClients(!0))};this.frame.loadedUrl&&!this.gameOpen&&this.url&&this.showGame(!0),this.busy=!0,this.view.drawControls(),this.view.drawObjects();try{await o()}catch(s){if(this.signal.aborted)return;Ul(s,400,"target_client_required")?this.askForPlayer("manyPlayers"):Ul(s,409,"no_connected_client")&&this.mode==="managed"?await this.controlOnceConnected(o,t):this.fail(s)}finally{this.busy=!1,this.view.drawControls(),this.view.drawObjects()}}askForPlayer(e){this.playersOpen=!0,this.refreshClients(!0),this.view.askForPlayer(),Z(this.view.text(e),!0)}async controlOnceConnected(e,t){let n=Nn()&&!!this.url;n?this.openNativeWindow():(this.url&&!this.gameOpen&&this.showGame(!0),Z(this.view.text("waitingForClient")));let i=await this.clientConnected(n?12e3:zp);if(!this.signal.aborted){if(!i)return Z(this.view.text("noClientYet",{action:t}),!0);try{await e()}catch(a){this.fail(a)}}}async clientConnected(e){let t=Date.now()+e;for(;!this.signal.aborted&&Date.now()<t;){try{let n=await X.request("atelier/live/clients",{signal:this.signal});if(Array.isArray(n?.clients)&&n.clients.length>0)return!0}catch{}await new Promise(n=>{let i=window.setTimeout(n,Bp);this.signal.addEventListener("abort",()=>{clearTimeout(i),n()},{once:!0})})}return!1}openNativeWindow(){if(!this.url||!Nn())return;if(Fn(this.url))return Z(this.view.text("nativeNoAddress"),!0);let e=ui();window.parent.postMessage({type:"dmrun:open-native-game",url:this.url,title:this.instanceName||"DMRun Live Mapping",...e?{}:{playerName:"Mapper"}},window.location.origin),Z(this.view.text("nativeOpened",{name:e?this.instanceName||this.url:"Mapper"}))}selectTile(e){if(!e)return;let{z:t}=this.cb.getDoc(),n=this.tile?.x!==e.x||this.tile.y!==e.y||this.tile.z!==t;this.tile={x:e.x,y:e.y,z:t},n&&(this.phase==="ready"?this.inspectTile(e.x,e.y,t):this.view.drawObjects())}inspectAgain(){this.tile&&this.inspectTile(this.tile.x,this.tile.y,this.tile.z)}async inspectTile(e,t,n=this.cb.getDoc().z){if(this.tile={x:e,y:t,z:n},this.phase!=="ready")return this.view.drawObjects();this.tileLoading=!0,this.tileError="",this.view.drawObjects();try{let i=await X.request("atelier/live/vv/tile",{query:{...this.toLive(e,t,n)},signal:this.signal});if(this.signal.aborted||this.tile?.x!==e||this.tile.y!==t||this.tile.z!==n)return;this.atoms=$l(i);let o=this.objectId&&this.atoms.some(({id:s})=>String(s)===this.objectId)?this.objectId:this.atoms.length?String(this.atoms[0].id):null;this.objectId=o,o?this.inspectObject(o):this.object=null}catch(i){if(this.signal.aborted)return;this.tileError=i.message||this.view.text("error"),this.atoms=[],this.objectId=null,this.object=null}finally{this.tileLoading=!1,this.view.drawObjects()}}async inspectObject(e){let t=this.objectId=String(e);if(this.phase==="ready"){this.objectLoading=!0,this.view.drawObjects();try{let n=await X.request("atelier/live/vv/obj",{query:{id:t},signal:this.signal});if(this.signal.aborted||this.objectId!==t)return;this.object=Nl(n)}catch(n){this.fail(n)}finally{this.objectLoading=!1,this.view.drawObjects()}}}async setVariable(e,t,n){let i=t.trim();if(i)try{if(await X.request("atelier/live/vv/set",{method:"POST",body:{id:ql(e),var:i,value:n},signal:this.signal}),this.signal.aborted)return;Z(this.view.text("varSet",{name:i,value:n})),await this.inspectObject(e)}catch(a){this.fail(a)}}async spawnBrush(){if(!this.tile)return;let{path:e,vars:t}=this.cb.getActiveBrush(),{x:n,y:i,z:a}=this.tile;try{if(await X.request("atelier/live/vv/spawn",{method:"POST",body:{path:e,...this.toLive(n,i,a),...t.length?{vars:t}:{}},signal:this.signal}),this.signal.aborted)return;Z(this.view.text("spawned",{path:e})),await this.inspectTile(this.tile.x,this.tile.y,this.tile.z)}catch(o){this.fail(o)}}async deleteObject(e){try{if(await X.request("atelier/live/vv/delete",{method:"POST",body:{id:ql(e)},signal:this.signal}),this.signal.aborted)return;this.objectId===String(e)&&(this.objectId=null,this.object=null),Z(this.view.text("deleted",{id:e})),this.tile&&await this.inspectTile(this.tile.x,this.tile.y,this.tile.z)}catch(t){this.fail(t)}}fail(e){this.signal.aborted||Z(e.message||this.view.text("error"),!0)}};function Op(){try{return new URLSearchParams(window.location.search).get("instance")?.trim()||""}catch{return""}}function Ul(r,e,t){return!r||typeof r!="object"?!1:r.status===e&&(r instanceof Error?r.message:String(r)).includes(t)}function Kl(r){return r.map(e=>`${e.ckey}:${e.mob_id??""}:${e.x??""},${e.y??""},${e.z??""}`).join("|")}function ta(r){return typeof r=="number"&&Number.isFinite(r)&&r>=1?Math.floor(r):void 0}function ql(r){return typeof r=="string"&&/^\d+$/.test(r)?Number(r):r}var Jl=r=>r.replace(/\/+$/,"").toLowerCase();function ec(r,e="ruin_area"){if(r.busy||r.signal.aborted||r.phase!=="ready")return;r.refreshClients(!1);let{space:t}=r,n=r.cb.getDoc(),i=r.zLevels,a=(K,ae)=>r.view.text(K,ae),o=Vp(r),s={x1:o.x,x2:o.x+o.width-1,y1:o.y,y2:o.y+o.height-1},c=r.toLiveZ(n.z),l=i.some(K=>K.z===c)?c:i[0]?.z??1,d=e,h="virtual",f=!1,b=64,x=2,k=null,P=null,v=[],T=!1,L="",y="",w=null,C={w:t.maxX,h:t.maxY,n:t.maxZ},M=p("div","wb-pull-banner",p("span","wb-pull-banner-title",r.currentMap?.name?a("pullFromMap",{name:r.currentMap.name,...C}):a("pullFromServer",{name:r.instanceName||r.instanceId||"Live",...C})),...r.currentMap?.map_path?[p("span","mono muted wb-pull-banner-path",r.currentMap.map_path)]:[]),_=p("canvas","wb-pull-preview-canvas");_.width=_.height=256;let E=p("div","wb-pull-preview-caption mono muted",a("pullPreviewHint")),H=It(i.map(K=>[String(K.z),`Z${K.z} · ${K.name}${K.traits?.length?` [${K.traits.slice(0,3).join(", ")}]`:""}`]),String(l));H.className="mono";let z=It([["ruin_area",a("pullByArea")],["full_z",a("pullLevel",C)],["around_player",a("pullPlayer")],["viewport",a("pullView",s)]],d),V=It([["debug",a("pullKeepAll")],["mapping",a("pullStrip")]],"debug");V.onchange=()=>f=V.value==="mapping";let $=It([["virtual",a("pullToSnapshot")],["current",a("pullToMap")]],h);$.onchange=()=>{h=$.value==="current"?"current":"virtual",Fe()};let oe=ne("","search");oe.placeholder=a("pullFilterAreas");let ee=It([["0",a("pullPadNone")],["2",a("pullPad",{n:2})],["4",a("pullPad",{n:4})]],"2");ee.onchange=()=>{x=Number(ee.value)||0,Fe()};let J=Ki("","↻"),ue=p("div","wb-pull-area-list"),Ee=p("div","wb-pull-section",mt(oe,ee,J),ue),le=p("select","mono"),te=It([["32","32×32"],["64","64×64"],["96","96×96"]],"64");te.onchange=()=>{b=Number(te.value)||64,Fe()},le.onchange=()=>{Rt(),Fe()};let Q=p("div","wb-pull-section",mt(st(a("pullPlayerLabel"),le),st(a("pullSizeLabel"),te))),de=p("div","wb-pull-summary mono"),N=p("div","wb-pull-progress-fill"),re=p("span","mono"),pe=p("div","wb-pull-progress",p("div","wb-pull-progress-track",N),re);pe.hidden=!0;let Se=Ki("primary",a("pullStart")),Be=Ki("",a("cancel"));bt(),H.onchange=()=>{l=Number(H.value)||1,et()},z.onchange=()=>{Oe(z.value),!v.length&&!T&&!L&&et()},oe.oninput=()=>{y=oe.value,Me()},J.onclick=()=>{et()},_.onmousemove=K=>{let ae=hs(_,K,v,t);ae?.area_id!==P?.area_id&&(P=ae,be()),_.style.cursor=ae?"pointer":"default",E.textContent=ae?`${ae.is_ruin?a("pullRuinMark"):""}${ae.name} (${ae.min_x}..${ae.max_x}, ${ae.min_y}..${ae.max_y})`:a("pullPreviewHint")},_.onmouseleave=()=>{P&&(P=null,be())},_.onclick=K=>{let ae=hs(_,K,v,t);ae&&(k=ae,d!=="ruin_area"&&Oe("ruin_area"),Me(),Fe())};let Ae=At(a("pullTitle"),p("div","wb-pull-modal stack",M,mt(st(a("pullLevelLabel"),H),st(a("pullScopeLabel"),z)),p("div","wb-pull-body",p("div","wb-pull-controls stack",Ee,Q),p("div","wb-pull-preview-wrap",_,E)),mt(st(a("pullFilterLabel"),V),st(a("pullTargetLabel"),$)),de,pe,mt(Be,Se)));Ae.classList.add("wb-dialog","wb-pull-dialog"),Be.onclick=()=>{w?.abort(),Ae.close()},Ae.addEventListener("close",()=>w?.abort()),Se.onclick=gt,Oe(d),et();function Oe(K){d=z.value=K,Ee.hidden=d!=="ruin_area",Q.hidden=d!=="around_player",H.disabled=d==="around_player",(d==="full_z"||d==="ruin_area")&&(h=$.value="virtual"),d==="around_player"&&(bt(),Rt()),Fe()}function bt(){let K=le.value||r.player;if(le.replaceChildren(),!r.clients.length){le.add(new Option(a("pullNoPlayers"),""));return}for(let ae of r.clients){let $e=tc(ae)?` (${ae.x}, ${ae.y}, Z${ae.z})`:"";le.add(new Option(`${ae.key||ae.ckey}${ae.mob_name?` · ${ae.mob_name}`:""}${$e}`,ae.ckey))}le.value=r.clients.some(({ckey:ae})=>ae===K)?K:r.clients[0].ckey}function Rt(){let K=F()?.z;typeof K!="number"||K<1||(l=K,H.value=String(l))}function F(){return r.clients.find(({ckey:K})=>K===le.value)}function zt(){return Hp(t,d,{z:l,level:i.find(K=>K.z===l)?.name??`Z${l}`,view:o,area:k,pad:x,player:F(),playerSize:b})}function Fe(){let K=zt();if(!K){de.textContent=a("pullPickFirst"),Se.disabled=!0,be();return}let ae=jp(K,n),$e=$.querySelector('option[value="current"]');$e&&($e.disabled=!ae),!ae&&h==="current"&&(h=$.value="virtual");let ct=Math.ceil(K.width/dn)*Math.ceil(K.height/dn);de.textContent=a("pullSummary",{...Ql(K),z:K.z,w:K.width,h:K.height,n:ct,s:ct>1?"s":""}),Se.disabled=!!w,be()}function be(){Zl(_,{space:t,areas:v,area:k,hovered:P,clients:r.clients,z:l,level:i.find(K=>K.z===l)?.name,rect:zt(),note:T?a("pullScanning"):L?"":a("pullNoAreas"),loading:T})}function Me(){if(T)return ue.replaceChildren(Ve(a("pullScanningList")));if(L){let $e=(ct,ge)=>{let Ke=Ki("wb-mini-btn",a(ct));return Ke.onclick=()=>Oe(ge),Ke};return ue.replaceChildren(p("div","wb-pull-area-err muted",L),mt($e("pullUseLevel","full_z"),$e("pullUsePlayer","around_player")))}let K=y.trim().toLowerCase(),ae=v.filter(({name:$e,path:ct,is_default_space:ge})=>K?$e.toLowerCase().includes(K)||ct.toLowerCase().includes(K):!ge);if(!ae.length)return ue.replaceChildren(Ve(a(K?"pullNoMatch":"pullNoAreasList")));ue.replaceChildren(...ae.slice(0,160).map(G))}function G(K){let ae=Ki(`wb-pull-area-item ${k?.area_id===K.area_id?"is-selected":""}`,p("div","wb-pull-area-top",K.is_ruin?p("span","wb-pull-ruin-tag",a("pullRuin")):null,p("strong","",K.name),p("span","wb-pull-area-dim mono",`${K.width}×${K.height} · ${a("pullTiles",{n:K.tile_count})}`)),p("div","wb-pull-area-sub mono muted",`${K.path}  (${K.min_x}..${K.max_x}, ${K.min_y}..${K.max_y})`));return ae.onclick=()=>{k=K,Me(),Fe()},ae}async function et(){T=!0,L="",v=[],k=null,Me(),Fe();try{if(v=await r.areas(l),r.signal.aborted)return;k=v.find(K=>!K.is_default_space)??v[0]??null}catch(K){if(r.signal.aborted)return;let{status:ae,message:$e}=K;L=ae===404||ae===405||/POST required/i.test($e??"")?a("pullOldServer"):$e||a("error")}finally{T=!1,Me(),Fe()}}async function gt(){let K=zt();if(!K||w)return;let ae=w=new AbortController;r.busy=!0,Se.disabled=!0,pe.hidden=!1,N.style.width="0%",re.textContent=a("pullStarting"),r.view.drawControls();try{let{tiles:$e,captured:ct}=await r.capture({...K,stripRuntimeNoise:f,signal:ae.signal,onProgress(ge,Ke){let dt=Ke>0?Math.round(ge/Ke*100):100;N.style.width=`${dt}%`,re.textContent=a("pullProgress",{done:ge,total:Ke,pct:dt})}});if(r.signal.aborted||ae.signal.aborted)return;if(h==="virtual"&&r.cb.onAdoptVirtualDoc)await r.cb.onAdoptVirtualDoc($p(K,$e,i.find(ge=>ge.z===K.z)?.name)),Z(a("pulledSnapshot",{z:K.z,w:K.width,h:K.height,n:ct}));else{let ge=Np(n,K,$e,r.toMapZ(K.z,n.z));ge>0&&r.cb.onDocMutated(),Z(a("pulledTiles",{n:ge,...Ql(K),z:K.z}))}Ae.close()}catch($e){ae.signal.aborted||r.fail($e)}finally{r.busy=!1,w=null,pe.hidden=!0,Se.disabled=!1,r.view.drawControls()}}}function Vp(r){let e=r.cb.getViewportCaptureBounds(),{x:t,y:n}=r.toLive(e.x,e.y,e.z||r.cb.getDoc().z);return{x:t,y:n,width:Math.max(1,Math.min(r.space.maxX-t+1,Math.round(e.width))),height:Math.max(1,Math.min(r.space.maxY-n+1,Math.round(e.height)))}}function Hp({maxX:r,maxY:e},t,{z:n,level:i,view:a,area:o,pad:s,player:c,playerSize:l}){if(t==="full_z")return{x:1,y:1,z:n,width:r,height:e,label:`Live-Z${n}-${i}`};if(t==="ruin_area"){if(!o)return null;let d=Math.max(1,o.min_x-s),h=Math.max(1,o.min_y-s),f=Math.min(r,o.max_x+s),b=Math.min(e,o.max_y+s);return{x:d,y:h,z:n,width:Math.max(1,f-d+1),height:Math.max(1,b-h+1),label:`Live-Z${n}-${o.name}`}}if(t==="around_player"){if(!c||!tc(c))return null;let d=Math.floor(l/2),h=Math.max(1,Math.min(r-l+1,Math.round(c.x)-d)),f=Math.max(1,Math.min(e-l+1,Math.round(c.y)-d));return{x:h,y:f,z:c.z,width:Math.max(1,Math.min(l,r-h+1)),height:Math.max(1,Math.min(l,e-f+1)),label:`Live-Z${c.z}-${c.key||c.ckey}`}}return{...a,z:n,label:`Live-Z${n}-Region`}}function tc(r){return typeof r.x=="number"&&typeof r.y=="number"&&typeof r.z=="number"}function jp(r,e){return!e.isLiveSnapshot&&r.x+r.width-1<=e.width&&r.y+r.height-1<=e.height}function $p(r,e,t){return lt.createLiveSnapshot({width:r.width,height:r.height,liveZ:r.z,liveOriginX:r.x,liveOriginY:r.y,title:`${r.label} (${r.x},${r.y} Z${r.z})`,zLabel:t===void 0?`Live Z${r.z}`:`Z${r.z} · ${t}`,tiles:e})}function Np(r,e,t,n){let i=0;r.beginBatch("live_capture");try{if(!r.hasZLoaded(n))return 0;for(let[a,o]of t.entries())o&&r.setTileStack(e.x+a%e.width,e.y+Math.floor(a/e.width),o,n)&&i++}finally{r.commitBatch()}return i}function Ql({x:r,y:e,width:t,height:n}){return{x1:r,x2:r+t-1,y1:e,y2:e+n-1}}function Ki(r,...e){let t=p("button",r,...e);return t.type="button",t}var ia=class{constructor(e,t){this.live=e;this.signal=t;e.view=this,this.barEl=p("div","wb-live-bar"),this.barEl.hidden=!0;let{frame:n}=e;n.tabLink.title=g("liveOpenTab"),n.frame.setAttribute("title",g("liveWebGpuView"));let i=p("button","wb-icon-mini","↻");i.type="button",i.title=g("liveReloadView"),i.onclick=()=>n.reload(()=>e.gameOpen);let a=p("button","wb-icon-mini","×");a.type="button",a.title=g("liveSplitClose"),a.onclick=()=>e.showGame(!1);let o=p("div","wb-live-split-head",p("span","wb-live-split-title",g("liveWebGpuView")),n.address,p("div","wb-live-split-acts",i,n.tabLink,a));this.splitPaneEl=p("section","wb-live-split",o,n.notice,n.frame),this.splitPaneEl.hidden=!0,this.splitResizerEl=p("div","wb2-resizer wb-live-split-resizer"),this.splitResizerEl.hidden=!0,this.wireSplitResizer(),this.vvPanelEl=p("div","wb-vv-panel",this.headEl,this.atomsEl,this.varsEl),this.drawControls(),this.drawObjects()}live;signal;barEl;splitPaneEl;splitResizerEl;vvPanelEl;text=Fl;barOpen=!1;logsExpanded=!1;attachToken="";checkpointName="";varFilter="";renderedPhase=null;statusPillEl=null;pushBtnEl=null;bootPillEl=null;bootTailEl=null;bootLogsEl=null;headEl=p("div","wb-insp-head wb-vv-head");atomsEl=p("div","wb-vv-atoms-sec");varsEl=p("div","wb-vv-vars-sec");get isOpen(){return this.barOpen}toggleBar(){this.barOpen=!this.barOpen,this.barEl.hidden=!this.barOpen,this.barOpen&&this.live.look(),this.drawControls(),this.live.cb.onStateChanged()}openBar(){this.barOpen||this.toggleBar()}open(){this.barOpen||(this.barOpen=!0,this.barEl.hidden=!1,this.drawControls(),this.live.cb.onStateChanged())}refreshLocale(){this.drawControls(),this.drawObjects()}documentChanged(){this.barOpen&&this.live.ready&&this.drawControls()}drawBoot(){this.bootPillEl&&(this.bootPillEl.textContent=this.bootText())}bootText(){return`${g("liveBooting")} (${this.live.bootSeconds}s)`}drawGame(){this.splitPaneEl.hidden=this.splitResizerEl.hidden=!this.live.gameOpen}drawPlayers(e){!e&&!this.live.playersOpen||(this.drawControls(!1),this.drawObjects())}askForPlayer(){this.drawControls()}launch(){return this.logsExpanded=!0,this.live.startManaged()}async saveCheckpoint(){await this.live.saveCheckpoint(this.checkpointName)&&(this.checkpointName="",this.drawControls())}ask(e){let{live:t}=this,n=t.instanceName||t.instanceId||t.url||me("在线服务器","Live Server"),i=t.clients.length,a=e.do==="step"?me(`单步推进 (+${e.ticks} tick 并进入暂停)`,`Step (+${e.ticks} tick & pause)`):me("暂停世界仿真","Pause world simulation");return new Promise(o=>{let s=!1,c=x=>{s||(s=!0,o(x))},l=p("button","wb-live-btn",me("取消","Cancel"));l.type="button";let d=p("button","wb-live-btn danger",me("确认暂停该服务器","Confirm Pause Server"));d.type="button";let h=p("p","",me(`即将对当前挂载的在线服务器「${n}」执行「${a}」。暂停后整个世界的 tick 会立即冻结，所有在线玩家（当前已知 ${i} 人）会停止响应，新玩家也无法进服，直到您手动点击「继续」恢复！`,`You are about to run "${a}" on attached live server "${n}". Pausing immediately freezes all world ticks (${i} connected clients) and blocks new player logins until you click Resume!`)),f=Ve(me("如果只是想推送地图修改、查看变量或拉取区块，无需暂停服务器，直接操作即可。","Tip: Pushing map patches, inspecting variables (VV), or pulling tiles does NOT require pausing the server.")),b=At(me("⚠ 确认暂停在线服务器？","⚠ Pause Attached Live Server?"),p("div","stack",h,f,mt(l,d)));b.classList.add("wb-dialog"),l.onclick=()=>{c(!1),b.close()},d.onclick=()=>{c(!0),b.close()},b.addEventListener("close",()=>c(!1),{once:!0})})}drawControls(e=!0){let{live:t}=this;if(!e&&this.renderedPhase===t.phase){let N=document.activeElement,re=N!==null&&this.barEl.contains(N)&&(N instanceof HTMLInputElement||N instanceof HTMLSelectElement);if(t.phase==="ready"&&re&&this.statusPillEl){let pe=(t.paused?g("livePausedStatus"):g("liveRunningStatus")).replace("{tick}",String(t.tick));if(this.statusPillEl.textContent=pe,this.statusPillEl.className=`wb-live-pill ${t.paused?"is-paused":"is-running"} mono`,this.pushBtnEl){let Se=t.cb.getDoc().totalChangedTiles,Be=Se>0?`${g("livePushMap")} (${Se})`:g("livePushMap");this.pushBtnEl.textContent="↑ "+Be}return}if(t.phase==="booting"&&this.bootTailEl){this.bootPillEl&&(this.bootPillEl.textContent=this.bootText()),this.bootTailEl.textContent=t.logs[t.logs.length-1]??"",this.bootLogsEl&&(this.bootLogsEl.textContent=t.logs.length?t.logs.join(`
`):g("liveBootingWait"),this.bootLogsEl.scrollTop=this.bootLogsEl.scrollHeight);return}}if(this.renderedPhase=t.phase,this.statusPillEl=null,this.pushBtnEl=null,this.bootPillEl=null,this.bootTailEl=null,this.bootLogsEl=null,this.barEl.dataset.phase=t.phase,t.phase==="idle"){let N=t.instances.length>0,re=[];if(N){if(t.instances.length>1){let be=p("select","wb-live-snap-sel mono");for(let Me of t.instances)be.add(new Option(Me.name||Me.id,Me.id));be.value=t.wantedInstance||t.instances[0].id,be.onchange=()=>{t.wantedInstance=be.value},re.push(be)}let F=t.instances.find(be=>be.id===t.wantedInstance)??t.instances[0],zt=t.instances.length===1&&F?.name?`${g("liveLinkStudioBtn")}: ${F.name}`:g("liveLinkStudioBtn"),Fe=p("button","wb-live-btn primary",zt);Fe.type="button",Fe.title=g("liveLinkStudioTip"),Fe.disabled=t.busy,Fe.onclick=()=>{t.attachInstance(F?.id)},re.push(Fe,p("span","wb2-sep"))}let pe=p("button",`wb-live-btn ${N?"":"primary"}`,g("liveLaunchManaged"));pe.type="button",pe.disabled=t.busy,pe.onclick=()=>{this.launch()};let Se=ne(t.address,"text");Se.className="wb-live-url-inp mono",Se.placeholder="http://127.0.0.1:8380",Se.oninput=()=>{t.address=Se.value};let Be=ne(this.attachToken,"password");Be.className="wb-live-tok-inp mono",Be.placeholder=g("liveAdminTokenOpt"),Be.oninput=()=>{this.attachToken=Be.value};let Ae=p("button","wb-live-btn",g("liveAttachBtn"));Ae.type="button",Ae.disabled=t.busy,Ae.onclick=()=>{t.attachAddress(t.address,this.attachToken)},Se.onkeydown=Be.onkeydown=F=>{F.key==="Enter"&&(F.preventDefault(),t.attachAddress(t.address,this.attachToken))};let Oe=p("button","wb-icon-mini","×");Oe.type="button",Oe.title=g("close"),Oe.onclick=()=>{this.barOpen=!1,this.barEl.hidden=!0,t.cb.onStateChanged()};let bt=t.cb.getIndex()?.dme,Rt=bt?p("span","wb-live-dme-hint mono",bt.split(/[\\/]/).at(-1)||bt):null;this.barEl.replaceChildren(p("div","wb-live-bar-row",p("span","wb-live-pill is-idle",g("liveMode")),...re,pe,Rt,p("span","wb2-sep"),p("span","wb-live-lbl",g("liveAttachLabel")),Se,Be,Ae,p("span","wb-live-spacer"),Oe));return}if(t.phase==="booting"){let N=p("button","wb-live-btn",this.logsExpanded?g("liveHideLogs"):g("liveShowLogs"));N.type="button",N.onclick=()=>{this.logsExpanded=!this.logsExpanded,this.drawControls()};let re=p("button","wb-live-btn danger",g("liveStop"));re.type="button",re.disabled=t.stopping,re.onclick=()=>{t.stop()};let pe=p("span","wb-live-pill is-booting",this.bootText()),Se=t.logs.length?t.logs.join(`
`):g("liveBootingWait"),Be=p("span","wb-live-boot-tail mono",t.logs[t.logs.length-1]??""),Ae=this.logsExpanded?p("pre","wb-live-logs mono",Se):null;this.bootPillEl=pe,this.bootTailEl=Be,this.bootLogsEl=Ae;let Oe=p("div","wb-live-bar-row",p("span","wb-live-spinner"),pe,Be,p("span","wb-live-spacer"),N,re);Ae?this.barEl.replaceChildren(Oe,Ae):this.barEl.replaceChildren(Oe),Ae&&(Ae.scrollTop=Ae.scrollHeight);return}if(t.phase==="error"){let N=p("button","wb-live-btn primary",g("liveRetry"));N.type="button",N.onclick=()=>{this.launch()};let re=p("button","wb-live-btn",g("liveBackIdle"));re.type="button",re.onclick=()=>t.dismissError();let pe=t.logs.length?p("pre","wb-live-logs mono",t.logs.slice(-30).join(`
`)):null,Se=p("div","wb-live-bar-row",p("span","wb-live-pill is-error",g("liveError")),p("span","wb-live-err-msg",t.error),p("span","wb-live-spacer"),N,re);pe?this.barEl.replaceChildren(Se,pe):this.barEl.replaceChildren(Se);return}let n=(t.paused?g("livePausedStatus"):g("liveRunningStatus")).replace("{tick}",String(t.tick)),i=p("span",`wb-live-pill ${t.paused?t.attached?"is-error":"is-paused":"is-running"} mono`,t.paused&&t.attached?me(`⚠ 在线服已暂停 · ${n}`,`⚠ LIVE SERVER PAUSED · ${n}`):n);this.statusPillEl=i;let a=p("button",`wb-live-btn ${t.paused?"primary":""}`,t.paused&&t.attached?me("立即恢复运行","Resume Live Server"):t.paused?g("liveResume"):g("livePause"));a.type="button",a.disabled=t.busy,a.onclick=()=>{t.togglePause()};let o=p("button","wb-live-btn mono","+1");o.type="button",o.title=g("liveStep1Tip"),o.disabled=t.busy,o.onclick=()=>{t.step(1)};let s=p("button","wb-live-btn mono","+10");s.type="button",s.title=g("liveStep10Tip"),s.disabled=t.busy,s.onclick=()=>{t.step(10)};let c=ne(this.checkpointName,"text");c.className="wb-live-ck-inp mono",c.placeholder=`pre-test-${t.nextSnapshot}`,c.oninput=()=>{this.checkpointName=c.value};let l=p("button","wb-live-btn",g("liveSaveCheckpoint"));l.type="button",l.disabled=t.busy,l.onclick=()=>{this.saveCheckpoint()};let d=p("select","wb-live-snap-sel mono");if(t.snapshots.length===0)d.add(new Option(g("liveNoSnapshotsOpt"),"")),d.disabled=!0;else{for(let N of t.snapshots)d.add(new Option(N,N));(!t.snapshot||!t.snapshots.includes(t.snapshot))&&(t.snapshot=t.snapshots[t.snapshots.length-1]),d.value=t.snapshot,d.onchange=()=>{t.snapshot=d.value}}let h=p("button","wb-live-btn wb-live-rewind",g("liveRewind"));h.type="button",h.disabled=t.busy||t.snapshots.length===0,h.onclick=()=>{t.rewind()};let f=t.cb.getDoc().totalChangedTiles,b=f>0?`${g("livePushMap")} (${f})`:g("livePushMap"),x=p("button",`wb-live-btn ${f>0?"primary":""}`,"↑ "+b);x.type="button",x.title=g("livePushTip"),x.disabled=t.busy,x.onclick=()=>{t.push()},this.pushBtnEl=x;let k=p("button","wb-live-btn","↓ "+g("liveCaptureMap"));k.type="button",k.title=g("liveCaptureTip"),k.disabled=t.busy,k.onclick=()=>{ec(t)};let P=t.clients.length>0?` (${t.clients.length})`:"",v=p("button","wb-live-btn",me(`角色工具${P}`,`Actor Tools${P}`)+(t.playersOpen?" ▴":" ▾"));v.type="button",v.setAttribute("aria-pressed",String(t.playersOpen)),v.title=me("按指定玩家执行定位、传送、观察者切换或生成测试角色（不会误操作其他在线玩家）","Locate, teleport, switch ghost, or spawn a test character for an explicitly selected player"),v.onclick=()=>{t.playersOpen=!t.playersOpen,t.playersOpen&&t.refreshClients(!0),this.drawControls(!0),t.cb.onStateChanged()};let T=Fn(t.url),L=Nn()?p("button","wb-live-btn wb-live-ctrl-native",me("原生窗口","Native Window")):null;L&&(L.type="button",L.title=T?me("当前远程实例仅绑定回环地址 127.0.0.1，未配置公开 URL（请在服主台设置 public_url）","Remote target is bound to loopback without a public_url (configure public_url in Operator)"):me("在独立原生 wgpu 客户端窗口中运行实时映射测试","Open Live Mapping in native wgpu client window"),L.disabled=!t.url||T,L.onclick=()=>t.openNativeWindow());let y=p("button","wb-live-btn",g("liveSplitToggle"));y.type="button",y.setAttribute("aria-pressed",String(t.gameOpen)),y.disabled=!t.url,y.onclick=()=>t.showGame(!t.gameOpen);let w=p("a","wb-live-btn wb-live-link","↗ "+g("liveOpenTab"));t.url&&!T?(w.href=Ui(t.url),ps(w)):(w.setAttribute("aria-disabled","true"),T&&(w.title=me("当前实例仅绑定回环地址 127.0.0.1，未配置公开 URL（请在服主台设置 public_url）","Target is bound to loopback without a public_url (configure public_url in Operator)")));let C=p("button","wb-live-btn",g("liveVvBtn"));C.type="button",C.onclick=()=>{t.cb.onRequestVvFocus();let N=t.cb.getSelectedTile();N&&t.inspectTile(N.x,N.y,t.cb.getDoc().z)};let M=p("button","wb-live-btn danger",t.mode==="attached"?g("liveDetach"):g("liveStop"));M.type="button",M.disabled=t.busy,M.onclick=()=>{t.stop()};let _=t.instanceName?p("span","wb-live-dme-hint mono",t.instanceName):null,E=t.currentMap?.map_files?.filter(N=>!!(N&&N.trim()))??[],H=E.length>0&&t.cb.onOpenWorkspaceMap?(()=>{let N=t.currentMap?.name||E[0].split("/").at(-1)||E[0],re=p("button","wb-live-btn",me(`打开实机图: ${N}`,`Open Live Map: ${N}`));return re.type="button",re.disabled=t.busy,re.title=me(`打开实机当前加载的源码地图：${E[0]}`,`Open the active live station source map: ${E[0]}`),re.onclick=()=>{t.openServerMap()},re})():null,z=t.space.maxZ>1?p("span","wb-live-dme-hint mono",me(`${t.space.maxZ} 层 Z`,`${t.space.maxZ} Z-lvls`)):null,V=p("div","wb-live-bar-row",i,_,z,H,p("div","wb-live-grp",x,k),p("span","wb2-sep"),p("div","wb-live-grp",y,w,L,C),p("span","wb2-sep"),p("div","wb-live-grp",a,o,s),p("span","wb2-sep"),p("div","wb-live-grp",c,l,d,h),p("span","wb2-sep"),p("div","wb-live-grp",v,M));if(!t.playersOpen){this.barEl.replaceChildren(V);return}let $=p("select","wb-live-snap-sel wb-live-client-sel mono");$.add(new Option(t.clients.length===0?me("暂无在线客户端","No connected clients"):me("— 请选择目标玩家 —","— Select target player —"),""));for(let N of t.clients){let re=typeof N.x=="number"&&typeof N.y=="number"&&typeof N.z=="number"?` (${N.x},${N.y},Z${N.z})`:"",pe=N.mob_name?` · ${N.mob_name}`:"";$.add(new Option(`${N.key||N.ckey}${pe}${re}`,N.ckey))}$.value=t.player,$.onchange=()=>{t.player=$.value,this.drawControls(!0),this.drawObjects()};let oe=p("button","wb-live-btn","↻");oe.type="button",oe.title=me("刷新在线玩家列表","Refresh connected clients"),oe.onclick=()=>{t.refreshClients(!0)};let ee=t.selectedClient,J=!t.busy&&!!t.url&&(!!t.player||t.mode==="managed"&&t.clients.length<=1),ue=p("button","wb-live-btn",me("定位到地图","Locate on Map"));ue.type="button",ue.disabled=!ee,ue.title=ee?me(`将 2D 地图视角跳转到 ${ee.key||ee.ckey} 当前位置（只读）`,`Pan map editor to ${ee.key||ee.ckey} (read-only)`):me("先选择一名在线玩家","Select an online player first"),ue.onclick=()=>t.locate();let Ee=p("button","wb-live-btn wb-live-ctrl-tp",me("传送目标至此格","Teleport Here"));Ee.type="button",Ee.disabled=!J,Ee.onclick=()=>{t.control("teleport")};let le=p("button","wb-live-btn wb-live-ctrl-ghost",me("切为自由视角","Free Ghost"));le.type="button",le.disabled=!J,le.onclick=()=>{t.control("ghost")};let te=p("button","wb-live-btn wb-live-ctrl-human",me("生成并操控角色","Spawn Human"));te.type="button",te.disabled=!J,te.onclick=()=>{t.control("human")};let Q=()=>{let N=t.controlTarget(),re=ee?ee.key||ee.ckey:me("当前目标玩家","selected player"),pe=me("请先在左侧选择目标玩家","Select a target player on the left first");Ee.title=J?me(`将 ${re} 传送到 (${N.x}, ${N.y}, Z${N.z})`,`Teleport ${re} to (${N.x}, ${N.y}, Z${N.z})`):pe,le.title=J?me(`将 ${re} 切换为自由观察者视角 @ (${N.x}, ${N.y}, Z${N.z})`,`Switch ${re} to Free Ghost camera @ (${N.x}, ${N.y}, Z${N.z})`):pe,te.title=J?me(`在 (${N.x}, ${N.y}, Z${N.z}) 为 ${re} 生成可操控角色（将脱离其原身体）`,`Spawn & control a new human for ${re} at (${N.x}, ${N.y}, Z${N.z})`):pe};Q(),te.onmouseenter=le.onmouseenter=Ee.onmouseenter=Q;let de=p("div","wb-live-bar-row wb-live-actor-row",p("span","wb-live-lbl",me("目标玩家:","Target:")),$,oe,p("span","wb2-sep"),p("div","wb-live-grp",ue,Ee,le,te),!ee&&t.clients.length>0?p("span","wb-live-dme-hint",me("需显式选择目标玩家才可执行角色操作","Select a target player before running actor actions")):null);this.barEl.replaceChildren(V,de)}drawObjects(){let{live:e}=this;if(e.phase!=="ready"){let P=p("button","wb-mini-btn primary",g("liveOpenControls"));P.type="button",P.onclick=()=>this.openBar(),this.headEl.replaceChildren(p("div","wb-insp-head-top",p("strong","",g("liveVvTitle"))),Ve(g("liveVvInactiveHint"))),this.atomsEl.replaceChildren(P),this.varsEl.replaceChildren();return}let t=e.tile??(e.cb.getSelectedTile()?{...e.cb.getSelectedTile(),z:e.cb.getDoc().z}:null),n=p("button","wb-mini-btn","↻");n.type="button",n.title=g("liveVvRefresh"),n.disabled=!t||e.tileLoading,n.onclick=()=>{t&&e.inspectTile(t.x,t.y,t.z)};let i=p("button","wb-mini-btn primary-ghost","+ "+g("liveVvSpawnBrush"));i.type="button",i.title=e.cb.getActiveBrush().path,i.disabled=!t,i.onclick=()=>{e.spawnBrush()};let a=t?e.toLive(t.x,t.y,t.z):null;this.headEl.replaceChildren(p("div","wb-insp-head-top",p("strong","",g("liveVvTitle")),t&&a?Ut(a.x!==t.x||a.y!==t.y?`(${a.x}, ${a.y}, Z${a.z})`:a.z!==t.z?`(${t.x}, ${t.y}, Z${t.z}→${a.z})`:`(${t.x}, ${t.y}, Z${t.z})`):Ve(g("selectTileHint"))),p("div","wb-insp-head-meta",n,i));let o=p("div","wb-stack-list wb-vv-atom-list");if(e.tileLoading)o.append(Ve(g("loading")));else if(e.tileError)o.append(p("div","wb-vv-err",e.tileError));else if(!t)o.append(Ve(g("liveVvClickTileHint")));else if(e.atoms.length===0)o.append(Ve(g("liveVvEmptyTile")));else for(let P of e.atoms){let v=String(P.id),T=P.path||P.type||"/datum",L=P.kind||ot(T),y=v===e.objectId,C=L!=="turf"&&L!=="area"?p("button","wb-icon-mini danger","×"):null;C&&(C.type="button",C.title=g("liveVvDeleteTip"),C.onclick=_=>{_.stopPropagation(),e.deleteObject(P.id)});let M=p("div","wb-stack-item wb-vv-atom"+(y?" is-selected":""),p("span","wb-vv-id mono",`#${v}`),p("div","wb-stack-info",p("div","wb-stack-name",P.name||T.split("/").at(-1)||T),p("div","wb-stack-path mono",T)),C);M.onclick=()=>{e.inspectObject(v)},o.append(M)}if(this.atomsEl.replaceChildren(p("div","wb-section-bar",p("h3","",`${g("liveVvAtoms")} (${e.atoms.length})`)),o),!e.objectId){this.varsEl.replaceChildren(Ve(g("liveVvPickAtomHint")));return}let s=e.object,c=ne(this.varFilter,"search");c.className="wb-var-filter",c.placeholder=g("filterVars"),c.oninput=()=>{this.varFilter=c.value,this.drawVariables(d)};let l=p("button","wb-icon-mini","↻");l.type="button",l.title=g("liveVvRefresh"),l.onclick=()=>{e.objectId&&e.inspectObject(e.objectId)};let d=p("div","wb-var-rows");e.objectLoading&&!s?d.append(Ve(g("loading"))):this.drawVariables(d);let h=ne("","text");h.className="mono",h.placeholder=g("varKey");let f=ne("","text");f.className="mono",f.placeholder=g("varValue");let b=p("button","wb-mini-btn primary","✓");b.type="button",b.title=g("liveVvSetVar");let x=()=>{if(!e.objectId)return;let P=h.value.trim();if(!/^[A-Za-z_][A-Za-z0-9_]*$/.test(P)){Z(g("invalidVarName"),!0);return}e.setVariable(e.objectId,P,f.value.trim()||"null"),h.value="",f.value=""};b.onclick=x,f.onkeydown=P=>{P.key==="Enter"&&(P.preventDefault(),x())};let k=[p("div","wb-section-bar",p("h3","",`${g("liveVvVars")} #${e.objectId}`),l)];if(s?.path&&k.push(p("div","wb-var-target mono",s.path)),s&&(s.path.startsWith("/mob")||s.kind==="mob")){let P=e.selectedClient,v=P?me(`附身控制（${P.key||P.ckey}）`,`Possess (${P.key||P.ckey})`):me("附身控制（需先选目标玩家）","Possess (select target first)"),T=p("button","wb-live-btn wb-live-possess-btn",v);T.type="button",T.title=P?me(`将 ${P.key||P.ckey} 切换到此生物 #${s.id} (${s.path})`,`Switch ${P.key||P.ckey} to possess #${s.id} (${s.path})`):me("点击前请先在「角色工具」中选择目标玩家，避免影响其他在线玩家","Choose a target player in Actor Tools first so other online players are not affected"),T.disabled=e.busy||!Number.isFinite(Number(s.id)),T.onclick=()=>{e.possess(s.id)},k.push(p("div","wb-live-vv-actions",T))}k.push(c,d,p("div","wb-var-add-row",h,f,b)),this.varsEl.replaceChildren(...k)}drawVariables(e){let{live:t}=this,n=t.object;if(!n){e.replaceChildren(Ve(g("loading")));return}let i=this.varFilter.trim().toLowerCase(),a=i?n.vars.filter(d=>d.name.toLowerCase().includes(i)||d.value.toLowerCase().includes(i)):n.vars,o=a.filter(d=>d.isOwn),s=a.filter(d=>!d.isOwn),c=document.createDocumentFragment(),l=d=>{let h=ne(d.value,"text");h.className="mono wb-vv-val-inp";let f=p("button","wb-icon-mini","✓");f.type="button",f.title=g("liveVvSetVar");let b=()=>{if(!t.objectId)return;let k=h.value.trim();k!==d.value&&t.setVariable(t.objectId,d.name,k||"null")};f.onclick=b,h.onkeydown=k=>{k.key==="Enter"&&(k.preventDefault(),b())};let x=p("div","wb-var-row"+(d.isOwn?" is-edited":""),p("div","wb-var-head",p("span","wb-var-name mono",d.name),d.defaultValue!==void 0&&d.isOwn?p("span","wb-var-def mono",`= ${d.defaultValue}`):null),p("div","wb-var-ctrl wb-vv-var-ctrl",h,f));c.append(x)};if(o.length>0){c.append(p("div","wb-var-group-title",`${g("liveVvOwnVars")} (${o.length})`));for(let d of o)l(d)}if(s.length>0){c.append(p("div","wb-var-group-title",`${g("liveVvDefaultVars")} (${s.length})`));let d=i?120:60;for(let h of s.slice(0,d))l(h);s.length>d&&c.append(Ve(g("moreVarsHint").replace("{n}",String(s.length-d))))}a.length===0&&c.append(Ve(g("noMatchingVars"))),e.replaceChildren(c)}wireSplitResizer(){let{live:e}=this,t=!1,n=0,i=0;this.splitResizerEl.addEventListener("pointerdown",o=>{o.button===0&&(t=!0,n=o.clientX,i=this.splitPaneEl.getBoundingClientRect().width||420,this.splitResizerEl.setPointerCapture(o.pointerId),this.splitResizerEl.classList.add("is-dragging"),e.frame.frame.style.pointerEvents="none")},{signal:this.signal}),this.splitResizerEl.addEventListener("pointermove",o=>{if(!t)return;let s=this.splitPaneEl.closest(".wb2");if(!s)return;let c=n-o.clientX,l=Math.max(320,Math.round(s.getBoundingClientRect().width*.65)),d=Math.max(260,Math.min(l,Math.round(i+c)));s.style.setProperty("--wb-live-w",`${d}px`)},{signal:this.signal});let a=()=>{t&&(t=!1,this.splitResizerEl.classList.remove("is-dragging"),e.frame.frame.style.pointerEvents="")};this.splitResizerEl.addEventListener("pointerup",a,{signal:this.signal}),this.splitResizerEl.addEventListener("pointercancel",a,{signal:this.signal})}};var qi="dmrun.world2.autosave",fs="dmrun.world2.maps",ra=class{constructor(e){this.storage=e}storage;raw(e){return this.attempt(t=>t.getItem(ms(e)))??null}read(e){return Fp(this.raw(e))}write(e,t){return this.attempt(n=>(n.setItem(ms(e),JSON.stringify(t.toDraftSnapshot())),!0))??!1}drop(e){this.attempt(t=>t.removeItem(ms(e)))}ids(){return this.attempt(e=>{let t=[];for(let n=0;n<e.length;n++){let i=e.key(n);i===qi?t.unshift(""):i?.startsWith(qi+".")&&t.push(i.slice(qi.length+1))}return t.filter(n=>this.read(n))})??[]}notes(){try{let{active:e,maps:t}=JSON.parse(this.attempt(n=>n.getItem(fs))??"");return{active:String(e),maps:t.filter(Zp).slice(0,32)}}catch{return{active:"",maps:[]}}}remember(e){this.attempt(t=>t.setItem(fs,JSON.stringify(e)))}clear(){for(let e of this.ids())this.drop(e);this.attempt(e=>e.removeItem(fs))}attempt(e){try{return this.storage&&e(this.storage)}catch{return}}};function nc(){try{return sessionStorage}catch{return}}function ms(r){return r?`${qi}.${r}`:qi}function Fp(r){try{let e=JSON.parse(r??"");return e.format==="dmrun-world-doc-v2"&&e.edits?.length>0?e:void 0}catch{return}}function Zp(r){return typeof r?.id=="string"&&Number.isInteger(r.z)&&(r.path===null||typeof r.path=="string")}function rc(r,e,t){let n=r.getStack(e.x,e.y,e.z),i=r.getStack(t.x,t.y,e.z),a=n?.[e.index];if(!n||!i||!a||a.kind==="area")return;if(t.x===e.x&&t.y===e.y)return e;let o=n.filter((l,d)=>d!==e.index);a.kind==="turf"&&!o.some(sa)&&o.splice(bs(o),0,lc());let s=a.kind==="turf"?i.filter(l=>!sa(l)):[...i],c=bs(s);return s.splice(c,0,a),r.setTileStack(e.x,e.y,o,e.z),r.setTileStack(t.x,t.y,s,e.z),{...t,z:e.z,index:c}}function ac(r,e,t,n){let i=r.getStack(e.x,e.y,e.z),a=i?.[e.index];if(!i||!a)return!1;let o=i.map(he);return o[e.index]=ic(ic(a,"pixel_x",t.x,n),"pixel_y",t.y,n),r.setTileStack(e.x,e.y,o,e.z)}function sc(r,e,t){let n=(i,a,o,s)=>Math.max(1-a,Math.min(s-o-a+1,i));return{x:n(t.x,e.x,e.width,r.width),y:n(t.y,e.y,e.height,r.height)}}function oc(r,e,t,n,i,a){if(!t.x&&!t.y)return!1;let o=l=>{let d=a?.types[l.path];return pt(l,i,d)&&!We(l,i,d)},s=[];for(let l=e.y;l<e.y+e.height;l++)for(let d=e.x;d<e.x+e.width;d++){let h=r.getStack(d,l,n),f=r.getStack(d+t.x,l+t.y,n);if(!h||!f)continue;let b=new Set(f.filter(k=>aa(k)&&!o(k)).map(k=>k.kind)),x=k=>o(k)&&!b.has(k.kind);s.push({x:d,y:l,items:h.filter(x),kept:h.filter(k=>!x(k)),destProtected:b})}let c=!1;for(let{x:l,y:d,kept:h}of s)c=r.setTileStack(l,d,Wp(h),n)||c;for(let{x:l,y:d,items:h,destProtected:f}of s){let b=r.getStack(l+t.x,d+t.y,n);if(!b)continue;let x=T=>h.some(L=>L.kind===T),P=[...b.filter(T=>aa(T)?f.has(T.kind)||!x(T.kind):!o(T)),...h],v=[...P.filter(T=>!aa(T)),...P.filter(sa),...P.filter(T=>T.kind==="area")];c=r.setTileStack(l+t.x,d+t.y,v,n)||c}return c}var sa=r=>r.kind==="turf",aa=r=>r.kind==="turf"||r.kind==="area",lc=()=>B("/turf/open/space");function bs(r){let e=r.findIndex(aa);return e<0?r.length:e}function Wp(r){let e=[...r];return e.some(sa)||e.splice(bs(e),0,lc()),e.some(t=>t.kind==="area")||e.push(B("/area/space")),e}function ic(r,e,t,n){let i=n?.types[r.path],a=r.vars.some(l=>l.key===e),o=a?rt(r,e):i?.[e]??0;if(!t||o===void 0)return r;let s=o+t,c=s===(i?.[e]??0)&&!!(i||!a);return Qe(r,e,c?null:String(s))}var la=class{constructor(e){this.drafts=e}drafts;list=[];active;get unsaved(){return this.list.filter(e=>this.dirty(e))}add(e,t=!1){let n=this.spare(e,t);return this.list.splice(this.active?this.list.indexOf(this.active)+1:this.list.length,0,n),n}spare(e,t=!1){let n=this.freeId();return{...oa(n,Ji(n,e)),doc:e,multiZ:e.zLevels.length>1,fresh:t}}replace(e,t){let{id:n}=e;Object.assign(e,oa(n,Ji(n,t)),{hits:void 0,camera:void 0},{doc:t,multiZ:t.zLevels.length>1})}restore(e,t){let n={...oa(e,Ji(e,t)),doc:t,multiZ:t.zLevels.length>1};return this.list=this.list.filter(i=>i===this.active||i.id!==e),this.list.splice(Math.max(0,this.list.indexOf(this.active)),this.active?1:0,n),this.active=n}close(e){let t=this.list.indexOf(e);return t<0?this.active:(this.list.splice(t,1),this.drafts.drop(e.id),this.active===e&&(this.active=void 0),this.active??this.list[Math.min(t,this.list.length-1)])}byPath(e){return this.list.find(t=>Xp(t)===e)}dirty(e){return e.doc?e.doc.dirty:e.drafted}replaceable(e){let{doc:t,fresh:n}=e;return n&&!!t&&!t.dirty&&!t.canUndo&&!t.canRedo}keep(e){!e.touched||!e.doc||!this.list.includes(e)||(e.touched=!1,e.draftFailed=!1,e.doc.dirty?e.draftFailed=!this.drafts.write(e.id,e.doc):this.drafts.drop(e.id))}remember(){let e=this.list.filter(t=>!this.replaceable(t));this.drafts.remember({active:this.active?.id??"",maps:e.map(t=>t.note=t.doc?Ji(t.id,t.doc,t.camera):t.note)})}recover(){let{active:e,maps:t}=this.drafts.notes(),n=new Set(this.list.map(o=>o.id));for(let o of this.drafts.ids()){let s=this.drafts.read(o);s&&!t.some(c=>c.id===o)&&t.push({id:o,path:s.path,title:s.title,z:s.z||1})}let i=new Set(this.drafts.ids()),a=t.filter(({id:o,path:s})=>!n.has(o)&&(s||i.has(o)));return this.list.push(...a.map(o=>({...oa(o.id,o),drafted:i.has(o.id)}))),this.list.find(o=>o.id===e)??this.list[0]}forget(){this.list=[],this.active=void 0,this.drafts.clear()}freeId(){let e=new Set([...this.list.map(n=>n.id),...this.drafts.ids(),...this.drafts.notes().maps.map(n=>n.id)]);if(!e.has(""))return"";let t=2;for(;e.has(`m${t}`);)t++;return`m${t}`}};function Xp({doc:r,note:e}){return r?r.path:e.path}function un({doc:r,note:e}){let{path:t,title:n}=r?Ji("",r):e;return n||t?.split(/[\\/]/).at(-1)||""}function Ji(r,e,t){return{id:r,path:e.path,z:e.z,...e.displayTitle&&{title:e.displayTitle},...t&&{camera:{...t}}}}function oa(r,e){return{id:r,note:e,camera:e.camera,selection:null,tile:null,tileChosen:!1,multiZ:!1,lint:[],lintDone:!1,saving:!1,fresh:!1,touched:!1,drafted:!1,draftFailed:!1}}var cc={right:"M9 6l6 6-6 6",down:"M6 9l6 6 6-6",pages:"M8 9l4-4 4 4M8 15l4 4 4-4",plus:"M12 5v14M5 12h14",close:"M6 6l12 12M18 6L6 18",search:"M17 10.5a6.5 6.5 0 1 1-13 0a6.5 6.5 0 0 1 13 0M15.5 15.5L21 21",gear:"M4 7h9M17 7h3M4 17h3M11 17h9M17 7a2 2 0 1 1-4 0a2 2 0 0 1 4 0M11 17a2 2 0 1 1-4 0a2 2 0 0 1 4 0",user:"M16 8a4 4 0 1 1-8 0a4 4 0 0 1 8 0M4 21c0-4.5 3.5-7 8-7s8 2.5 8 7",map:"M3 6l6-2l6 2l6-2v14l-6 2l-6-2l-6 2zM9 4v14M15 6v14",image:"M4 4h16v16H4zM4 17l5-5l4 4l3-3l4 4M10 8.5a1.5 1.5 0 1 1-3 0a1.5 1.5 0 0 1 3 0",palette:"M12 3a9 9 0 1 0 0 18c2 0 2-1.500 1.500-2.500c-.7-1.500 0-3 2-3H18a3 3 0 0 0 3-3C21 7 17 3 12 3M8 10h.01M12 7h.01M16 10h.01",region:"M3 8V3h5M16 3h5v5M21 16v5h-5M8 21H3v-5M9 9h6v6H9z",server:"M3 4h18v6H3zM3 14h18v6H3zM7 7h.01M7 17h.01",code:"M8 7l-5 5l5 5M16 7l5 5l-5 5M14 4l-4 16",access:"M14 9a5 5 0 1 1-10 0a5 5 0 0 1 10 0M13 12l8 8M17 16l-2 2M20 19l-2 2",home:"M4 11l8-7l8 7v9H4zM10 20v-6h4v6",folder:"M3 19V5h6l2 3h10v11z",tree:"M4 4h5v5H4zM15 8h5v4h-5zM15 16h5v4h-5zM6.500 9v9H15M6.500 10H15",blocks:"M4 10h10v10H4zM14 3h7v7h-7z",star:"M12 3.500l2.600 5.400l5.900.8l-4.300 4.100l1.100 5.900L12 16.800l-5.300 2.900l1.100-5.900l-4.300-4.100l5.900-.8z",clock:"M21 12a9 9 0 1 1-18 0a9 9 0 0 1 18 0M12 7v5l3.500 2",more:"M5 12h.01M12 12h.01M19 12h.01",pick:"M13 7l4 4M15.500 4.500a2.500 2.500 0 0 1 4 4L10 18H6v-4zM6 18l-3 3",copy:"M9 9h11v11H9zM5 15H4V4h11v1",paste:"M8 4H5v16h6M16 9V4h-3M8 3h5v3H8zM12 11h8v10h-8z",trash:"M4 7h16M9 7V4h6v3M6 7l1 14h10l1-14M10 11v6M14 11v6",up:"M12 20V5M6 11l6-6l6 6",arrowDown:"M12 4v15M6 13l6 6l6-6",arrowLeft:"M20 12H5M11 6l-6 6l6 6",arrowRight:"M4 12h15M13 6l6 6l-6 6",rotate:"M20 12a8 8 0 1 1-2.500-5.800M20 3v5h-5",reset:"M4 12a8 8 0 1 0 2.500-5.800M4 3v5h5",clean:"M4 20L15 9M17 3v4M15 5h4M20 12v3M18.500 13.500h3M8 4v3M6.500 5.500h3",replace:"M4 4h7v7H4zM13 13h7v7h-7zM15 5h4v4M9 19H5v-4",duplicate:"M4 4h12v12H4zM8 20h12V8M10 7v6M7 10h6",sliders:"M4 6h10M18 6h2M4 12h3M11 12h9M4 18h8M16 18h4M16 4v4M9 10v4M14 16v4",pulse:"M3 12h4l3-8l4 16l3-8h4",warning:"M12 4L2.500 20h19zM12 10v4M12 17h.01",terminal:"M4 6l6 6l-6 6M13 18h7",check:"M5 12.500l4.500 4.500L19 7",external:"M14 4h6v6M20 4l-9 9M18 14v6H4V6h6",dock:"M3 4h18v16H3zM9 4v16",dockRight:"M3 4h18v16H3zM15 4v16",hidden:"M4 4l16 16M9.500 5.500A10 10 0 0 1 22 12a15 15 0 0 1-3 3.700M6 7.500A15 15 0 0 0 2 12c2 4 6 7 10 7c1.500 0 3-.4 4.300-1",lock:"M5 11h14v9H5zM8 11V8a4 4 0 0 1 8 0v3",download:"M12 4v11M7 11l5 5l5-5M4 20h16",open:"M3 19V5h6l2 3h8v3M3 19l3-8h16l-3 8z",next:"M12 5v14M6 13l6 6l6-6",full:"M9 4H4v5M15 4h5v5M9 20H4v-5M15 20h5v-5",target:"M12 3v5M12 16v5M3 12h5M16 12h5M15 12a3 3 0 1 1-6 0a3 3 0 0 1 6 0",power:"M12 3v9M6.500 6.500a8 8 0 1 0 11 0",play:"M7 4v16l13-8z",players:"M12.500 8a3.500 3.500 0 1 1-7 0a3.500 3.500 0 0 1 7 0M2 20c0-4 3-6 7-6s7 2 7 6M15.500 4.700a3.500 3.500 0 0 1 0 6.600M18 14.500c2.500.8 4 2.700 4 5.500",film:"M4 4h16v16H4zM8 4v16M16 4v16M4 9h4M4 15h4M16 9h4M16 15h4M8 12h8",file:"M6 3h8l5 5v13H6zM14 3v5h5M9 13h6M9 17h6",eye:"M2 12c2-4 6-7 10-7s8 3 10 7c-2 4-6 7-10 7s-8-3-10-7M15 12a3 3 0 1 1-6 0a3 3 0 0 1 6 0",pause:"M7 4h3v16H7zM14 4h3v16h-3z",refresh:"M20 11a8 8 0 0 0-14-4.500L4 9M4 4v5h5M4 13a8 8 0 0 0 14 4.500l2-2.500M20 20v-5h-5",upload:"M12 15V4M7 8l5-5l5 5M4 15v5h16v-5",swap:"M4 8h14M14 4l4 4l-4 4M20 16H6M10 12l-4 4l4 4"};function He(r,e=15){let t="http://www.w3.org/2000/svg",n=document.createElementNS(t,"svg"),i=document.createElementNS(t,"path");return n.setAttribute("viewBox","0 0 24 24"),n.setAttribute("width",String(e)),n.setAttribute("height",String(e)),n.setAttribute("aria-hidden","true"),n.classList.add("dk-i"),n.classList.toggle("dk-dots",r==="more"),i.setAttribute("d",cc[r]??cc.more),n.append(i),n}function ze(r,e,t,n=15){let i=p("button","dk-ib");return i.type="button",i.append(He(r,n)),i.title=e,i.setAttribute("aria-label",e),t&&(i.onclick=t),i}function gs(r,e,t,n="dk-btn"){let i=p("button",n,p("span","",e));return i.type="button",r&&i.prepend(He(r,14)),i.onclick=t,i}function vs(r,e,t,n,i=[]){let a=p("div","dk-dock-tabs"),o=p("div","dk-rail"),s=p("aside",`dk-dock dk-dock-${r}`,a,...e.map(c=>c.body),...i,o);return a.setAttribute("role","tablist"),{root:s,draw(c,l){s.classList.toggle("dk-folded",!l),a.replaceChildren(...e.map(d=>{let h=p("button","dk-dock-tab",He(d.icon,14),p("span","dk-cut",D(d.label)));return h.type="button",h.setAttribute("role","tab"),h.setAttribute("aria-selected",String(d.id===c)),h.onclick=()=>t(d.id),h}),p("span","dk-gap"),ze(r==="left"?"dock":"dockRight",D("dk_foldPanel"),n,14)),o.replaceChildren(...e.map(d=>ze(d.icon,D(d.label),()=>t(d.id))));for(let d of e){let h=!l||d.id!==c;d.body.hidden&&!h&&d.show?.(),d.body.hidden=h}for(let d of i)d.hidden=!l}}}var ys=500;function dc({kinds:r,signal:e,shown:t,demo:n,current:i,extra:a}){let o=ne("","search"),s=p("div","dk-tray full"),c=p("div","dk-files-list"),l=p("div","dk-pane dk-files",p("div","dk-pane-head",p("label","dk-in",He("search",14),o),a),r.length>1&&p("div","dk-pane-head",s),c),d=r[0],h=0,f=0;return o.spellcheck=!1,o.oninput=()=>{clearTimeout(h),h=window.setTimeout(x,160)},e.addEventListener("abort",()=>clearTimeout(h),{once:!0}),b(),{root:l,refresh:b};function b(){o.placeholder=D("dk_findFile"),o.setAttribute("aria-label",o.placeholder),s.replaceChildren(...r.map(P=>{let v=p("button","",D(P.label));return v.type="button",v.setAttribute("aria-pressed",String(d===P)),v.onclick=()=>{d=P,b()},v})),t()&&x()}async function x(){let P=++f;if(X.demo&&!n){c.replaceChildren(p("p","dk-empty",D("dk_noFiles")));return}try{let v=await X.request(d.route,{query:{q:o.value.trim(),limit:ys},wrap:"files",signal:e});P===f&&c.replaceChildren(...k(v.map(T=>T.path))),c.querySelector(".on")?.scrollIntoView({block:"nearest"})}catch(v){P===f&&!e.aborted&&c.replaceChildren(p("p","dk-empty",v.message))}}function k(P){if(!P.length)return[p("p","dk-empty",D("dk_noFiles"))];let v="",T=P.sort((L,y)=>L.localeCompare(y)).flatMap(L=>{let y=L.lastIndexOf("/"),w=L.slice(0,Math.max(0,y)),C=w!==v?[p("div","dk-folder dk-cut",w||"/")]:[];v=w;let{open:M}=d,_=p("button","dk-li dk-li-name"+(L===i?.()?" on":""),He(d.icon,14),p("span","dk-cut",L.slice(y+1)));return _.type="button",_.title=L,_.onclick=()=>M(L),C[0]&&(C[0].title=w),[...C,_]});return P.length>=ys&&T.push(p("p","dk-empty",D("dk_filesLimit",{n:ys}))),T}}var Gp={brush:"B",line:"L",connect:"C",rect:"R",rect_outline:"",fill:"F",erase:"E",select:"S",paste:"V",move:"M",inspect:"I",pick:"P",pan:"Space",rotate:"Q",mirrorH:"H",mirrorV:"J",grid:"G",fit:"0",open:"Ctrl O",save:"Ctrl S",undo:"Ctrl Z",redo:"Ctrl Y",copy:"Ctrl C",find:"Ctrl F",palette:"Ctrl K",slot:"",level:"",next:"",previous:"",goto:"",deselect:"Esc",reset:"",holdPick:"Alt",holdErase:"X"},Yp={brush:"1",rect:"2",select:"3",move:"4",slot:"Shift",level:"Ctrl Up",next:"F3",previous:"Shift F3",goto:"Ctrl G",deselect:"Ctrl D",reset:"F5",holdPick:"S",holdErase:"D"},Ht=(r,e)=>(r==="strongdmm"?Yp[e]:void 0)??Gp[e],uc={KeyS:"pick",KeyD:"delete",KeyR:"replace"};function pc(r){let e=r.ctrlKey||r.metaKey,t=Number(/^Digit([1-9])$/.exec(r.code)?.[1]??0);if(r.key==="F3")return{do:"hit",step:r.shiftKey?-1:1};if(r.key==="F5"&&!e)return{do:"reset"};if(e)return t>=1&&t<=4?{do:"layers",index:t-1}:r.key==="ArrowUp"?{do:"level",step:1}:r.key==="ArrowDown"?{do:"level",step:-1}:r.code==="KeyG"?{do:"goto"}:r.code==="KeyD"?{do:"deselect"}:void 0;if(t&&r.shiftKey)return{do:"slot",index:t-1};if(t===1)return{do:"tool",tool:"brush"};if(t===2)return{do:"tool",tool:"rect"};if(t===3)return{do:"tool",tool:"select"};if(t===4)return{do:"tool",tool:"move"};if(t)return{do:"nothing"};let n=ws(r.code);return n&&{do:"hold",held:n}}var ws=r=>Object.hasOwn(uc,r)?uc[r]:void 0;var Up={left:[200,460],right:[280,520],bottom:[120,560],overview:[90,360]};var Kp=()=>({left:240,right:318,bottom:220,overview:174,leftOpen:!0,rightOpen:!0,overviewOpen:!0,list:null,leftTab:"types",rightTab:"inspector",sections:{}});function xs(r,e){let[t,n]=Up[r];return typeof e=="number"&&Number.isFinite(e)?Math.round(Math.max(t,Math.min(n,e))):Kp()[r]}function Zt(r,e,t={}){let n=Mt("div","dk-menu-list");n.setAttribute("role","menu");let i=Mt("div","dk-menu");t.width&&(i.style.width=`${t.width}px`);let a="",o=-1,s=[];if(t.search){let x=Mt("label","dk-in"),k=document.createElement("input");k.type="search",k.placeholder=t.search,k.setAttribute("aria-label",t.search),k.spellcheck=!1,k.oninput=()=>{a=k.value,c()},x.append(He("search",14),k),i.append(x)}else i.tabIndex=-1;i.append(n),i.addEventListener("keydown",x=>{if(x.stopPropagation(),x.key==="ArrowDown")d(o+1);else if(x.key==="ArrowUp")d(o-1);else if(x.key==="Enter")h(s[o]?.item);else if(x.key==="Tab")b();else return;x.preventDefault()});function c(){let x=a.trim().toLowerCase(),k=typeof e=="function"?e(a.trim()):e,P=x&&typeof e!="function"?k.filter(T=>T.run&&T.label?.toLowerCase().includes(x)):k;s=[];let v=P.map(l);t.title&&!x&&v.unshift(l(t.title),Mt("hr")),P.length||v.push(Mt("div","dk-menu-empty",t.empty??"")),n.replaceChildren(...v),o=-1,(t.search||x)&&d(0),f()}function l(x){if(x.line)return Mt("hr");let k=x.on?He("check"):typeof x.icon=="string"?He(x.icon):x.icon??Mt("span");if(x.head||!x.run)return Mt("div",x.head?"dk-menu-head":"dk-menu-title",k,Mt("span","dk-cut",x.label??""));let P=Mt("button","dk-mi",k,Mt("span","dk-cut",x.label??""));if(x.note&&P.append(Mt("span","dk-note",x.note)),x.key&&P.append(Mt("kbd","",x.key)),P.type="button",P.setAttribute("role",x.on===void 0?"menuitem":"menuitemradio"),x.on!==void 0&&P.setAttribute("aria-checked",String(x.on)),x.note&&(P.title=`${x.label} ${x.note}`),P.disabled=!!x.off,P.onclick=()=>h(x),!x.off){let v=s.push({item:x,row:P})-1;P.onpointermove=()=>o!==v&&d(v,!1)}return P}function d(x,k=!0){s.length&&(s[o]?.row.classList.remove("on"),o=(x+s.length)%s.length,s[o].row.classList.add("on"),k&&s[o].row.scrollIntoView?.({block:"nearest"}))}function h(x){!x?.run||x.off||(b(),x.run())}let f=()=>mc(i,r,t.end),b=fc(i,r);return c(),(i.querySelector("input")??i).focus({preventScroll:!0}),{close:b,refresh:()=>i.isConnected&&c()}}function hc(r,e){let t=Mt("div","dk-menu dk-panel",e);t.tabIndex=-1;let n=fc(t,r);return mc(t,r,!0),t.focus({preventScroll:!0}),n}var ks;var Ss;function fc(r,e){ks?.();let t=document.activeElement,n=new AbortController,i=()=>{if(n.signal.aborted)return;n.abort();let o=r.contains(document.activeElement);r.remove(),ks=void 0,e instanceof HTMLElement&&e.setAttribute("aria-expanded","false"),o&&t instanceof HTMLElement&&t.isConnected&&t.focus({preventScroll:!0})};ks=i,e instanceof HTMLElement&&e.setAttribute("aria-expanded","true"),document.body.append(r);let{signal:a}=n;return document.addEventListener("pointerdown",o=>{let s=o.target;r.contains(s)||s.closest?.(".dm-cselect-menu")||(Ss=e instanceof HTMLElement&&e.contains(s)?e:void 0,i())},{capture:!0,signal:a}),window.addEventListener("keydown",o=>{o.key==="Escape"&&(o.preventDefault(),o.stopImmediatePropagation(),i())},{capture:!0,signal:a}),window.addEventListener("resize",i,{signal:a}),window.addEventListener("blur",i,{signal:a}),i}function qt(r,e){r.setAttribute("aria-haspopup","true"),r.addEventListener("click",()=>{let t=Ss===r;Ss=void 0,t||e()})}function mc(r,e,t=!1){let{width:n,height:i}=r.getBoundingClientRect(),a,o,s;if(e instanceof HTMLElement){let c=e.getBoundingClientRect();a=t?c.right-n:c.left,o=c.bottom+4,s=c.top-4-i}else a=e.x,o=e.y,s=innerHeight-i-6;o+i>innerHeight-6&&(o=Math.max(6,s)),r.style.left=`${Math.max(6,Math.min(a,innerWidth-n-6))}px`,r.style.top=`${o}px`}function Mt(r,e="",...t){let n=document.createElement(r);return e&&(n.className=e),n.append(...t),n}function Ms(r,e,t,n,i=r==="row"?-1:1){let a=p("div",`dk-sash dk-sash-${r}`);a.tabIndex=0,a.setAttribute("role","separator"),a.setAttribute("aria-orientation",r==="column"?"vertical":"horizontal");let o=d=>r==="column"?d.clientX:d.clientY,s=0,c=0,l=!1;a.addEventListener("pointerdown",d=>{d.button===0&&(l=!0,s=o(d),c=e(),a.setPointerCapture(d.pointerId))}),a.addEventListener("mousedown",d=>d.preventDefault()),a.addEventListener("pointermove",d=>{l&&t(c+(o(d)-s)*i)});for(let d of["pointerup","pointercancel"])a.addEventListener(d,()=>l=!1);return a.addEventListener("dblclick",n),a.addEventListener("keydown",d=>{let[h,f]=r==="column"?["ArrowLeft","ArrowRight"]:["ArrowUp","ArrowDown"];if(d.key==="Enter")n();else if(d.key===h)t(e()-16*i);else if(d.key===f)t(e()+16*i);else return;d.preventDefault(),d.stopPropagation()}),a}var qp=500,Jp={error:"close",warning:"warning",info:"more"};function bc(r){let e=ne("","search"),t=p("div","dk-rows"),n=p("div","dk-list-bar"),i=p("p","dk-list-note"),a=p("div","dk-problems",n,i,t);return e.spellcheck=!1,e.oninput=c,o(),{root:a,refresh:o,warn:s,count:()=>r.state().lintDone?Qp(r.state().lint):""};function o(){let{lint:l,lintBusy:d}=r.state();e.placeholder=D("dk_filterProblems"),e.setAttribute("aria-label",e.placeholder);let h=gs("warning",D(d?"dk_checking":"dk_check"),r.act.runLint);h.disabled=d;let f=gs("",D("dk_clearMarks"),r.act.clearLint);f.disabled=!l.length,n.replaceChildren(p("label","dk-in",He("search",14),e),h,f,p("span","dk-gap"),ze("close",D("dk_close"),()=>r.desk.showList(null))),s(),c()}function s(){i.hidden=!r.state().lintMissesEdits,i.textContent=D("dk_lintSavedFile")}function c(){let{lint:l,lintDone:d}=r.state(),h=e.value.trim().toLowerCase(),f=l.filter(b=>!h||`${b.message} ${b.code} ${b.path??""}`.toLowerCase().includes(h));if(!f.length){t.replaceChildren(p("p","dk-empty",D(d?l.length?"dk_nothingFound":"dk_noProblems":"dk_notChecked")));return}t.replaceChildren(...f.slice(0,qp).map(b=>{let x=p("button",`dk-row-line sev-${b.severity}`,He(Jp[b.severity]??"more",13),p("span","dk-cut",b.message),p("span","dk-note dk-cut",b.code),p("span","dk-note",`${b.x}, ${b.y}, ${b.z}`));return x.type="button",x.title=b.message,x.onclick=()=>r.act.jump(b.x,b.y,b.z),x}))}}function Qp(r){let e=n=>r.filter(i=>i.severity===n).length;return[["error","dk_errors"],["warning","dk_warnings"],["info","dk_notes"]].map(([n,i])=>[e(n),i]).filter(([n])=>n).map(([n,i])=>D(i,{n})).join(", ")||"0"}function gc(r){let e=p("div","dk-search-steps"),t=p("div","dk-search",r.search.root,e);return r.search.root.prepend(p("div","wb-srch-side",...r.search.root.querySelectorAll(".wb-srch-form, .wb-srch-replace"))),n(),{root:t,refresh:n,count:()=>r.search.hitCount?String(r.search.hitCount):""};function n(){let i=(s,c)=>{let l=Ht(r.desk.keys,c);return l?`${D(s)} (${l})`:D(s)},a=ze("up",i("dk_previousHit","previous"),()=>r.search.step(-1)),o=ze("next",i("dk_nextHit","next"),()=>r.search.step(1));a.disabled=o.disabled=!r.search.hitCount,e.replaceChildren(a,o,ze("close",D("dk_close"),()=>r.desk.showList(null)))}}var vc=new WeakMap,Zn=64;function Ln(r,e){r.width!==Zn&&(r.width=r.height=Zn),r.classList.toggle("dk-blank",!e);let t=r.getContext("2d");if(!t||(t.clearRect(0,0,Zn,Zn),t.imageSmoothingEnabled=!1,!e||e.sw<=0||e.sh<=0))return;let n=eh(e)??{x:0,y:0,w:e.sw,h:e.sh},i=Math.max(n.w,n.h,16),a=Zn/i;try{t.drawImage(e.source,e.sx+n.x,e.sy+n.y,n.w,n.h,(Zn-n.w*a)/2,(Zn-n.h*a)/2,n.w*a,n.h*a)}catch{r.classList.add("dk-blank")}}function eh(r){let e=vc.get(r.source);e||vc.set(r.source,e=new Map);let t=[r.sx,r.sy,r.sw,r.sh].join(),n=e.get(t);return n===void 0&&e.set(t,n=th(r)),n}function th({source:r,sx:e,sy:t,sw:n,sh:i}){let a=document.createElement("canvas");a.width=n,a.height=i;let o=a.getContext("2d",{willReadFrequently:!0});if(!o)return null;try{o.drawImage(r,e,t,n,i,0,0,n,i);let{data:s}=o.getImageData(0,0,n,i),c=n,l=i,d=-1,h=-1;for(let f=3,b=0;f<s.length;f+=4,b++){if(s[f]<16)continue;let x=b%n,k=(b-x)/n;c=Math.min(c,x),d=Math.max(d,x),l=Math.min(l,k),h=k}return d<0?null:{x:c,y:l,w:d-c+1,h:h-l+1}}catch{return null}}function Qi(r,e){let t=r.resolveVisual(e);return t?r.getSprite(t):r.getTypeThumbnail(e.path)}function _n(r,e,t="dk-thumb"){let n=p("canvas",t),i=typeof e=="string"?B(e):e,a=()=>{let o=Qi(r,i);return Ln(n,o),!!o};if(!a()){let o=r.watch(()=>{(!n.isConnected||a())&&o()})}return n}function er(r,e,t){let{doc:n,filter:i,index:a}=r.state(),o=n.getStack(e,t)??[],s=l=>pt(l,i,a?.types[l.path]),c=o.map(l=>l.kind!=="turf"&&l.kind!=="area"&&s(l)).lastIndexOf(!0);return c>=0?c:Math.max(0,o.findIndex(l=>l.kind==="turf"))}function ca(r,e,t,n){let{doc:i,index:a,clipboard:o,brush:s,filter:c}=r.state(),l=i.getStack(e,t),d=l?.[n];if(!l||!d)return[];let h=a?.types[d.path],f=r.desk.keys,b=d.kind==="turf"||d.kind==="area",x=l.map((T,L)=>L).filter(T=>l[T].kind!=="turf"&&l[T].kind!=="area"),k=We(d,c,h),P=/^'(.*)'$/.exec(d.vars.find(T=>T.key==="icon")?.value.trim()??"")?.[1]??h?.icon,v=(T,L=n)=>{T&&(r.inspector.select(L),r.act.mutated())};return[{label:D("dk_useAsBrush"),icon:"pick",key:Ht(f,"pick"),run:()=>r.act.setBrush(d)},{label:D("dk_copyTile"),icon:"copy",key:Ht(f,"copy"),run:()=>r.act.copyTile(e,t)},{label:D("dk_paste"),icon:"paste",off:!o,run:()=>r.act.pasteAt(e,t)},{label:D("dk_duplicate"),icon:"duplicate",off:k||b,run:()=>!k&&v(i.duplicateStackItem(e,t,n),n+1)},{label:D("dk_delete"),icon:"trash",key:"Del",off:k||b&&l.filter(T=>T.kind===d.kind).length<2,run:()=>!k&&v(i.deleteStackItem(e,t,n),Math.max(0,n-1))},{line:!0},{label:D("dk_moveUp"),icon:"up",off:k||b||n===x.at(-1),run:()=>!k&&v(i.reorderStack(e,t,n,n+1),n+1)},{label:D("dk_moveDown"),icon:"arrowDown",off:k||b||n===x[0],run:()=>!k&&v(i.reorderStack(e,t,n,n-1),n-1)},{label:D("dk_rotate"),icon:"rotate",off:k,run:()=>{if(k)return;let T=l.map(he);T[n]=Ni(d,a),v(i.setTileStack(e,t,T))}},{label:D("dk_clean"),icon:"clean",off:k||!d.vars.length,run:()=>!k&&void kc(r,e,t,[n])},{line:!0},{label:D("dk_findAll"),icon:"search",run:()=>r.act.findAll(d.path)},{label:D("dk_replaceAll"),icon:"replace",off:k||s.kind!==d.kind||!!r.state().stamp,run:()=>!k&&void nh(r,d.path,s)},{label:D("dk_showInTypes"),icon:"tree",run:()=>r.act.showInTypes(d.path)},{label:D("dk_openIcon"),icon:"image",off:!P,run:()=>P&&r.desk.openSprite(P)},{line:!0},{label:D("dk_saveTile"),icon:"blocks",run:()=>r.act.saveTile(e,t)}]}function wc(r,e,t,n){let{doc:i,index:a}=r.state(),o=i.getStack(e,t)?.[n];return o?{label:a?.types[o.path]?.name||o.path.split("/").at(-1),icon:_n(r.atlas,o)}:{label:""}}function xc(r,e,t){let{doc:n,clipboard:i,filter:a,index:o}=r.state(),s=n.getStack(e,t)??[],c=s.some(l=>!We(l,a,o?.types[l.path]));return[{label:D("dk_tileAsBrush"),icon:"pick",run:()=>r.act.stampTile(e,t)},{label:D("dk_copyTile"),icon:"copy",key:Ht(r.desk.keys,"copy"),run:()=>r.act.copyTile(e,t)},{label:D("dk_paste"),icon:"paste",off:!i,run:()=>r.act.pasteAt(e,t)},{label:D("dk_saveTile"),icon:"blocks",run:()=>r.act.saveTile(e,t)},{line:!0},{label:D("dk_cleanTile"),icon:"clean",off:!c,run:()=>{kc(r,e,t,s.map((l,d)=>d))}}]}async function kc(r,e,t,n){let{doc:i,filter:a,index:o}=r.state(),s=i.getStack(e,t);if(!s)return;let c=n.filter(h=>s[h]&&!We(s[h],a,o?.types[s[h].path]));if(!c.length)return;let l=await r.inspector.defaultsFor(c.map(h=>s[h].path));if(r.state().doc!==i||i.getStack(e,t)!==s)return;let d=0;i.beginBatch("clean");for(let h of c)d+=i.sanitizePrefab(e,t,h,l(s[h].path)??{});i.commitBatch(),d&&r.act.mutated(),Z(r.tr(d?"sanitizedCount":"sanitizeNone").replace("{n}",String(d)))}var Sc=(r,e,t)=>D("dk_copied",{w:e,h:t,paste:Ht(r,"paste"),rotate:Ht(r,"rotate"),mirrorH:Ht(r,"mirrorH"),mirrorV:Ht(r,"mirrorV")});async function nh(r,e,t){let{doc:n}=r.state(),i=n.z,a=n.countPath(e),o=D("dk_replaceAllAsk",{n:a,from:yc(e),to:yc(t.path)});if(!await Mn(o,{title:D("dk_replaceAll"),confirmLabel:D("dk_replace"),signal:r.signal})||r.state().doc!==n||n.z!==i)return;let s=n.replacePath(e,t);s&&r.act.mutated(),Z(D("dk_replaced",{n:s}))}var yc=r=>r.split("/").slice(-2).join("/");var ih=[["brush","line","connect","rect","rect_outline","fill"],["erase"],["select","move","paste"],["inspect","pick","pan"]],rh=[["area"],["turf"],["cables","pipes","disposals","decals","objects"],["mobs"]];function Mc(r){let{desk:e,parts:t,act:n,signal:i}=r,a,o=()=>e.keys==="strongdmm",s=O=>Ht(e.keys,O),c=bc(r),l=gc(r),d=dc({signal:i,shown:()=>e.layout.leftTab==="files",kinds:[{route:"atelier/dmm/list",icon:"map",label:"dk_maps",open:O=>n.openMap(O)},{route:"atelier/dmi/tree",icon:"image",label:"dk_sprites",open:O=>e.openSprite(O)}]}),h=p("button","dk-brush"),f=p("canvas","dk-thumb"),b=p("span","dk-cut"),x=ze("pages",""),k=p("kbd","dk-slot-hint"),P=p("div","dk-slots",r.hotbar.slotsEl),v=p("div","dk-options",t.connectBar,t.pasteMode),T=p("div","dk-row",t.layers,t.grid,t.areaTint,t.multiZ,t.zSelect),L=p("div","dk-mapbar",h,k,P,x,v,p("span","dk-sep"),t.smart,p("span","dk-gap"),T),y=p("div","dk-tools"),w=p("button","wb2-tool-btn",He("pick")),C=p("div","dk-loading");C.hidden=!0;let M=p("div","dk-center",L,t.liveBar,t.banner,p("div","dk-map",y,t.viewport,C)),_=p("span","dk-count"),E=p("button","dk-sec-head"),H=p("div","dk-minimap",t.minimap),z=Ms("row",()=>e.layout.overview,O=>{e.saveLayout({overview:xs("overview",O)}),n.redraw()},()=>G()),V=p("section","dk-overview",p("header","",E),H),$=vs("left",[{id:"types",icon:"tree",label:"dk_types",body:r.tree.root},{id:"prefabs",icon:"blocks",label:"dk_prefabs",body:t.prefabs,show:n.loadPrefabs},{id:"files",icon:"folder",label:"dk_files",body:d.root,show:d.refresh}],O=>Fe({leftTab:O}),()=>Me("left",!1),[z,V]),oe=vs("right",[{id:"inspector",icon:"sliders",label:"dk_inspector",body:r.inspector.root},{id:"live",icon:"pulse",label:"dk_live",body:t.live}],O=>Fe({rightTab:O}),()=>Me("right",!1)),ee=O=>(O==="left"?$:oe).root.getBoundingClientRect().width,J=O=>Ms("column",()=>ee(O),Y=>e.saveLayout({[O]:xs(O,Y)}),()=>Me(O,!1),O==="left"?1:-1),ue=J("left"),Ee=J("right"),le=p("span","dk-hint dk-cut"),te=p("span","dk-state dk-cut"),Q=p("button","dk-coords"),de=p("span","dk-area dk-cut"),N=p("button","dk-ib","-"),re=p("button","dk-zoom"),pe=p("button","dk-ib","+"),Se=ze("target","",n.fit),Be=ze("full","",et),Ae=p("div","dk-row",le,te,Q,de,p("span","dk-row dk-zooms",N,re,pe),Se,Be);for(let O of[h,w,E,Q,N,re,pe])O.type="button";N.onclick=()=>n.zoom(1/1.25),pe.onclick=()=>n.zoom(1.25),re.onclick=n.zoomReset,qt(Q,En),qt(h,()=>Zt(h,ma(),{width:280})),qt(x,()=>Zt(x,ba(),{width:220})),w.onclick=n.pickOnce,E.onclick=G,h.append(f,b,He("down",12));let Oe=ze("down","",n.exportDialog,12),bt={maps:r.maps,showMap:n.showMap,closeMap:n.closeMap,project:()=>r.state().index?.dme?.split(/[\\/]/).at(-1)?.replace(/\.dme$/i,"")??"",lists:{problems:c.root,search:l.root},counts:()=>({problems:c.count(),search:l.count()}),onList(O){O==="search"&&!r.search.isOpen&&n.openSearch(),O==="problems"&&!r.state().lintDone&&!r.state().lintBusy&&n.runLint()},top:{live:p("div","dk-row",t.goLive),history:p("div","dk-row",t.undo,t.redo),save:p("div","dk-row dk-save",t.save,Oe)},status:Ae,openMenu:()=>[{label:D("dk_openMap"),icon:"open",key:s("open"),run:()=>Ce(n.openDialog)},{label:D("dk_newMap"),icon:"map",run:()=>Ce(n.newDialog)}],projectMenu:Ue,find:O=>r.tree.find(O,12).map(({path:Y,name:se})=>({label:se||Y.split("/").at(-1),note:Y,icon:_n(r.atlas,Y),run:()=>Ce(()=>n.showInTypes(Y))})),commands:ft,openMap:O=>n.openMap(O.path,O.width?O:void 0)};t.workspace.replaceChildren($.root,ue,M,t.splitSash,t.split,Ee,oe.root),t.frame.classList.add("dk-frame"),t.frame.replaceChildren(t.workspace),ae(),$e(),e.attach(bt,i),window.addEventListener("dmrun-desk-keys",$e,{signal:i}),window.addEventListener("dmrun-desk-layout",be,{signal:i});let Rt=new ResizeObserver(K);Rt.observe(H);let F=0,zt=r.atlas.watch(()=>{F||=requestAnimationFrame(()=>{F=0,ge()})});return i.addEventListener("abort",()=>{zt(),Rt.disconnect(),cancelAnimationFrame(F)},{once:!0}),{sync:ct,status:Ke,relabel:$e,showInspector:gt,keydown:sr,keyup:Pt,release:Tt,problems(){c.refresh(),e.changed()},hits(){l.refresh(),e.changed()},menuAt(O,Y,se){let De=er(r,O.x,O.y);n.selectTile(O.x,O.y,De),Zt({x:Y,y:se},ca(r,O.x,O.y,De),{width:262,search:D("dk_search"),title:wc(r,O.x,O.y,De)})},busy(O){C.textContent=O&&D("dk_opening",{name:O}),C.hidden=!O,e.changed()},get held(){return a},get strong(){return o()}};function Fe(O){e.saveLayout({...O,["leftTab"in O?"leftOpen":"rightOpen"]:!0}),be()}function be(){let{leftTab:O,rightTab:Y,leftOpen:se,rightOpen:De,overviewOpen:tt}=e.layout;$.draw(O,se),oe.draw(Y,De),ue.hidden=!se,Ee.hidden=!De,z.hidden=!se||!tt,H.hidden=!tt,E.setAttribute("aria-expanded",String(tt)),E.replaceChildren(He(tt?"down":"right",12),p("b","",D("dk_overview")),_),n.redraw()}function Me(O,Y){e.saveLayout(O==="left"?{leftOpen:Y}:{rightOpen:Y}),be()}function G(){e.saveLayout({overviewOpen:!e.layout.overviewOpen}),be()}function et(){let{leftOpen:O,rightOpen:Y}=e.layout,se=!O&&!Y;e.saveLayout({leftOpen:se,rightOpen:se}),be()}function gt(O){Fe({rightTab:O})}function K(){let{width:O,height:Y}=H.getBoundingClientRect();O<1||Y<1||t.minimap.width===Math.round(O)&&t.minimap.height===Math.round(Y)||(t.minimap.width=Math.round(O),t.minimap.height=Math.round(Y),n.redraw())}function ae(){let O={pick:w};for(let Y of ih)y.append(...Y.map(se=>O[se]??t.tools.get(se)),p("hr"));y.append(t.rotate,t.mirrorH,t.mirrorV)}function $e(){for(let[Y,se]of t.tools)tr(se,D("dk_tool_"+Y),s(Y));tr(w,D("dk_tool_pick"),s("pick")),tr(t.rotate,D("dk_rotate"),s("rotate")),tr(t.mirrorH,D("dk_mirrorH"),s("mirrorH")),tr(t.mirrorV,D("dk_mirrorV"),s("mirrorV")),ht(t.undo,D("dk_undo"),s("undo")),ht(t.redo,D("dk_redo"),s("redo")),ht(t.smart,D("dk_smartReplace")),ht(t.layers,D("dk_layers")),ht(t.grid,D("dk_grid"),s("grid")),ht(t.areaTint,D("dk_areaColors")),ht(t.multiZ,D("dk_levelsBelow")),ht(x,D("dk_slotPages"),"[ ]"),ht(Q,D("dk_goTo"),s("goto")),ht(re,D("dk_zoomReset")),ht(pe,D("dk_zoomIn")),ht(N,D("dk_zoomOut")),ht(Se,D("dk_wholeMap"),s("fit")),ht(Be,D("dk_mapOnly")),ht(Oe,D("dk_saveOptions")),ht(t.zSelect,D("dk_level"),s("level"));let O=t.goLive.querySelector("span");O&&(O.textContent=D("dk_goLive")),k.textContent=s("slot"),k.hidden=!s("slot"),r.tree.refreshLocale(),r.inspector.refresh(),c.refresh(),l.refresh(),d.refresh(),be(),ct(),e.changed()}function ct(){let{doc:O,brush:Y,stamp:se,tool:De,clipboard:tt}=r.state();ge(),b.textContent=se?D("dk_tileBrush",{n:se.length}):Wn(Y.path),h.title=se?D("dk_brush"):`${D("dk_brush")}, ${Y.path}`,_.textContent=`${O.width} x ${O.height}`,t.pasteMode.hidden=De!=="paste"||!tt;let at=De==="connect"||!t.pasteMode.hidden;v.hidden=!at,c.warn(),P.hidden=x.hidden=at,k.hidden=at||!s("slot"),e.changed(),Ke()}function ge(){let{brush:O,stamp:Y}=r.state(),se=Y?.find(De=>De.kind==="obj"||De.kind==="mob")??Y?.[0]??O;Ln(f,Qi(r.atlas,se))}function Ke(){let{doc:O,hover:Y,tile:se,camera:De,index:tt,readonly:at,draftFailed:kt}=r.state(),vt=Y??se;nr(Q,vt?`${vt.x}, ${vt.y}`:`${O.width} x ${O.height}`);let jt=vt&&O.getStack(vt.x,vt.y)?.find(pi=>pi.kind==="area");nr(de,jt?tt?.types[jt.path]?.name||Wn(jt.path):""),nr(re,`${Math.round(De.zoom/32*100)}%`);let{sheetsLoaded:Jt,spritesCached:ga}=r.atlas.getStats();de.title=jt?.path??"",re.title=`${D("dk_zoomReset")}, ${Jt} DMI, ${ga} spr`;let or=O.totalChangedTiles;nr(te,[or?D("dk_tilesChanged",{n:or}):"",kt?D("dk_draftFailed"):"",O.isLiveSnapshot?D("dk_snapshot"):at?D("dk_readonly"):""].filter(Boolean).join(", ")),te.title=te.textContent??"",nr(le,dt()),le.title=le.textContent??""}function dt(){if(a==="delete")return D(da?"dk_held_deleteTile":"dk_held_delete");if(a==="replace")return D("dk_held_replace");if(a==="pick"||t.frame.dataset.mod==="pick")return D("dk_held_pick");if(t.frame.dataset.mod==="erase")return D("dk_held_delete");let{tool:O,selection:Y}=r.state();return O==="move"?D("dk_hintMove"):O==="select"&&Y?D("dk_hintSelection",{key:s("deselect")}):o()?D("dk_hintStrong"):O==="brush"?D("dk_hintBrush",{pick:s("holdPick"),erase:s("holdErase")}):""}function Wn(O){return r.state().index?.types[O]?.name?.replace(/\\(?:improper|proper)\s?/g,"")||O.split("/").at(-1)||O}function ma(){let{brush:O}=r.state(),Y=r.tree.recentPaths().slice(0,12);return[{label:D("dk_storeSlot"),icon:"download",run:()=>r.hotbar.storeCurrentBrush()},{label:D("dk_showInTypes"),icon:"tree",run:()=>n.showInTypes(O.path)},...Y.length?[{label:D("dk_recent"),head:!0}]:[],...Y.map(se=>({label:Wn(se),note:se,icon:_n(r.atlas,se),run:()=>n.showInTypes(se)}))]}function ba(){let O=r.hotbar.pageList(),Y=O.findIndex(se=>se.active);return[...O.map((se,De)=>({label:se.name,on:se.active,run:()=>r.hotbar.showPage(De)})),{line:!0},{label:D("dk_newPage"),icon:"plus",run:()=>r.hotbar.addCustomPage()},{label:D("dk_removePage"),icon:"trash",off:O[Y]?.builtin!==!1||O.length<2,run:()=>r.hotbar.removePage(Y)},{label:D("dk_storeSlot"),icon:"download",run:()=>r.hotbar.storeCurrentBrush()}]}function Ue(){let{index:O,canSwitchProject:Y}=r.state(),se=O&&(O.type_count??Object.keys(O.types).length);return[{label:O?O.dme||".dme":D("dk_noProject"),head:!0},...se?[{label:D("dk_typeCount",{n:se}),head:!0}]:[],{label:D("dk_rescan"),icon:"reset",run:n.rescan},...Y?[{label:D("dk_switchProject"),icon:"folder",run:n.switchProject}]:[]]}function ft(){return[{label:D("dk_list_search"),icon:"search",key:s("find"),run:()=>Ce(n.openSearch)},{label:D("dk_check"),icon:"warning",run:()=>Ce(n.runLint)},{label:D("dk_goTo"),icon:"target",key:s("goto"),run:()=>Ce(En)},{label:D("dk_wholeMap"),icon:"full",key:s("fit"),run:()=>Ce(n.fit)},{label:D("dk_saveOptions"),icon:"download",run:()=>Ce(n.exportDialog)},{label:D("dk_resetLayout"),icon:"dock",key:s("reset"),run:e.resetLayout}]}function Ce(O){e.showMap(),O()}function En(){let{doc:O,tile:Y}=r.state(),se=ne(Y?`${Y.x}, ${Y.y}, ${O.z}`:"","text");se.setAttribute("aria-label",D("dk_goTo"));let De=hc(Q,Di(D("dk_go"),[se],()=>{let[tt,at,kt=O.z]=(se.value.match(/\d+/g)??[]).map(Number);if(!O.contains(tt,at)||!O.zLevels.includes(kt)){se.select();return}De(),n.jump(tt,at,kt)}));se.focus(),se.select()}function sr(O){if(da=O.altKey,O.key==="Delete"&&!O.ctrlKey&&!O.metaKey&&!r.state().selection)return Bt(O);if(!o())return!1;let Y=pc(O);return Y?(O.preventDefault(),O.repeat&&Y.do!=="hit"&&Y.do!=="level"||(Y.do==="tool"?n.setTool(Y.tool):Y.do==="slot"?r.hotbar.selectSlot(Y.index):Y.do==="layers"?n.toggleLayers(rh[Y.index]):Y.do==="level"?n.stepLevel(Y.step):Y.do==="hit"?r.search.step(Y.step):Y.do==="goto"?En():Y.do==="deselect"?n.deselect():Y.do==="reset"?e.resetLayout():Y.do==="hold"&&Xe(Y.held)),!0):(O.key==="Alt"&&Ke(),!1)}function Bt(O){let Y=r.inspector.selected;if(!Y||!r.state().tileChosen)return!1;O.preventDefault();let{doc:se,filter:De,index:tt}=r.state(),at=se.getStack(Y.x,Y.y)?.[Y.index];return!at||We(at,De,tt?.types[at.path])||se.deleteStackItem(Y.x,Y.y,Y.index)&&(r.inspector.select(Math.max(0,Y.index-1)),n.mutated()),!0}function Pt(O){da=O.altKey,a&&ws(O.code)===a?Xe(void 0):O.key==="Alt"&&Ke()}function Xe(O){a=O,a==="pick"?t.frame.dataset.mod="pick":a==="delete"?t.frame.dataset.mod="erase":delete t.frame.dataset.mod,Ke(),n.redraw()}function Tt(){da=!1,a&&Xe(void 0)}}var da=!1;function tr(r,e,t){let n=r.querySelector("kbd");n||r.append(n=p("kbd")),n.textContent=t.length<3?t:"",ht(r,e,t)}function ht(r,e,t=""){r.title=t?`${e} (${t})`:e,r.setAttribute("aria-label",e)}function nr(r,e){r.textContent!==e&&(r.textContent=e)}var ah=/^"((?:[^"\\]|\\.)*)"$/s,ir=r=>ah.exec(r.trim())?.[1].replace(/\\([\s\S])/g,(e,t)=>t==='"'?t:e);function rr(r){if(r.trim()==="null")return"null";let e="",t=!1;for(let n of r.replace(/\r?\n/g,"\\n"))n==='"'&&!t&&(e+="\\"),e+=n,t=n==="\\"&&!t;return`"${e}${t?"\\":""}"`}var Pc=["dir","pixel_x","pixel_y","layer","plane","density","anchored","piping_layer"],Tc=["icon","icon_state","color","alpha","opacity"],sh=[[1,"up"],[2,"arrowDown"],[4,"arrowRight"],[8,"arrowLeft"]],Lc=[[5,"NE"],[6,"SE"],[9,"NW"],[10,"SW"]],oh=150,ua=class extends ci{constructor(t,n,i){super(t,n,i);this.desk=n;this.root.className="wb-insp-panel dk-insp",this.root.replaceChildren(this.scroller,this.foot)}desk;scroller=p("div","dk-insp-scroll");foot=p("div","dk-insp-foot");chosen;select(t){this.selectedStackIdx=t,this.chosen=this.selected,this.render()}get selected(){let t=this.tile&&this.desk.getDoc().getStack(this.tile.x,this.tile.y);return this.tile&&t?.[this.selectedStackIdx]?{...this.tile,index:this.selectedStackIdx}:void 0}async defaultsFor(t){return await Promise.all(t.map(n=>this.ensureTypeVars(n))),n=>this.getDefaultsMap(n)}render(){let t=this.root.contains(document.activeElement)?document.activeElement.dataset.var:void 0,n=this.scroller.scrollTop;this.draw(),this.scroller.scrollTop=n,t&&this.root.querySelector(`[data-var="${CSS.escape(t)}"]`)?.focus({preventScroll:!0})}refreshThumbs(){for(let t of this.scroller.querySelectorAll("canvas[data-stack-idx]")){let n=this.tile&&this.desk.getDoc().getStack(this.tile.x,this.tile.y)?.[Number(t.dataset.stackIdx)];n&&Ln(t,Qi(this.atlas,n))}}draw(){let t=this.desk.getDoc(),n=this.tile&&t.getStack(this.tile.x,this.tile.y);if(this.foot.hidden=!n?.length,!this.tile||!n?.length){this.scroller.replaceChildren(p("p","dk-empty",D("dk_selectTile")));return}this.selectedStackIdx=Math.max(0,Math.min(this.selectedStackIdx,n.length-1));let i=n[this.selectedStackIdx],a=this.typeVarsCache.get(i.path);a||this.ensureTypeVars(i.path).then(()=>{!this.signal.aborted&&this.typeVarsCache.has(i.path)&&this.render()});let o=a??Wr(i.path,this.desk.getIndex()?.types[i.path]),s={...this.tile,index:this.selectedStackIdx,prefab:i,schema:new Map(o.map(l=>[l.name,l])),changed:new Map(i.vars.map(l=>[l.key,l.value]))},c=p("div","dk-groups");this.scroller.replaceChildren(this.head(s),this.tileSection(s,n),this.finder(s,()=>this.drawGroups(c,s)),c),this.drawGroups(c,s),this.foot.replaceChildren(...this.addVariable(s))}head({x:t,y:n,index:i,prefab:a}){let o=p("button","dk-btn",He("pick",14),p("span","",D("dk_useAsBrush")));o.type="button",o.onclick=()=>this.desk.onPickPrefab(a);let s=ze("star",D("dk_star"),()=>{this.desk.onStar(a.path),this.render()});s.setAttribute("aria-pressed",String(this.desk.isStarred(a.path))),s.classList.add("dk-star");let c=ze("more",D("dk_more"));qt(c,()=>Zt(c,this.desk.objectMenu(t,n,i),{end:!0,width:262,search:D("dk_search")}));let l=p("div","dk-path",a.path);return l.title=a.path,p("header","dk-insp-head",this.thumb(a,i),p("div","dk-insp-title",p("b","dk-cut",this.typeName(a)),p("div","dk-row",o,p("span","dk-gap"),s,c)),l)}typeName(t){let n=t.vars.find(a=>a.key==="name")?.value;return(n&&ir(n)||this.desk.getIndex()?.types[t.path]?.name||t.path.split("/").at(-1)||t.path).replace(/\\(?:improper|proper|the|The)\s?/g,"")}thumb(t,n){let i=_n(this.atlas,t);return i.dataset.stackIdx=String(n),i}tileSection({x:t,y:n},i){let a=this.desk.getDoc(),o=ze("plus",D("dk_addToTile"));qt(o,()=>Zt(o,[{label:D("dk_addBrush"),icon:"pick",note:this.typeName(this.desk.getActiveBrush()),run:()=>this.add(t,n,this.desk.getActiveBrush())},{label:D("dk_addPath"),icon:"tree",run:()=>this.askPath(t,n)}],{end:!0,width:280}));let s=ze("more",D("dk_more"));qt(s,()=>Zt(s,this.desk.tileMenu(t,n),{end:!0,width:280}));let c=p("div","dk-list"),l=i.map((b,x)=>x).filter(b=>i[b].kind!=="turf"&&i[b].kind!=="area").reverse(),d=["turf","area"].flatMap(b=>i.map((x,k)=>k).filter(x=>i[x].kind===b));for(let b of[...l,...d])c.append(this.stackRow(t,n,i,b));let h=a.diffTiles.has(a.tileIndex(t,n)),f=[D("dk_objects",{n:i.length}),h&&D("dk_changedTile")].filter(Boolean).join(", ");return this.section("tile",D("dk_tile",{x:t,y:n}),f,()=>[c],[o,s])}stackRow(t,n,i,a){let o=this.desk.getDoc(),s=i[a],c=this.desk.getIndex()?.types[s.path],l=s.kind==="turf"||s.kind==="area",d=p("button","dk-li-name",this.thumb(s,a),p("span","dk-cut",this.typeName(s)));d.type="button",d.title=s.path,d.onclick=()=>this.select(a);let h=p("div","dk-li"+(a===this.selectedStackIdx?" on":""),d);h.oncontextmenu=x=>{x.preventDefault(),this.select(a),Zt({x:x.clientX,y:x.clientY},this.desk.objectMenu(t,n,a),{width:262,search:D("dk_search")})};let f=(x,k)=>{let P=p("span","dk-sign",He(x,13));P.title=k,h.append(P)};pt(s,this.desk.getFilter(),c)||f("hidden",D("dk_hidden"));let b=We(s,this.desk.getFilter(),c);if(b&&f("lock",D("dk_locked")),a===this.selectedStackIdx){let x=ze("duplicate",D("dk_duplicate"),()=>!b&&this.change(o.duplicateStackItem(t,n,a),a+1)),k=ze("trash",D("dk_delete"),()=>!b&&this.change(o.deleteStackItem(t,n,a),a-1));x.disabled=b||l,k.disabled=b||l&&i.filter(P=>P.kind===s.kind).length<2,h.append(ze("pick",D("dk_useAsBrush"),()=>this.desk.onPickPrefab(s)),x,k)}else l&&h.append(p("span","dk-note",s.kind));return!l&&!b&&this.allowOrder(h,t,n,a),h}allowOrder(t,n,i,a){let o="application/x-dmrun-stack";t.draggable=!0,t.ondragstart=s=>s.dataTransfer?.setData(o,String(a)),t.ondragover=s=>{s.dataTransfer?.types.includes(o)&&(s.preventDefault(),t.classList.add("dk-drop"))},t.ondragleave=()=>t.classList.remove("dk-drop"),t.ondrop=s=>{s.preventDefault(),t.classList.remove("dk-drop");let c=Number(s.dataTransfer?.getData(o)||NaN),l=this.desk.getDoc(),d=l.getStack(n,i),h=Number.isInteger(c)?d?.[c]:void 0,f=d?.[a],b=this.desk.getIndex()?.types;!h||!f||We(h,this.desk.getFilter(),b?.[h.path])||We(f,this.desk.getFilter(),b?.[f.path])||this.change(l.reorderStack(n,i,c,a),a)}}add(t,n,i){let a=this.desk.getDoc(),o=a.addStackItem(t,n,i);this.change(o,(a.getStack(t,n)??[]).map(s=>s.path).lastIndexOf(i.path))}askPath(t,n){let i=ne("","text"),a=p("form","dk-add-path",i,p("button","dk-btn",D("dk_add")));i.placeholder="/obj/structure/table",i.spellcheck=!1,a.onsubmit=o=>{o.preventDefault();let s=i.value.trim();/^\/(?:obj|mob|turf|area)(?:\/\w+)+$/.test(s)?this.add(t,n,B(s)):i.focus()},this.scroller.querySelector(".dk-list")?.after(a),i.focus()}change(t,n){t&&(this.select(Math.max(0,n)),this.desk.onMutated())}finder(t,n){let i=ne(this.varFilter,"search");return i.placeholder=D("dk_findVariables",{n:new Set([...t.schema.keys(),...t.changed.keys()]).size}),i.setAttribute("aria-label",i.placeholder),i.dataset.var=" find",i.oninput=()=>{this.varFilter=i.value,n()},p("div","dk-insp-find",p("label","dk-in",He("search",14),i))}drawGroups(t,n){let{schema:i,changed:a,x:o,y:s,index:c}=n,l=[...new Set([...a.keys(),...i.keys()])],d=v=>v.map(T=>this.variable(T,n)),h=this.varFilter.trim().toLowerCase();if(h){let v=l.filter(L=>`${L} ${a.get(L)??i.get(L)?.default}`.toLowerCase().includes(h)).sort((L,y)=>Number(y.includes(h))-Number(L.includes(h))),T=p("div","dk-sec",...d(v.slice(0,oh)));v.length||T.append(p("p","dk-empty",D("dk_nothingFound"))),t.replaceChildren(T);return}let f=[];if(a.size){let v=ze("reset",D("dk_resetAll"),()=>{let T=this.desk.getDoc();T.beginBatch("reset");for(let L of a.keys())T.mutateVar(o,s,c,L,null);T.commitBatch(),this.desk.onMutated()});f.push(this.section("changed",D("dk_changed"),String(a.size),()=>d([...a.keys()]),[v]))}let b=v=>v.filter(T=>i.has(T));f.push(this.section("placement",D("dk_placement"),"",()=>this.placement(b(Pc),n)),this.section("appearance",D("dk_appearance"),"",()=>d(b(Tc))));let x=new Set([...Pc,...Tc]),k=new Map;for(let v of i.values()){if(x.has(v.name))continue;let T=v.declared_on||n.prefab.path;k.set(T,[...k.get(T)??[],v.name])}let P=[...k].sort(([v],[T])=>T.split("/").length-v.split("/").length||v.localeCompare(T));for(let[v,T]of P)f.push(this.section(`type:${v}`,v,String(T.length),()=>d(T.sort()),[],!1));t.replaceChildren(...f)}section(t,n,i,a,o=[],s=!0){let c=p("button","dk-sec-head",p("b","dk-cut",n),i?p("span","dk-count",i):null);c.type="button",c.title=n;let l=p("section","dk-sec",p("header","",c,...o)),d=h=>{for(c.setAttribute("aria-expanded",String(h)),c.querySelector("svg")?.remove(),c.prepend(He(h?"down":"right",12));l.children.length>1;)l.lastChild.remove();h&&l.append(...a())};return c.onclick=()=>{let h=c.getAttribute("aria-expanded")!=="true";this.desk.onSection(t,h),d(h)},d(this.desk.sections()[t]??s),l}placement(t,n){let i=t.includes("pixel_x")&&t.includes("pixel_y");return t.flatMap(a=>{if(!i||!a.startsWith("pixel_"))return[this.variable(a,n)];if(a==="pixel_y")return[];let o=p("div","dk-two",this.plain("pixel_x",n,"X","x"),this.plain("pixel_y",n,"Y","y"));return[this.line("pixel_x, pixel_y",o,n.changed.has("pixel_x")||n.changed.has("pixel_y"))]})}variable(t,n){let{schema:i,changed:a}=n,o=i.get(t),s=a.has(t),c=s?ze("reset",D("dk_reset"),()=>this.set(n,t,null),13):void 0,l=this.value(t,n),d=ir(l);if(d!==void 0&&d.length>34&&t!=="icon_state"){let f=p("textarea","");f.value=d,f.rows=Math.min(6,Math.ceil(d.length/36)),f.spellcheck=!1,f.dataset.var=t,f.onchange=()=>this.set(n,t,rr(f.value));let b=p("span","dk-var-name",t),x=p("div","dk-long"+(s?" ch":""),b,c??null,f);return o&&(b.title=`${t}, ${o.declared_on}`),x}let h=this.line(t,this.control(t,l,n),s,o?.declared_on);return c&&h.append(c),h}line(t,n,i,a){let o=p("span","dk-var-name dk-cut",t);return o.title=a?`${t}, ${a}`:t,p("div","dk-fl"+(i?" ch":""),o,n)}control(t,n,i){let a=i.schema.get(t)?.val_type;return t==="dir"||a==="dir"?this.direction(t,n,i):a==="bool"&&/^(?:0|1|true|false)$/i.test(n.trim())?this.checkbox(t,n,i):t==="color"||a==="color"?this.color(t,n,i):t==="icon"?this.iconFile(t,n,i):t==="icon_state"?this.iconState(t,i):t==="piping_layer"?this.pipeLayer(t,n,i):ir(n)!==void 0||a==="text"&&n.trim()==="null"?this.plain(t,i,"T","text"):/^-?[\d.]+(?:e[+-]?\d+)?$/i.test(n.trim())||a==="number"?this.plain(t,i,"f","num"):a==="path"||/^\/\w/.test(n)?this.plain(t,i,"/","path"):a==="list"||/^list\(/.test(n)?this.plain(t,i,"[ ]","list"):this.plain(t,i,"","")}plain(t,n,i,a){let o=this.value(t,n),s=ir(o),c=s!==void 0||a==="text",l=ne(s??(a==="text"?"":o),"text");return l.spellcheck=!1,l.dataset.var=t,l.title=o,a==="text"&&s===void 0&&(l.placeholder="null"),l.onchange=()=>{let d=l.value.trim();c?this.set(n,t,d||s!==void 0?rr(l.value):null):this.set(n,t,d||null)},p("label","dk-in dk-val",i?p("span",`dk-chip t-${a}`,i):null,l)}direction(t,n,i){let a=Number(n),o=p("div","dk-tray full");for(let[l,d]of sh){let h=ze(d,`${t} ${l}`,()=>this.set(i,t,String(l)));h.setAttribute("aria-pressed",String(a===l)),o.append(h)}let s=ze("more",D("dk_otherDirs")),c=Lc.find(([l])=>l===a);return c&&s.replaceChildren(c[1]),s.setAttribute("aria-pressed",String(!!c)),qt(s,()=>Zt(s,Lc.map(([l,d])=>({label:`${d}, ${l}`,on:l===a,run:()=>this.set(i,t,String(l))})),{end:!0,width:120})),o.append(s),o}checkbox(t,n,i){let a=ne("","checkbox");return a.checked=/^(?:1|true)$/i.test(n.trim()),a.className="dk-check",a.dataset.var=t,a.setAttribute("aria-label",t),a.onchange=()=>this.set(i,t,a.checked?"1":"0"),a}color(t,n,i){let a=ne(es(n),"color");a.className="dk-swatch",a.setAttribute("aria-label",t),a.onchange=()=>this.set(i,t,`"${a.value}"`);let o=this.plain(t,i,"","text");return o.prepend(a),o}pipeLayer(t,n,i){let a=p("div","dk-tray full");for(let o of["1","2","3","4","5"]){let s=p("button","",o);s.type="button",s.setAttribute("aria-pressed",String(n.trim()===o)),s.onclick=()=>this.set(i,t,o),a.append(s)}return a}iconFile(t,n,i){let a=/^'(.*)'$/.exec(n.trim())?.[1],o=ne(a??n,"text");o.spellcheck=!1,o.dataset.var=t,o.title=n,o.onchange=()=>{let c=o.value.trim().replace(/^'|'$/g,"");this.set(i,t,c?c==="null"?c:`'${c}'`:null)};let s=ze("external",D("dk_openIcon"),()=>a&&this.desk.onOpenIcon(a),13);return s.disabled=!a,p("span","dk-in dk-val",p("span","dk-chip t-path",He("image",12)),o,s)}iconState(t,n){let i=/^'(.*)'$/.exec(this.value("icon",n).trim())?.[1]??this.desk.getIndex()?.types[n.prefab.path]?.icon,a=this.plain(t,n,"","text");a.prepend(this.thumb(n.prefab,n.index));let o=i?this.atlas.getSheetStates(i):void 0,s=ze("down",D("dk_chooseState"),void 0,12);return s.disabled=!i,qt(s,()=>Zt(a,c=>{let l=c.toLowerCase();return(i&&this.atlas.getSheetStates(i)||o||[]).filter(h=>h.toLowerCase().includes(l)).slice(0,80).map(h=>({label:h||'""',icon:_n(this.atlas,Qe(n.prefab,"icon_state",rr(h))),run:()=>this.set(n,t,rr(h))}))},{search:D("dk_search"),width:260,end:!0,empty:D("dk_nothingFound")})),a.append(s),a}addVariable(t){let n=ne("","text"),i=ne("","text");n.placeholder=D("dk_variable"),i.placeholder=D("dk_value"),n.spellcheck=i.spellcheck=!1;let a=()=>{let o=n.value.trim();if(!/^[A-Za-z_]\w*$/.test(o)){n.focus();return}this.set(t,o,i.value.trim()||"null"),Z(`${o} = ${i.value.trim()||"null"}`)};for(let o of[n,i])o.setAttribute("aria-label",o.placeholder),o.onkeydown=s=>{s.key==="Enter"&&a()};return[p("label","dk-in",n),p("label","dk-in",i),ze("plus",D("dk_addVariable"),a)]}value(t,{schema:n,changed:i}){return i.get(t)??n.get(t)?.default??""}set({x:t,y:n,index:i},a,o){this.desk.getDoc().mutateVar(t,n,i,a,o)&&this.desk.onMutated()}};function _c(r,e,t){return new Promise(n=>{let i=(l,d,h)=>{let f=p("button",d,l);return f.type="button",f.onclick=()=>{n(h),c.close()},f},a=t&&i(t,"primary","save"),o=i(D("dk_closeWithoutSaving"),"danger","drop"),s=i(D("cancel"),"","cancel"),c=At(D("dk_closeAsk",{name:r}),p("p","muted",e),p("div","row dk-close-ask",a,o,s));c.addEventListener("close",()=>n("cancel"),{once:!0}),(a||s).focus()})}var Cc=`/* DMRun World Studio 2.0 — 3-Pane SS13 Map Editor Workbench */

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

/* --- Floating Draggable Handle & Grip --- */
.wb-drag-handle {
  cursor: grab;
  user-select: none;
  touch-action: none;
}

.wb-drag-handle.is-dragging,
.wb-drag-handle:active {
  cursor: grabbing;
}

.wb-drag-handle button {
  cursor: pointer;
}

.wb-drag-grip {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: var(--td);
  opacity: 0.72;
  padding: 1px 2px;
  border-radius: 3px;
  flex: none;
  transition: opacity 0.12s, color 0.12s;
}

.wb-drag-handle:hover .wb-drag-grip,
.wb-drag-handle.is-dragging .wb-drag-grip {
  opacity: 1;
  color: var(--tl);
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

.wb2-minimap.is-dragging,
.wb-hotbar.is-dragging {
  border-color: var(--tl);
  box-shadow: 0 14px 36px rgba(0, 6, 18, 0.56);
  z-index: 15;
}

.wb2-minimap-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
  padding: 2px 6px;
  background: var(--s2);
  border-bottom: 1px solid var(--bd);
  font-size: 10px;
  color: var(--tm);
}

.wb2-minimap-label {
  display: inline-flex;
  align-items: center;
  gap: 4px;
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
  min-width: 0;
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

.wb-hb-slot[draggable="true"] {
  cursor: grab;
}

.wb-hb-slot.is-dragging {
  opacity: 0.45;
  border-style: dashed;
  border-color: var(--tl);
  cursor: grabbing;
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

.wb-live-actor-row {
  margin-top: 6px;
  padding-top: 6px;
  border-top: 1px dashed color-mix(in srgb, var(--bd) 85%, transparent);
}

.wb-live-client-sel {
  min-width: 190px;
  max-width: 280px;
}

.wb-live-ctrl-grp {
  padding: 2px 4px;
  border-radius: 6px;
  background: color-mix(in srgb, var(--sf) 78%, var(--tl) 6%);
  border: 1px solid color-mix(in srgb, var(--tl) 26%, var(--bd));
}

.wb-live-btn.wb-live-ctrl-human {
  border-color: color-mix(in srgb, var(--green) 58%, transparent);
  background: color-mix(in srgb, var(--green) 16%, var(--sf));
  color: var(--green);
  font-weight: 700;
}

.wb-live-btn.wb-live-ctrl-human:hover:not(:disabled) {
  background: color-mix(in srgb, var(--green) 26%, var(--sf));
  border-color: var(--green);
}

.wb-live-btn.wb-live-ctrl-ghost {
  border-color: color-mix(in srgb, var(--tl) 55%, transparent);
  background: color-mix(in srgb, var(--tl) 14%, var(--sf));
  color: var(--tl);
}

.wb-live-btn.wb-live-ctrl-ghost:hover:not(:disabled) {
  background: color-mix(in srgb, var(--tl) 24%, var(--sf));
  border-color: var(--tl);
}

.wb-live-btn.wb-live-ctrl-tp {
  border-color: color-mix(in srgb, var(--ac) 48%, transparent);
  background: color-mix(in srgb, var(--ac) 12%, var(--sf));
  color: var(--text);
}

.wb-live-btn.wb-live-ctrl-tp:hover:not(:disabled) {
  background: color-mix(in srgb, var(--ac) 22%, var(--sf));
  border-color: var(--ac);
}

.wb-live-btn.wb-live-ctrl-native {
  border-color: color-mix(in srgb, var(--tl) 48%, transparent);
  background: var(--ts);
  color: var(--tl);
}

.wb-live-vv-actions {
  display: flex;
  align-items: center;
  gap: 6px;
  flex: none;
}

.wb-live-btn.wb-live-possess-btn {
  width: 100%;
  border-color: color-mix(in srgb, var(--green) 58%, transparent);
  background: color-mix(in srgb, var(--green) 16%, var(--sf));
  color: var(--green);
  font-weight: 700;
}

.wb-live-btn.wb-live-possess-btn:hover:not(:disabled) {
  background: color-mix(in srgb, var(--green) 26%, var(--sf));
  border-color: var(--green);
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

/* --- Production Read-Only & Live Pull Modal --- */
.wb2-ro-badge {
  display: inline-flex;
  align-items: center;
  padding: 2px 8px;
  border-radius: 99px;
  font-size: 11px;
  font-weight: 600;
  white-space: nowrap;
  border: 1px solid color-mix(in srgb, #f59e0b 55%, var(--bd));
  background: color-mix(in srgb, #f59e0b 14%, var(--sf));
  color: #fbbf24;
}

.wb2-ro-badge.is-snapshot {
  border-color: color-mix(in srgb, var(--tl) 60%, var(--bd));
  background: color-mix(in srgb, var(--tl) 14%, var(--sf));
  color: var(--tl);
}

.wb-ro-export-note {
  padding: 9px 11px;
  border-radius: 7px;
  font-size: 12px;
  line-height: 1.5;
  border: 1px solid color-mix(in srgb, #f59e0b 48%, var(--bd));
  background: color-mix(in srgb, #f59e0b 11%, var(--sf));
  color: var(--text);
}

.wb-live-split-notice {
  padding: 18px 16px;
  display: flex;
  flex-direction: column;
  gap: 8px;
  background: var(--s2);
  border-bottom: 1px solid var(--bd);
  font-size: 12.5px;
  line-height: 1.55;
}

.wb-pull-dialog {
  max-width: min(860px, 95vw);
}

.wb-pull-modal {
  gap: 10px;
}

.wb-pull-banner {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 6px 12px;
  padding: 7px 10px;
  border-radius: 7px;
  border: 1px solid color-mix(in srgb, var(--ac) 35%, var(--bd));
  background: color-mix(in srgb, var(--ac) 9%, var(--s2));
  font-size: 12px;
}

.wb-pull-banner-title {
  font-weight: 600;
  color: var(--text);
}

.wb-pull-banner-path {
  font-size: 11px;
}

.wb-pull-body {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 268px;
  gap: 10px;
  align-items: start;
}

.wb-pull-controls {
  gap: 8px;
  min-width: 0;
}

.wb-pull-preview-wrap {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 8px;
  border-radius: 7px;
  border: 1px solid var(--bd);
  background: var(--s2);
}

.wb-pull-preview-canvas {
  width: 250px;
  height: 250px;
  border-radius: 5px;
  border: 1px solid var(--bd);
  background: #0b111b;
  image-rendering: pixelated;
}

.wb-pull-preview-caption {
  font-size: 10.5px;
  line-height: 1.35;
  min-height: 28px;
  word-break: break-all;
}

@media (max-width: 720px) {
  .wb-pull-body {
    grid-template-columns: 1fr;
  }
  .wb-pull-preview-canvas {
    width: 100%;
    height: auto;
    aspect-ratio: 1 / 1;
  }
}

.wb-pull-section {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 8px 10px;
  border-radius: 7px;
  border: 1px solid var(--bd);
  background: var(--s2);
}

.wb-pull-area-list {
  display: flex;
  flex-direction: column;
  gap: 4px;
  max-height: 220px;
  overflow-y: auto;
  padding-right: 2px;
}

.wb-pull-area-item {
  display: flex;
  flex-direction: column;
  gap: 2px;
  text-align: left;
  padding: 7px 9px;
  border-radius: 6px;
  border: 1px solid var(--bd);
  background: var(--sf);
  color: var(--text);
  cursor: pointer;
}

.wb-pull-area-item:hover {
  background: var(--sh);
  border-color: color-mix(in srgb, var(--ac) 50%, var(--bd));
}

.wb-pull-area-item.is-selected {
  background: color-mix(in srgb, var(--ac) 14%, var(--sf));
  border-color: var(--ac);
}

.wb-pull-area-top {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 12px;
}

.wb-pull-area-dim {
  margin-left: auto;
  font-size: 11px;
  color: var(--tm);
}

.wb-pull-area-sub {
  font-size: 11px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.wb-pull-ruin-tag {
  padding: 0 5px;
  border-radius: 4px;
  font-size: 10px;
  font-weight: 700;
  background: color-mix(in srgb, #f59e0b 20%, transparent);
  color: #fbbf24;
  border: 1px solid color-mix(in srgb, #f59e0b 55%, var(--bd));
}

.wb-pull-area-err {
  font-size: 12px;
  line-height: 1.5;
  padding: 4px 2px;
}

.wb-pull-summary {
  padding: 7px 10px;
  border-radius: 6px;
  background: var(--bg);
  border: 1px solid var(--bd);
  font-size: 11.5px;
  color: var(--tm);
}

.wb-pull-progress {
  display: flex;
  flex-direction: column;
  gap: 5px;
  font-size: 11.5px;
}

.wb-pull-progress-track {
  height: 7px;
  border-radius: 99px;
  background: var(--bg);
  border: 1px solid var(--bd);
  overflow: hidden;
}

.wb-pull-progress-fill {
  height: 100%;
  width: 0%;
  background: var(--ac);
  transition: width 120ms linear;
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
`;document.head.append(p("style","",Cc));var Ps="dmrun.world2.prefabs.local",ch="dmrun.world2.minimap.pos.v1",dh="dmrun.world2.hotbar.pos.v1",uh={1:"↑",2:"↓",4:"→",8:"←",5:"↗",6:"↘",9:"↖",10:"↙"},Ec={brush:"M19 3c2-1 3 0 2 2L11 16l-4-4z M7 12c-4 0-3 6-5 8 3 0 8 1 9-4",line:"M5 17 17 5 M3 17h4v4H3z M17 3h4v4h-4z",connect:"M4 6h7v6h2v6h7 M4 6m-2 0a2 2 0 1 0 4 0a2 2 0 1 0-4 0 M20 18m-2 0a2 2 0 1 0 4 0a2 2 0 1 0-4 0 M11 12h4",rect:"M3 5h18v14H3z",rect_outline:"M4 5h16v14H4z M8 9h8v6H8z",fill:"m3 12 9-9 9 9-9 9z M6 2l7 7 M6 14h12 M21 16v5",erase:"m3 14 11-11 7 7-11 11H8z M8 9l7 7 M9 21h12",select:"M3 6V3h3M10 3h4M18 3h3v3M3 10v4M21 10v4M3 18v3h3M10 21h4M18 21h3v-3",paste:"M9 9h12v12H9z M15 6V3H3v12h3",moveObject:"M3 12h9v9H3z M13 11l8-8 M15 3h6v6",inspect:"M19 11a8 8 0 1 0-16 0 8 8 0 0 0 16 0ZM17 17l5 5M8 11h6M11 8v6",pan:"M12 2v20M2 12h20M9 5l3-3 3 3M19 9l3 3-3 3M9 19l3 3 3-3M5 9l-3 3 3 3",undo:"m8 4-6 6 6 6 M3 10h12a6 6 0 0 1 6 6v3",redo:"m16 4 6 6-6 6 M21 10H9a6 6 0 0 0-6 6v3",rotate:"M3 4v6h6 M3 10a9 9 0 1 1 3 9",mirrorH:"M12 3v18 M4 8l5 4-5 4z M20 8l-5 4 5 4z",mirrorV:"M3 12h18 M8 4l4 5 4-5z M8 20l4-5 4 5z",grid:"M3 3h18v18H3z M9 3v18M15 3v18M3 9h18M3 15h18",layers:"M12 3 2 8l10 5 10-5-10-5z M2 13l10 5 10-5 M2 18l10 5 10-5",search:"M11 19a8 8 0 1 0 0-16 8 8 0 0 0 0 16z M21 21l-4.3-4.3",lint:"M12 2 2 20h20L12 2z M12 9v5 M12 17h.01",fit:"M9 3H3v6 M15 3h6v6 M9 21H3v-6 M15 21h6v-6",expand:"M3 9V3h6M15 3h6v6M3 15v6h6M15 21h6v-6",open:"M3 19V5h7l3 3h7v3M3 19l3-8h16l-3 8z",folder:"M3 7a2 2 0 0 1 2-2h5l2 2h7a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z",new:"M4 12h16M12 4v16",save:"M5 3h11l5 5v13H3V3h2z M7 3v6h9V3 M7 21v-7h10v7",export:"M12 3v12 M7 10l5 5 5-5 M4 17v4h16v-4",play:"M6 4v16l14-8z",panelLeft:"M3 4h18v16H3z M9 4v16",panelRight:"M3 4h18v16H3z M15 4v16",smart:"M13 2 3 14h7l-1 8 10-12h-7l1-8z",areaTint:"M12 3a9 9 0 1 0 9 9c0-1.5-1-2.5-2.5-2.5H16a2 2 0 0 1 0-4h2"};function je(r,e=16){let t=ni.services.svg;return t("svg",{viewBox:"0 0 24 24",width:String(e),height:String(e),stroke:"currentColor","stroke-width":"1.75","stroke-linecap":"round","stroke-linejoin":"round",fill:r==="play"?"currentColor":"none","aria-hidden":"true"},t("path",{d:Ec[r]??Ec.new}))}function fa(r,e){let t=typeof e=="string"?new Blob([e],{type:"application/octet-stream"}):e,n=URL.createObjectURL(t),i=p("a");i.download=r,i.href=n,document.body.append(i),i.click(),i.remove(),setTimeout(()=>URL.revokeObjectURL(n),6e4)}var ph=new Intl.Collator(void 0,{numeric:!0,sensitivity:"base"}).compare;function ar(r){if(r.path)return r.path.split(/[\\/]/).at(-1)?.replace(/\.dmm$/i,"")??"map";if(r.displayTitle){let e=r.displayTitle.replace(/[^\w.-]+/g,"_").replace(/^_+|_+$/g,"");if(e)return e}return"untitled"}function Dc(r){let e=r.toDraftSnapshot();fa(`${ar(r)}.draft.json`,JSON.stringify(e,null,2))}function Rc(r){r.doc?Dc(r.doc):fa(`${un(r).replace(/\.dmm$/i,"")||"map"}.draft.json`,ie.drafts.raw(r.id)??"")}function Ac(r,e){let t=[];for(let i=1;i<=r.height&&t.length<500;i++)for(let a=1;a<=r.width&&t.length<500;a++){let o=r.getStack(a,i);if(!o||o.length===0)continue;let s=0,c=0;for(let l of o)l.kind==="turf"&&s++,l.kind==="area"&&c++,e&&!e.types[l.path]&&l.path!=="/turf"&&l.path!=="/area"&&t.push({code:"unknown_type",severity:"warning",message:`Type not found in .dme index: ${l.path}`,x:a,y:i,z:r.z,path:l.path});s===0?t.push({code:"missing_turf",severity:"error",message:"Tile is missing a /turf",x:a,y:i,z:r.z}):s>1&&t.push({code:"duplicate_turf",severity:"warning",message:`Tile has ${s} /turf atoms`,x:a,y:i,z:r.z}),c===0?t.push({code:"missing_area",severity:"error",message:"Tile is missing an /area",x:a,y:i,z:r.z}):c>1&&t.push({code:"duplicate_area",severity:"warning",message:`Tile has ${c} /area atoms`,x:a,y:i,z:r.z})}return t}var ie=new la(new ra(nc())),Cn,pa=!1;X.worldDraft={confirmSwitch:()=>!ie.unsaved.length||Mn(g("discard"),{danger:!0}),forget:()=>{ie.forget(),delete document.documentElement.dataset.worldDirty},recovery:()=>{let{unsaved:r}=ie,e=r.map(t=>Vt(r.length>1?`${g("exportDraft")}: ${un(t)||g("untitled")}`:g("exportDraft"),()=>Rc(t)));return e.length>1?p("div","stack",...e):e[0]}};window.addEventListener("beforeunload",r=>{if(X.desk)for(let e of ie.list)ie.keep(e);ie.unsaved.length&&(r.preventDefault(),r.returnValue=!0)});function hh(r){if(!(r instanceof HTMLElement))return!1;let e=r.tagName;return e==="INPUT"||e==="TEXTAREA"||e==="SELECT"||r.isContentEditable}var Ts=!1;async function ha(r,e){if(X.demo)return null;if(Ts)return{cancelled:!0};Ts=!0;try{let t=await X.request("system/pick-path",{method:"POST",body:r,signal:e});return!t||typeof t!="object"?null:{path:t.path,relative_path:t.relative_path??null,in_workspace:!!t.in_workspace,cancelled:!!t.cancelled}}catch(t){let n=t.status;if(n===403||n===404||n===501)return null;throw t}finally{Ts=!1}}function zc(r,e,t){let n=!!ie.active?.doc,i=X.desk&&ie.recover(),a=n||!i?void 0:i;n||(ie.active=a?void 0:ie.add(lt.createStarterStation(),!0));let o=ie.active??ie.spare(lt.createStarterStation()),s=o.doc,c=Cn,l=Bo(),d="brush",h=!0,f=!1,b=s.zLevels.length>1,x=!0,k=!1,P="replace",v=B("/turf/closed/wall"),T=null,L=null,y=null,w=null,C=!1,M=null,_=!1,E=!1,H=!1,z=!1,V=X.desk,$,oe=!1;V?.keys==="strongdmm"&&(h=!1);let ee=!1,J=!1,ue="types",Ee="inspector",le=!1,te=[],Q=[],de=!1,N=!1,re=!1,pe=!1,Se=()=>!!document.documentElement.lang?.toLowerCase().startsWith("zh"),Be=qr(c),Ae="cable",Oe={cable:0,pipe:0,disposal:0},bt=Be.pipe[0]?.pipingLayer??2;function Rt(){let u=Be[Ae],m=Math.max(0,Math.min(u.length-1,Oe[Ae]??0)),S=u[m]??u[0];return{...S,pipingLayer:Ae==="pipe"?bt:S.pipingLayer}}let F=n&&o.camera?{...o.camera}:{x:s.width/2+.5,y:s.height/2+.5,zoom:32},zt=0,Fe=0,be=p("canvas","wb-canvas wb-map");be.tabIndex=0,be.setAttribute("role","application");let Me=()=>be.focus({preventScroll:!0}),G=(u=!1)=>{zt||e.aborted||(zt=requestAnimationFrame(()=>{zt=0,!e.aborted&&td()}))},et=new Ar(()=>G());c&&et.setIndex(c);let gt=new Nr(be,et),K=()=>{o.touched=!0,clearTimeout(Fe),Fe=window.setTimeout(()=>{ie.keep(o),yt()},1200)},ae=new Zr(et,{onSelect:u=>{T=null,v=B(u),d==="inspect"||d==="pan"||d==="paste"||d==="select"||d==="connect"?qe("brush"):Pe(),Me()},onPinToHotbar:u=>{Ke.pinPath(u)}},e,V&&{rowHeight:26,thumb:Ln,mark:u=>He({open:"down",closed:"right",star:"star",pin:"plus",favorites:"star",recent:"clock"}[u],13),placeholder:u=>D("dk_searchTypes",{n:u})}),$e={getDoc:()=>s,getFilter:()=>l,getIndex:()=>c,getActiveBrush:()=>he(v),onMutated:()=>{Re()},onPickPrefab:u=>{T=null,v=he(u),ae.revealPath(u.path),qe("brush"),Pe(),Me()},onCopyTileStamp:(u,m)=>{let S=St(s.getStack(u,m));S&&(T=S,qe("brush"),Z(`${g("stamp")} (${u}, ${m})`),Pe(),Me())}},ct=V&&new ua(et,{...$e,sections:()=>V.layout.sections,onSection:(u,m)=>V.saveLayout({sections:{...V.layout.sections,[u]:m}}),isStarred:u=>ae.isFavorite(u),onStar:u=>ae.toggleFavorite(u),onOpenIcon:V.openSprite,objectMenu:(u,m,S)=>ca(Ot,u,m,S),tileMenu:(u,m)=>xc(Ot,u,m)},e),ge=ct??new ci(et,$e,e),Ke=new Gr(et,{getIndex:()=>c,captureCurrent:()=>{if(T)return{kind:"stamp",stack:St(T)??[],label:`${g("stamp")}(${T.length})`};let u=v.path.slice(v.path.lastIndexOf("/")+1)||v.path;return{kind:"prefab",prefab:he(v),label:u.length>10?u.slice(0,9)+"…":u}},onActivateSlot:u=>{u.kind==="prefab"?(T=null,v=he(u.prefab),ae.setActivePath(v.path,!0)):T=St(u.stack),d==="inspect"||d==="pan"||d==="erase"||d==="paste"||d==="connect"?qe("brush"):Pe(),Me()}},e,V&&{thumb:Ln}),dt=new Ur({getDoc:()=>s,onJumpTo:(u,m,S)=>{yr(u,m,S)},onHighlightsChanged:()=>{G(!0),$?.hits()},onMutated:()=>Re(),onVisibility:u=>{u&&V?.layout.list!=="search"?V?.showList("search"):!u&&V?.layout.list==="search"&&V.showList(null)}},e);function Wn(){let u=be.getBoundingClientRect(),m=u.width||640,S=u.height||480,A=m/Math.max(4,F.zoom)*.5,I=S/Math.max(4,F.zoom)*.5;return{minX:Math.max(1,Math.floor(F.x-A)),maxX:Math.min(s.width,Math.ceil(F.x+A)),minY:Math.max(1,Math.floor(F.y-I)),maxY:Math.min(s.height,Math.ceil(F.y+I))}}function ma(){if(C&&w){let u=Wn();if(w.x>=u.minX&&w.x<=u.maxX&&w.y>=u.minY&&w.y<=u.maxY)return{x:Math.max(1,Math.min(s.width,Math.round(w.x))),y:Math.max(1,Math.min(s.height,Math.round(w.y))),z:s.z}}return{x:Math.max(1,Math.min(s.width,Math.round(F.x))),y:Math.max(1,Math.min(s.height,Math.round(F.y))),z:s.z}}function ba(){if(y)return{x:Math.max(1,Math.min(s.width,y.x)),y:Math.max(1,Math.min(s.height,y.y)),z:s.z,width:Math.max(1,Math.min(64,y.width)),height:Math.max(1,Math.min(64,y.height))};let{minX:u,maxX:m,minY:S,maxY:A}=Wn();if(m-u+1>64){let I=Math.max(1,Math.min(s.width,Math.round(F.x)));u=Math.max(1,Math.min(s.width-63,I-32)),m=Math.min(s.width,u+63)}if(A-S+1>64){let I=Math.max(1,Math.min(s.height,Math.round(F.y)));S=Math.max(1,Math.min(s.height-63,I-32)),A=Math.min(s.height,S+63)}return{x:u,y:S,z:s.z,width:Math.max(1,Math.min(64,m-u+1)),height:Math.max(1,Math.min(64,A-S+1))}}let Ue=new na({getDoc:()=>s,getIndex:()=>c,getActiveBrush:()=>he(v),getSelectedTile:()=>w?{...w}:null,isSelectedTileExplicit:()=>C,getControlTargetTile:()=>ma(),getSelectionRect:()=>y?{...y}:null,getViewportCaptureBounds:()=>ba(),onDocMutated:()=>Re(),onStateChanged:()=>{Pe(),G(!0)},onRequestVvFocus:()=>{$&&$.showInspector("live"),J&&(J=!1,Ce.classList.remove("wb2-right-collapsed"),Jt.setAttribute("aria-pressed","true")),ya("live_vv")},onJumpToTile:(u,m,S)=>{yr(u,m,S)},onOpenWorkspaceMap:async u=>{await Nt()&&(e.aborted||(await yn(u,1),ut()))},onAdoptVirtualDoc:async u=>{await Nt()&&(e.aborted||(wn(u),ut()))},isWorkspaceReadonly:()=>pe},e),ft=new ia(Ue,e),Ce=p("section","wb wb2"),En=p("strong","wb-title"),sr=p("span","wb2-chip mono"),Bt=It([["1","Z1"]],"1");Bt.className="wb2-z-select mono",Bt.setAttribute("aria-label","Z-Level"),Bt.onchange=()=>{let u=Number(Bt.value);Number.isFinite(u)&&vr(u)};let Pt=p("button","wb2-chip-btn",je("layers",14),p("span","",g("multiZPreview")));Pt.type="button",Pt.dataset.action="multiZPreview",Pt.title=g("multiZPreviewTip"),Pt.hidden=s.zLevels.length<=1,Pt.onclick=()=>{b=!b,b&&gr(),Pe(),G(!1),Me()};let Xe=p("button","wb2-dme-badge mono",g("dmeIndexing"));Xe.type="button",Xe.title=g("reindexDme"),Xe.onclick=()=>{In(!0)};let Tt=p("span","wb2-ro-badge mono");Tt.hidden=!0;let O=p("button","wb2-icon-btn",je("folder",15));O.type="button",O.dataset.action="switchWorkspace",O.title=g("switchWorkspace"),O.setAttribute("aria-label",g("switchWorkspace")),O.hidden=!!X.demo,O.onclick=()=>{br()};let Y=p("span","",g("saveMap")),se=p("button","wb2-cmd primary",je("save",15),Y);se.type="button",se.dataset.action="save",se.title=`${g("saveMap")} (Ctrl+S)`,se.onclick=()=>{_a()};let De=p("button","wb2-cmd",je("open",15),p("span","",g("openMap")));De.type="button",De.dataset.action="openMap",De.title=`${g("openMap")} (Ctrl+O)`,De.onclick=()=>Ca();let tt=p("button","wb2-cmd",je("new",15),p("span","",g("new")));tt.type="button",tt.dataset.action="newMap",tt.onclick=()=>Ns();let at=p("button","wb2-cmd",je("export",15),p("span","",g("exportDmm")));at.type="button",at.dataset.action="export",at.onclick=()=>wr();let kt=p("button","wb2-cmd wb2-live-btn",je("play",14),p("span","",g("liveMode")));kt.type="button",kt.dataset.action="live",kt.onclick=()=>Gc();let vt=p("button","wb2-icon-btn",je("expand",16));vt.type="button",vt.dataset.action="expand",vt.title=g("expand"),vt.onclick=()=>{Ce.classList.toggle("wb-focus"),vt.setAttribute("aria-pressed",String(Ce.classList.contains("wb-focus"))),G(!1),Me()};let jt=p("button","wb2-icon-btn",je("panelLeft",16));jt.type="button",jt.title=g("toggleLeft"),jt.onclick=()=>{ee=!ee,Ce.classList.toggle("wb2-left-collapsed",ee),jt.setAttribute("aria-pressed",String(!ee)),G(!1)};let Jt=p("button","wb2-icon-btn",je("panelRight",16));Jt.type="button",Jt.title=g("toggleRight"),Jt.onclick=()=>{J=!J,Ce.classList.toggle("wb2-right-collapsed",J),Jt.setAttribute("aria-pressed",String(!J)),G(!1)};let ga=p("header","wb2-topbar",p("div","wb2-top-left",jt,En,sr,Bt,Pt,Xe,Tt,O),p("div","wb2-top-right",De,tt,se,at,kt,vt,Jt)),or=[{id:"brush",icon:"brush",labelKey:"brush",key:"B"},{id:"line",icon:"line",labelKey:"line",key:"L"},{id:"connect",icon:"connect",labelKey:"connectTool",key:"C"},{id:"rect",icon:"rect",labelKey:"rect",key:"R"},{id:"rect_outline",icon:"rect_outline",labelKey:"rectOutline",key:""},{id:"fill",icon:"fill",labelKey:"fill",key:"F"},{id:"erase",icon:"erase",labelKey:"erase",key:"E"},{id:"select",icon:"select",labelKey:"selectBox",key:"S"},{id:"paste",icon:"paste",labelKey:"pasteSlot",key:"V"},...V?[{id:"move",icon:"moveObject",labelKey:"dk_tool_move",key:"M"}]:[],{id:"inspect",icon:"inspect",labelKey:"inspect",key:"I"},{id:"pan",icon:"pan",labelKey:"pan",key:"Space"}],pi=new Map,Ls=p("div","wb2-tgroup");for(let u of or){let m=p("button","wb2-tool-btn",je(u.icon,15));m.type="button",m.dataset.tool=u.id,m.title=`${g(u.labelKey)}${u.key?` (${u.key})`:""}`,m.setAttribute("aria-label",g(u.labelKey)),m.onclick=()=>{if(u.id==="paste"&&!L){Z(g("blockHint"));return}qe(u.id),Me()},pi.set(u.id,m),Ls.append(m)}let pn=p("button","wb2-tool-btn",je("undo",15));pn.type="button",pn.dataset.action="undo",pn.title=`${g("undo")} (Ctrl+Z)`,pn.onclick=()=>{s.undo()&&Re(),Me()};let hn=p("button","wb2-tool-btn",je("redo",15));hn.type="button",hn.dataset.action="redo",hn.title=`${g("redo")} (Ctrl+Y)`,hn.onclick=()=>{s.redo()&&Re(),Me()};let Xn=p("button","wb2-tool-btn",je("rotate",15));Xn.type="button",Xn.title=`${g("rotate")} (Q / R)`,Xn.onclick=()=>{Ea(),Me()};let Gn=p("button","wb2-tool-btn",je("mirrorH",15));Gn.type="button",Gn.title=`${g("mirrorH")} (H)`,Gn.onclick=()=>{kr("h"),Me()};let Yn=p("button","wb2-tool-btn",je("mirrorV",15));Yn.type="button",Yn.title=`${g("mirrorV")} (J)`,Yn.onclick=()=>{kr("v"),Me()};let An=p("button","wb2-chip-btn",g("pasteModeReplace"));An.type="button",An.hidden=!0,An.onclick=()=>{P=P==="replace"?"overlay":"replace",Pe()};let fn=p("button","wb2-chip-btn",je("smart",14),p("span","",g("smartReplace")));fn.type="button",fn.title=g("smartReplaceTip"),fn.onclick=()=>{h=!h,Pe(),Me()};let mn=p("button","wb2-chip-btn",je("grid",14),p("span","",g("grid")));mn.type="button",mn.title=`${g("grid")} (G)`,mn.onclick=()=>{f=!f,Pe(),G(!1),Me()};let Un=p("button","wb2-chip-btn",je("areaTint",14),p("span","",g("areaTint")));Un.type="button",Un.onclick=()=>{l.areaTint=!l.areaTint,l.areaLabels=l.areaTint,Pe(),Pi(),G(!1),Me()};let Lt=p("div","wb2-layer-popover");Lt.hidden=!0;let Wt=p("button","wb2-chip-btn",je("layers",14),p("span","",g("layerFilter")));Wt.type="button",Wt.onclick=u=>{u.stopPropagation(),Lt.hidden=!Lt.hidden,Wt.setAttribute("aria-pressed",String(!Lt.hidden)),Lt.hidden||Pi()};let Kn=p("button","wb2-chip-btn",je("search",14),p("span","",g("globalSearch")));Kn.type="button",Kn.title=`${g("globalSearch")} (Ctrl+F)`,Kn.onclick=()=>{dt.toggle(v.path)};let hi=p("button","wb2-chip-btn",je("lint",14),p("span","",g("lintMap")));hi.type="button",hi.dataset.action="lint",hi.onclick=()=>{Sa()};let qn=p("button","wb2-tool-btn",je("fit",15));qn.type="button",qn.dataset.action="fit",qn.title=`${g("fit")} (0)`,qn.onclick=()=>{ut(),Me()};let Bc=p("div","wb2-toolbar",Ls,p("span","wb2-sep"),p("div","wb2-tgroup",pn,hn),p("span","wb2-sep"),p("div","wb2-tgroup",Xn,Gn,Yn,An),p("span","wb2-sep"),p("div","wb2-tgroup",fn,mn,Un,Wt,Kn,hi,qn)),fi=p("div","wb2-connect-bar");fi.hidden=!0;function bn(){let u=[{id:"cable",labelKey:"connectKindCable"},{id:"pipe",labelKey:"connectKindPipe"},{id:"disposal",labelKey:"connectKindDisposal"}],m=p("div","wb2-connect-kinds");for(let q of u){let U=p("button","wb2-connect-kind",g(q.labelKey));U.type="button",U.setAttribute("aria-pressed",String(Ae===q.id)),U.onclick=()=>{Ae=q.id,bn(),yt(),G(!1),Me()},m.append(U)}let S=Be[Ae],A=Math.max(0,Math.min(S.length-1,Oe[Ae]??0));Oe[Ae]=A;let I=p("select","wb2-connect-preset mono");I.setAttribute("aria-label",g("connectPreset")),S.forEach((q,U)=>{let _e=q.label?`${q.label} (${q.basePath.split("/").slice(-2).join("/")})`:q.basePath;I.add(new Option(_e,String(U)))}),I.value=String(A),I.onchange=()=>{let q=Number(I.value)||0;Oe[Ae]=q;let U=S[q];Ae==="pipe"&&U?.pipingLayer&&(bt=U.pipingLayer),bn(),yt(),G(!1),Me()};let R=null;if(Ae==="pipe"){R=p("div","wb2-connect-layers",p("span","wb2-connect-lbl",g("connectLayer")));for(let q of[1,2,3,4,5]){let U=p("button","wb-pipe-pill"+(bt===q?" is-active":""),`L${q}`);U.type="button",U.onclick=()=>{bt=q,bn(),yt(),G(!1),Me()},R.append(U)}}let W=[p("span","wb2-connect-lbl",g("connectTool")),m,I];R&&W.push(R),W.push(p("span","wb2-connect-hint",g("connectHint"))),fi.replaceChildren(...W)}bn();let Jn=p("span","wb2-tab-badge mono","");Jn.hidden=!0;let mi=p("button","wb2-tab is-active",g("tabTypes")),bi=p("button","wb2-tab",g("tabPrefabs")),gi=p("button","wb2-tab",g("tabLint"),Jn);mi.type=bi.type=gi.type="button";let vi=p("div","wb2-side-pane wb2-prefabs-pane"),lr=p("div","wb2-side-pane wb2-lint-pane");vi.hidden=!0,lr.hidden=!0;let cr=u=>{ue=u,mi.classList.toggle("is-active",u==="types"),bi.classList.toggle("is-active",u==="prefabs"),gi.classList.toggle("is-active",u==="lint"),ae.root.hidden=u!=="types",vi.hidden=u!=="prefabs",lr.hidden=u!=="lint",u==="prefabs"&&gn(),u==="lint"&&Qn()};mi.onclick=()=>cr("types"),bi.onclick=()=>{cr("prefabs"),zs()},gi.onclick=()=>cr("lint");let Oc=p("aside","wb2-left",p("div","wb2-side-tabs",mi,bi,gi),ae.root,vi,lr),_s=p("div","wb2-resizer"),Cs=p("div","wb2-resizer wb2-right-resizer");Ic(_s,"--wb-left-w",210,460,1,e),Ic(Cs,"--wb-right-w",240,480,-1,e);let _t=p("canvas","wb2-minimap-canvas");_t.width=164,_t.height=164;let yi=p("button","wb2-minimap-toggle","−");yi.type="button",yi.title="Minimap";let va=p("div","wb2-minimap-bar",p("span","wb2-minimap-label",Xr(),p("span","mono","MAP")),yi);va.title=g("dragPanelTip");let Es=p("div","wb2-minimap",va,_t);yi.onclick=()=>{le=!le,_t.hidden=le,yi.textContent=le?"+":"−",le||G(!0)};let dr=!1,As=u=>{let m=_t.getBoundingClientRect();if(m.width<=0||m.height<=0)return;let S=Math.min(m.width/s.width,m.height/s.height),A=s.width*S,I=s.height*S,R=(m.width-A)*.5,W=(m.height-I)*.5,q=Math.max(0,Math.min(1,(u.clientX-m.left-R)/Math.max(1,A))),U=Math.max(0,Math.min(1,(u.clientY-m.top-W)/Math.max(1,I)));F.x=1+q*Math.max(0,s.width-1),F.y=1+(1-U)*Math.max(0,s.height-1),G(!1)};_t.addEventListener("pointerdown",u=>{u.button===0&&(dr=!0,_t.setPointerCapture(u.pointerId),As(u))},{signal:e}),_t.addEventListener("pointermove",u=>{dr&&As(u)},{signal:e}),_t.addEventListener("pointerup",()=>{dr=!1},{signal:e}),_t.addEventListener("pointercancel",()=>{dr=!1},{signal:e});let ur=p("div","wb2-viewport",be,Lt,dt.root,Es,Ke.root);ts(Es,va,ur,ch,e),ts(Ke.root,Ke.headEl,ur,dh,e);let wi=p("button","wb2-tab is-active",g("tabInspector")),pr=p("span","wb2-tab-badge mono","LIVE");pr.hidden=!0;let xi=p("button","wb2-tab",g("tabLiveVv"),pr);wi.type=xi.type="button",ft.vvPanelEl.hidden=!0;function ya(u){Ee=u,wi.classList.toggle("is-active",u==="inspector"),xi.classList.toggle("is-active",u==="live_vv"),ge.root.hidden=u!=="inspector",ft.vvPanelEl.hidden=u!=="live_vv",u==="live_vv"&&w&&Ue.ready&&Ue.inspectTile(w.x,w.y,s.z)}wi.onclick=()=>ya("inspector"),xi.onclick=()=>ya("live_vv");let Vc=p("aside","wb2-right",p("div","wb2-side-tabs",wi,xi),ge.root,ft.vvPanelEl),Is=p("div","wb2-workspace",Oc,_s,ur,ft.splitResizerEl,ft.splitPaneEl,Cs,Vc),Ds=p("span","wb2-stat mono","X 1 Y 1 Z 1"),wa=p("button","wb2-stat-btn","−"),ki=p("button","wb2-stat-btn mono","100%"),xa=p("button","wb2-stat-btn","+");wa.type=ki.type=xa.type="button",wa.onclick=()=>xr(1/1.25),xa.onclick=()=>xr(1.25),ki.onclick=()=>{F.zoom=32,yt(),G(!1)};let Si=p("span","wb2-stat wb2-backend mono",gt.backend.toUpperCase());Si.title=gt.backend==="webgl2"?g("backendWebgl2Tip"):g("backendCanvas2dTip");let hr=p("span","wb2-stat wb2-brush-stat mono",""),Qt=p("span","wb2-mod-pill","");Qt.hidden=!0;let ka=p("span","wb2-stat mono",""),Rs=p("span","wb2-stat mono",""),Hc=p("footer","wb2-statusbar",p("div","wb2-stat-group",Ds,p("div","wb2-zoom-ctrl",wa,ki,xa),Si),p("div","wb2-stat-group",Qt,hr),p("div","wb2-stat-group",ka,Rs)),$t=p("div","wb-nodme-banner");$t.setAttribute("role","status"),$t.hidden=!0;let Mi=p("button","wb-nodme-dismiss","×");Mi.type="button",Mi.title=g("noDmeBannerDismiss"),Mi.setAttribute("aria-label",g("noDmeBannerDismiss")),Mi.onclick=()=>{pa=!0,$t.hidden=!0,G(!1)};let fr=p("button","wb-mini-btn primary",je("folder",13),p("span","",g("switchWorkspace")));fr.type="button",fr.hidden=!!X.demo,fr.onclick=()=>{br()},$t.append(p("span","wb-nodme-pill mono",g("noDmeBannerTitle")),p("span","wb-nodme-msg",g("noDmeBannerBody")),fr,Mi);let Ot=V&&ct&&{desk:V,signal:e,atlas:et,tr:g,hotbar:Ke,tree:ae,inspector:ct,search:dt,state:()=>({doc:s,filter:l,camera:F,tool:d,clipboard:L,selection:y,lintDone:re,index:c,brush:v,stamp:T,tile:w,tileChosen:C,hover:M,readonly:pe,lint:Q,lintBusy:de,lintMissesEdits:s.dirty&&Os(s)&&!N,canSwitchProject:!X.demo&&!pe,draftFailed:o.draftFailed}),maps:()=>ie.list.map(u=>({id:u.id,name:un(u)||g("untitled"),path:u.doc?.path??u.note.path??"",dirty:ie.dirty(u),active:u===(ie.active??en),fixed:ie.list.length===1&&ie.replaceable(u)})),parts:{frame:Ce,connectBar:fi,zSelect:Bt,workspace:Is,viewport:ur,liveBar:ft.barEl,banner:$t,prefabs:vi,live:ft.vvPanelEl,splitSash:ft.splitResizerEl,split:ft.splitPaneEl,undo:pn,redo:hn,save:se,goLive:kt,rotate:Xn,mirrorH:Gn,mirrorV:Yn,pasteMode:An,smart:fn,grid:mn,areaTint:Un,layers:Wt,multiZ:Pt,minimap:_t,tools:pi},act:{mutated:()=>Re(),setTool:u=>qe(u),setBrush:u=>$e.onPickPrefab(u),pickOnce:()=>{z=!z,tn(),G(!1)},stampTile:(u,m)=>$e.onCopyTileStamp(u,m),copyTile:(u,m)=>{L=s.copyRegion(u,m,u,m),Pe(),ue==="prefabs"&&gn()},pasteAt:(u,m)=>{L&&s.pasteBlock(u,m,L,P,c)>0&&Re()},saveTile:(u,m)=>{Bs(s.copyRegion(u,m,u,m))},findAll:u=>dt.find(u,"exact"),openSearch:()=>dt.open(v.path),showInTypes:u=>{V.saveLayout({leftTab:"types",leftOpen:!0}),$?.relabel(),T=null,v=B(u),ae.revealPath(u),qe("brush")},openMap:(u,m)=>{oe=!0,ii(async()=>{await Nt()&&await yn(u,m?.z??1,m&&{centerX:m.x+m.width/2,centerY:m.y+m.height/2,zoom:32})})},showMap:u=>{let m=ie.list.find(S=>S.id===u);m&&(oe=!0,Dn(m))},closeMap:u=>{let m=ie.list.find(S=>S.id===u);m&&(oe=!0,ii(()=>Zc(m)))},openDialog:()=>Ca(),newDialog:()=>Ns(),exportDialog:()=>wr(),rescan:()=>{In(!0)},switchProject:()=>{br()},runLint:()=>{Sa()},clearLint:()=>{Q=[],re=!1,Ti(),Qn()},jump:(u,m,S)=>{V.showMap(),yr(u,m,S)},stepLevel:u=>{let m=s.zLevels[s.zLevels.indexOf(s.z)+u];m!==void 0&&vr(m)},zoom:u=>xr(u),zoomReset:()=>ki.click(),fit:()=>ut(),toggleLayers:u=>{let m=!u.some(S=>l.visible[S]);for(let S of u)l.visible[S]=m;Pi(),ge.refresh(),G(!0)},deselect:()=>{y=null,Pe(),G(!1)},selectTile:(u,m,S)=>{Ia(u,m),ct.select(S)},loadPrefabs:()=>{ue="prefabs",gn(),zs()},redraw:()=>G(!0)}};Ot||Ce.append(ga,Bc,fi,ft.barEl,$t,Is,Hc),r.replaceChildren(Ce);function Pi(){let u=p("div","wb2-lp-presets"),m=["all","structure","atmos","power","areas","playview"];for(let R of m){let W=p("button","wb-mini-btn",g(`preset_${R}`));W.type="button",W.onclick=()=>{l=Oo(R,l),Pi(),Pe(),G(!0)},u.append(W)}let S=p("div","wb2-lp-table");S.append(p("div","wb2-lp-head",p("span","",g("layerFilter")),p("span","",g("visibleCol")),p("span","",g("lockedCol"))));for(let R of zo){let W=ne("","checkbox");W.checked=l.visible[R],W.onchange=()=>{l.visible[R]=W.checked,G(!0),ge.refresh()};let q=ne("","checkbox");q.checked=l.locked[R],q.onchange=()=>{l.locked[R]=q.checked,ge.refresh()},S.append(p("div","wb2-lp-row",p("span","",g(`cat_${R}`)),W,q))}let A=p("div","wb2-lp-pipes");for(let R of[1,2,3,4,5]){let W=p("button","wb-pipe-pill"+(l.pipeLayers[R]?" is-active":""),`L${R}`);W.type="button",W.onclick=()=>{l.pipeLayers[R]=!l.pipeLayers[R],Pi(),G(!1)},A.append(W)}let I=p("button","wb-icon-mini","×");I.type="button",I.onclick=()=>{Lt.hidden=!0,Wt.setAttribute("aria-pressed","false")},Lt.replaceChildren(p("div","wb2-lp-top",p("strong","",g("layerFilter")),I),p("div","wb2-lp-sec-label",g("layerPreset")),u,S,p("div","wb2-lp-sec-label",g("pipeLayersLabel")),A)}document.addEventListener("pointerdown",u=>{!Lt.hidden&&!Lt.contains(u.target)&&!Wt.contains(u.target)&&(Lt.hidden=!0,Wt.setAttribute("aria-pressed","false"))},{signal:e});async function zs(){if(!X.demo)try{let u=await X.request("atelier/prefabs/list",{signal:e}),m=Array.isArray(u)?u:u?.prefabs;if(Array.isArray(m)){te=m,gn();return}}catch{}try{let u=localStorage.getItem(Ps);te=u?JSON.parse(u):[]}catch{te=[]}gn()}async function Bs(u=L){if(!u){Z(g("blockHint"),!0);return}let m=u.label||`Prefab ${u.width}x${u.height}`,S=V?await jc(m):prompt(g("prefabNamePrompt"),m);if(!S||!S.trim())return;let A={id:`pf-${Date.now()}-${Math.random().toString(36).slice(2,7)}`,name:S.trim(),width:u.width,height:u.height,created_at:Date.now(),tiles:u.tiles.map(R=>St(R))},I=!1;if(!X.demo)try{let R=await X.request("atelier/prefabs/save",{method:"POST",body:{id:A.id,name:A.name,width:A.width,height:A.height,tiles:A.tiles},signal:e}),W=R&&"prefab"in R&&R.prefab?R.prefab:R;W?.id&&(A.id=W.id,A.created_at=W.created_at??A.created_at),I=!0}catch{}if(te.unshift(A),!I)try{localStorage.setItem(Ps,JSON.stringify(te.slice(0,50)))}catch{}Z(g("prefabSaved")),gn()}function jc(u){return new Promise(m=>{let S=ne(u),A=At("dk_saveTile",Di("dk_save",[st("dk_name",S)],()=>{m(S.value),A.close()}));A.addEventListener("close",()=>m(void 0),{once:!0}),S.select()})}async function $c(u){if(!X.demo)try{await X.request("atelier/prefabs/delete",{method:"POST",body:{id:u},signal:e})}catch{}te=te.filter(m=>m.id!==u);try{localStorage.setItem(Ps,JSON.stringify(te.slice(0,50)))}catch{}Z(g("prefabDeleted")),gn()}function gn(){let u=p("button","primary wb-mini-btn","+ "+g("savePrefabBtn"));u.type="button",u.disabled=!L,u.onclick=()=>{Bs()};let m=p("div","wb2-prefab-list");if(!te.length)m.append(Ve(g("prefabsEmpty")));else for(let S of te){let A=p("button","wb-icon-mini danger","×");A.type="button",A.title=g("remove"),A.onclick=R=>{R.stopPropagation(),$c(S.id)};let I=p("div","wb2-prefab-card",p("div","wb2-prefab-info",p("strong","",S.name),Ut(`${S.width}×${S.height}`)),A);I.onclick=()=>{L={width:S.width,height:S.height,tiles:S.tiles.map(R=>St(R)),label:S.name},qe("paste"),Me()},m.append(I)}vi.replaceChildren(p("div","wb2-pane-head",u),m)}function Os(u){return!!(!X.demo&&u.path&&u.sha256&&!u.isMerged)}async function Sa(){if(de)return;let u=o,m=o.doc,S=[];de=!0,V?V.showList("problems"):cr("lint"),ee&&(ee=!1,Ce.classList.remove("wb2-left-collapsed")),Qn();try{if(N=!1,Os(m))try{S=(await X.request("atelier/dmm/lint",{method:"POST",body:{path:m.path,z:m.z,...c?.dme?{dme:c.dme}:{},max_issues:500},signal:e})).issues??[]}catch{N=!0,S=Ac(m,c)}else S=Ac(m,c);if(o!==u||o.doc!==m){u.doc===m&&Object.assign(u,{lint:S,lintDone:!0});return}Q=S,Ti(),re=!0}finally{de=!1,Qn()}}function Ti(){s.lintHighlights.clear();let u={info:1,warning:2,error:3};for(let m of Q){if(m.z!==s.z||!s.contains(m.x,m.y))continue;let S=s.tileIndex(m.x,m.y),A=s.lintHighlights.get(S),I=m.severity==="error"||m.severity==="warning"?m.severity:"info";(!A||u[I]>u[A])&&s.lintHighlights.set(S,I)}Q.length>0?(Jn.textContent=String(Q.length),Jn.hidden=!1):Jn.hidden=!0,G(!0)}function Qn(){if($){$.problems();return}let u=p("button","primary wb-mini-btn",de?g("lintRunning"):g("lintMap"));u.type="button",u.disabled=de,u.onclick=()=>{Sa()};let m=p("button","wb-mini-btn",g("clearHighlight"));m.type="button",m.disabled=Q.length===0,m.onclick=()=>{Q=[],Ti(),Qn()};let S=0,A=0,I=0;for(let q of Q)q.severity==="error"?S++:q.severity==="warning"?A++:I++;let R=Q.length===0?g("lintClean"):g("lintSummary").replace("{e}",String(S)).replace("{w}",String(A)).replace("{i}",String(I)),W=p("div","wb2-lint-list");for(let q of Q.slice(0,300)){let U=p("button",`wb2-lint-item sev-${q.severity}`,p("div","wb2-lint-top",Ut(`(${q.x},${q.y},Z${q.z})`),p("span","mono",q.code)),p("div","wb2-lint-msg",q.message));U.type="button",U.onclick=()=>{yr(q.x,q.y,q.z)},W.append(U)}lr.replaceChildren(p("div","wb2-pane-head",u,m),p("div","wb2-lint-summary mono",R),W)}async function In(u=!1){if(X.demo){$t.hidden=!0,Xe.textContent=g("dmeFallback"),vn();return}if(!u&&Cn&&Cn.types&&typeof Cn.types=="object"){let m=Cn;c=m,$t.hidden=!0,et.setIndex(m),Xe.textContent=g("dmeReady").replace("{n}",String(m.type_count??Object.keys(m.types).length)).replace("{ms}",String(m.parse_ms??0)),Xe.title=`${m.dme||".dme"} · ${g("reindexDme")}`,Xe.classList.add("is-ready"),Be=qr(m),bn(),vn();return}u&&(pa=!1),Xe.textContent=g("dmeIndexing");try{let m=await X.request("atelier/project/dmes",{signal:e});if(e.aborted)return;if(Array.isArray(m?.dmes)&&m.dmes.length===0){c=void 0,Cn=void 0,Xe.textContent=g("dmeFallback"),Xe.title=g("reindexDme"),Xe.classList.remove("is-ready"),$t.hidden=pa,vn(),G(!1);return}$t.hidden=!0}catch{}try{let m=await X.request("atelier/project/index",{query:u?{refresh:1}:void 0,signal:e});if(e.aborted)return;if(m&&m.types&&typeof m.types=="object"){c=m,Cn=m,$t.hidden=!0,et.setIndex(m),ge.clearTypeVarsCache(),Xe.textContent=g("dmeReady").replace("{n}",String(m.type_count??Object.keys(m.types).length)).replace("{ms}",String(m.parse_ms??0)),Xe.title=`${m.dme||".dme"} · ${g("reindexDme")}`,Xe.classList.add("is-ready"),Be=qr(m),Oe.cable=Math.min(Oe.cable,Math.max(0,Be.cable.length-1)),Oe.pipe=Math.min(Oe.pipe,Math.max(0,Be.pipe.length-1)),Oe.disposal=Math.min(Oe.disposal,Math.max(0,Be.disposal.length-1)),bt=Be.pipe[Oe.pipe]?.pipingLayer??bt,bn(),vn(),gt.invalidateAll(),G(!0);return}}catch{}e.aborted||(Xe.textContent=g("dmeFallback"),Xe.classList.remove("is-ready"),vn())}function vn(){let u=s.collectAllPaths();ae.setData(c,u),ae.setActivePath(v.path);let m=new Set(u);if(c?.types)for(let S of Object.keys(c.types))m.add(S);Ke.syncAvailablePaths(m),$?.sync()}async function mr(u){let m=await X.request("system/workspace",{method:"POST",body:{path:u},signal:e});return c=void 0,Cn=void 0,pa=!1,et.setIndex(void 0),ge.clearTypeVarsCache(),gt.invalidateAll(),m}async function br(u){try{let m=await ha({kind:"folder",title:g("switchWorkspace")},e);if(m===null)return Z(g("pickerUnavailable"),!0),!1;if(m.cancelled||!m.path)return!1;let S=await mr(m.path);return await In(!0),Z(g("workspaceSwitched").replace("{path}",S.workspace_root)),u?.(),!0}catch(m){return m instanceof DOMException&&m.name==="AbortError"||Z(m.message||g("error"),!0),!1}}function Vs(u){let m=ne("","file");m.accept=".dmm",m.multiple=!0,m.hidden=!0,m.addEventListener("cancel",()=>m.remove(),{once:!0}),m.onchange=async()=>{let S=Array.from(m.files??[]);if(m.remove(),S.length!==0)try{if(!await Nt())return;if(S.length===1){let A=S[0],I=await A.text(),R=Dr(I,A.name),W=lt.fromFullMap(R[0]);for(let q=1;q<R.length;q++)W.loadZLevel(R[q],{switchTo:!1,targetZ:R[q].z});W.switchZ(R[0].z),W.savedRevision=W.revision,wn(W),ut(),Z(`${A.name} (${s.width}×${s.height} · Z${s.z})`)}else{S.sort((R,W)=>ph(R.name,W.name));let A=await Promise.all(S.map(async R=>({name:R.name,text:await R.text()}))),I=lt.mergeParsedMaps(A);wn(I),ut(),Z(g("mergeOpenedToast").replace("{n}",String(S.length)).replace("{w}",String(s.width)).replace("{h}",String(s.height)).replace("{z}",String(s.zLevels.length)))}u?.()}catch(A){Z(A.message||g("error"),!0)}},document.body.append(m),m.click()}let Hs=new WeakMap;async function Li(u,m){return X.request("atelier/dmm/map",{method:"POST",body:{path:u,z:m},signal:e})}async function ei(u,m=s){if(m.hasZLoaded(u))return!0;if(!m.zLevels.includes(u)||X.demo)return!1;let S=Hs.get(m)??new Map;Hs.set(m,S);let A=S.get(u);if(A)return A;let I=m.zSources?.get(u),R=I?I.path:m.path,W=I?I.sourceZ:u;if(!R)return!1;let q=(async()=>{try{let U=await Li(R,W);return e.aborted||V&&!I&&m.sha256&&U.sha256!==m.sha256?!1:(I?m.loadZLevelPadded(U,u,!1):m.loadZLevel(U,{switchTo:!1,targetZ:u}),m===s&&G(!0),!0)}catch{return!1}finally{S.delete(u)}})();return S.set(u,q),q}function gr(){let u=s;if(!b||s.z<=1||X.demo)return;let m=s.z-1,S=s.z-2,A=s.zLevels.includes(m)&&!s.hasZLoaded(m),I=S>=1&&s.zLevels.includes(S)&&!s.hasZLoaded(S);!A&&!I||s.hasOpenspaceTurf(s.z)&&(A?ei(m).then(R=>{R&&u===s&&b&&s.z===m+1&&s.z>2&&s.zLevels.includes(S)&&!s.hasZLoaded(S)&&s.hasOpenspaceTurf(m)&&ei(S)}):I&&s.hasOpenspaceTurf(m)&&ei(S))}async function js(u){if(!(!u.zSources||u.zSources.size===0)){for(let m of u.zLevels)if(!u.hasZLoaded(m)&&!await ei(m,u))throw new Error(`Failed to load Z${m}`)}}async function yn(u,m=1,S){let A=V&&ie.byPath(u);if(A)await Dn(A);else{let I=await Li(u,m);if(e.aborted)return;let R=V&&ie.byPath(u);R?await Dn(R):wn(lt.fromFullMap(I))}e.aborted||s.path!==u||(S?(s.z!==m&&await vr(m),F.x=Math.max(1,Math.min(s.width,S.centerX)),F.y=Math.max(1,Math.min(s.height,S.centerY)),F.zoom=S.zoom??32,G(!0)):A||ut(),A||Z(`${u} (${s.width}×${s.height} · Z${s.z})`))}async function $s(u,m,S){if(u.length===0)return;if(u.length===1&&(!S||S.length===0)){await yn(u[0],1);return}let A=await X.request("atelier/dmm/merge",{method:"POST",body:{paths:u},signal:e});e.aborted||(wn(lt.fromMergedMap(A,m,S)),ut(),Z(g("mergeOpenedToast").replace("{n}",String(u.length)).replace("{w}",String(s.width)).replace("{h}",String(s.height)).replace("{z}",String(s.zLevels.length))))}async function vr(u){let m=s;if(s.hasZLoaded(u))s.switchZ(u);else if(!X.demo&&(s.zSources?.has(u)||s.path)){let S=await ei(u);if(e.aborted||m!==s)return;if(!S||!s.switchZ(u)){Z(g("error"),!0),Bt.value=String(s.z);return}}else return;gr(),dt.syncHighlightsForActiveZ(),Ti(),vn(),ge.refresh(),Ue.selectTile(w),Pe(),G(!0)}async function Nt(){return!!V||!s.dirty||await Mn(g("discard"),{danger:!0,signal:e})}function wn(u){if(V&&ie.active&&!ie.replaceable(o)){Pa(),xn(ie.add(u));return}ie.active&&ie.replace(o,u),xn(ie.active??ie.add(u))}let en;async function Dn(u){if(en=u,u===o&&ie.active){Ma("");return}u.doc||(Ma(un(u)),await Nc(u),(en===u||!en)&&Ma("")),!(e.aborted||en!==u||!u.doc||!ie.list.includes(u))&&(ie.active&&Pa(),xn(u),u.camera||ut())}function Ma(u){Ce.inert=!!u,$?.busy(u)}function Pa(){Zs(),clearTimeout(Fe),V&&ie.keep(o),Object.assign(o,{camera:{...F},selection:y,tile:w,tileChosen:C,multiZ:b,lint:Q,lintDone:re,hits:dt.memo()})}function xn(u){en=void 0,o=ie.active=u,s=u.doc,s.markAllDirty(),u.camera&&Object.assign(F,u.camera),b=u.multiZ,y=u.selection,w=u.tile??{x:Math.ceil(s.width/2),y:Math.ceil(s.height/2)},C=u.tileChosen,Q=u.lint,re=u.lintDone,u.hits?dt.recall(u.hits):dt.clearHighlights(),Ti(),$?.problems(),gt.invalidateAll(),vn(),ge.setTile(w),Ue.selectTile(w),Pe(),gr(),V&&ie.remember(),G(!0)}let Ta=new WeakMap;function Nc(u){let m=Ta.get(u)??Fc(u).finally(()=>Ta.delete(u));return Ta.set(u,m),m}async function Fc(u){let m=ie.drafts.read(u.id);try{let S=m?await La(m):lt.fromFullMap(await Li(u.note.path,u.note.z));if(e.aborted)return;u.doc=S,u.multiZ=S.zLevels.length>1,m&&Z(D(m.sha256!==S.sha256?"dk_fileChanged":"dk_editsBack",{name:un(u)}))}catch(S){if(e.aborted)return;m?At(un(u),p("p","",D("dk_draftKept")),p("p","muted",S.message),mt(Vt(g("exportDraft"),()=>Rc(u)))):Z(`${un(u)}: ${S.message}`,!0)}}async function La(u){if(!u.path||X.demo)return lt.fromDraft(u);let m=lt.fromFullMap(await Li(u.path,u.z||1));for(let S of jr(u))m.hasZLoaded(S)||m.loadZLevel(await Li(u.path,S),{switchTo:!1,targetZ:S});return m.applyDraftSnapshot(u),m}async function Zc(u){if(ie.dirty(u)){if(u!==o&&await Dn(u),e.aborted||u.doc&&u!==o)return;let S=await Wc(u);if(S==="save"&&await _a(),e.aborted||S==="cancel"||S==="save"&&ie.dirty(u))return}u===o&&(Zs(),clearTimeout(Fe));let m=ie.close(u);if(m&&m===ie.active){ie.remember(),V?.changed();return}m?.doc?xn(m):m&&await Dn(m),!e.aborted&&(ie.active||xn(ie.add(lt.createStarterStation(),!0)),o.camera||ut())}function Wc(u){let{doc:m}=u,S=m?.path&&m.sha256&&!m.isMerged&&!pe&&!X.demo;return _c(un(u)||g("untitled"),m?D("dk_tilesChanged",{n:m.totalChangedTiles}):D("dk_unsaved"),m&&D(S?"dk_saveAndClose":"dk_download"))}async function yr(u,m,S){let A=s;S!==s.z&&await vr(S),A===s&&(F.x=u,F.y=m,F.zoom=Math.max(F.zoom,32),w={x:u,y:m},C=!0,ge.setTile(w),Ue.selectTile(w),yt(),G(!0))}async function _a(){let u=o,m=o.doc;if(!u.saving){if(pe||m.isLiveSnapshot||!m.path||!m.sha256||m.isMerged||X.demo){wr();return}if(!m.dirty){Z(g("saveNoChanges"));return}u.saving=se.disabled=!0;try{let S=m.tilesNow(),A=m.buildSavePayload({sanitize:x,pruneUnusedKeys:k,dme:c?.dme}),I=await X.request("atelier/dmm/save",{method:"POST",body:A,signal:e});if(e.aborted)return;m.markSaved(I.sha256,S),u.touched=!0,ie.keep(u),V&&ie.remember(),Pe(),ge.refresh(),G(!0),Z(g("saveSuccess").replace("{path}",I.path).replace("{n}",String(I.edited_tiles)))}catch(S){S.status===409?(Z(g("saveConflict"),!0),u===o&&wr(g("saveConflict"))):Z(S.message||g("error"),!0)}finally{u.saving=!1,se.disabled=o.saving}}}async function Xc(u){if(X.demo||!u.path||!u.sha256||u.isMerged){!X.demo&&u.isMerged&&await js(u),fa(`${ar(u)}.dmm`,u.serializeTgm());return}let m=u.buildExportFullPayload({sanitize:x,pruneUnusedKeys:k,dme:c?.dme}),S=await fetch("/api/v1/atelier/dmm/export-full",{method:"POST",cache:"no-store",credentials:"same-origin",signal:e,body:JSON.stringify(m),headers:{"Content-Type":"application/json",Accept:"application/octet-stream",...X.token&&{Authorization:"Bearer "+X.token},...X.bridgeToken&&{"X-DMRun-Token":X.bridgeToken}}});if(S.status===401&&X.onUnauthorized(),S.status===409)throw new Error(g("saveConflict"));if(!S.ok){let I=await S.json().catch(()=>({}));throw new Error(I.error??`HTTP ${S.status}`)}let A=await S.blob();fa(`${ar(u)}.dmm`,A)}function Ca(){let u=ne("","search");u.placeholder=g("openMapFilter");let m=p("div","wb2-modal-list"),S=p("div","wb2-modal-preview muted",g("loading")),A=It([["1","Z1"]],"1"),I=p("button","primary",g("openFullMap"));I.type="button",I.disabled=!0;let R="",W=0,q=[],U=[],_e=p("div","stack");_e.hidden=!0,_e.style.gap="6px",_e.style.padding="8px 10px",_e.style.borderRadius="7px",_e.style.border="1px solid var(--bd)",_e.style.background="var(--s2)";let Te=p("div","stack");Te.hidden=!0,Te.style.gap="6px",Te.style.padding="9px 10px",Te.style.borderRadius="7px",Te.style.border="1px solid color-mix(in srgb, var(--tl) 42%, var(--bd))",Te.style.background="var(--s2)";let nt=ne("","file");nt.accept=".json";let Rn=Vt(g("browseLocalDmm"),async()=>{if(!X.demo){let xe=await ha({kind:"file",extensions:["dmm"],title:g("browseLocalDmm")},e);if(xe!==null){if(xe.cancelled||!xe.path||!await Nt()||!Ge.open||e.aborted)return;if(xe.in_workspace&&xe.relative_path){await yn(xe.relative_path,1),Ge.close();return}let ke=await mr(xe.path);if(await In(!0),ke.relative_path){await yn(ke.relative_path,1),Z(g("workspaceSwitched").replace("{path}",ke.workspace_root)),Ge.close();return}}}Vs(()=>Ge.close())},"wb2-open-browse-btn");Rn.prepend(je("open",15));let wt=Vt(g("mergeLocalFiles"),()=>{Vs(()=>Ge.close())});wt.prepend(je("layers",15));let Ct=X.demo?null:Vt(g("switchWorkspace"),async()=>{await br(()=>{R="",U.length=0,Et(),eo(),Da()})});Ct?.prepend(je("folder",15));let Ge=At(g("openMap"),mt(Rn,wt,Ct),_e,p("div","wb2-open-grid",p("div","stack",u,m),p("div","stack",S,st("Z-Level",A),I,p("hr","wb2-hr"),st(g("importDraftJson"),nt))),Te);Ge.classList.add("wb-dialog","wb2-open-dialog");let Sr=async xe=>{R=xe,I.disabled=!0,S.textContent=g("loading");try{let ke=await X.request("atelier/dmm/summary",{query:{path:xe,z:1},wrap:"summary",signal:e});if(!Ge.open||R!==xe)return;A.replaceChildren(...ke.z_levels.map(it=>new Option(`Z${it}`,String(it))));let Ne=p("img","wb2-open-minimap");Ne.src=`data:image/png;base64,${ke.minimap_png_base64}`,S.replaceChildren(Ne,p("div","mono",`${ke.width} × ${ke.height} · ${ke.z_levels.length} Z`)),I.disabled=!1}catch(ke){S.textContent=ke.message||g("error")}},Et=()=>{if(U.length===0){Te.hidden=!0,Te.replaceChildren();return}Te.hidden=!1;let xe=p("button","wb-mini-btn",g("mergeClear"));xe.type="button",xe.onclick=()=>{U.length=0,Et(),ti()};let ke=p("button","primary wb-mini-btn",g("mergeOpenBtn").replace("{n}",String(U.length)));ke.type="button",ke.onclick=async()=>{if(U.length!==0&&await Nt()&&!(!Ge.open||e.aborted)){ke.disabled=!0;try{await $s([...U]),Ge.close()}catch(Ze){Z(Ze.message||g("error"),!0),ke.disabled=!1}}};let Ne=p("div","",p("strong","",g("mergeQueueTitle")),p("div","row",xe,ke));Ne.style.display="flex",Ne.style.alignItems="center",Ne.style.justifyContent="space-between",Ne.style.gap="8px",Ne.style.flexWrap="wrap";let it=p("div","stack");it.style.gap="4px",it.style.maxHeight="156px",it.style.overflowY="auto",U.forEach((Ze,Je)=>{let xt=p("span","wb2-chip mono",`Z${Je+1}`);xt.style.flex="none";let Yt=p("span","mono",Ze);Yt.title=Ze,Yt.style.flex="1",Yt.style.minWidth="0",Yt.style.overflow="hidden",Yt.style.textOverflow="ellipsis",Yt.style.whiteSpace="nowrap",Yt.style.fontSize="11px";let Ai=p("button","wb-icon-mini","↑");Ai.type="button",Ai.title=g("moveUpShort"),Ai.disabled=Je===0,Ai.onclick=()=>{if(Je<=0)return;let Ra=U[Je-1];U[Je-1]=U[Je],U[Je]=Ra,Et(),ti()};let Ii=p("button","wb-icon-mini","↓");Ii.type="button",Ii.title=g("moveDownShort"),Ii.disabled=Je===U.length-1,Ii.onclick=()=>{if(Je>=U.length-1)return;let Ra=U[Je+1];U[Je+1]=U[Je],U[Je]=Ra,Et(),ti()};let Mr=p("button","wb-icon-mini danger","×");Mr.type="button",Mr.title=g("remove"),Mr.onclick=()=>{U.splice(Je,1),Et(),ti()};let Sn=p("div","",xt,Yt,Ai,Ii,Mr);Sn.style.display="flex",Sn.style.alignItems="center",Sn.style.gap="5px",Sn.style.padding="3px 6px",Sn.style.borderRadius="5px",Sn.style.background="var(--sf)",Sn.style.border="1px solid var(--bd)",it.append(Sn)}),Te.replaceChildren(Ne,it)},ti=()=>{q.length&&m.replaceChildren(...q.map(xe=>{let ke=p("button","file-choice"+(xe.path===R?" current":""),xe.path);ke.type="button",ke.style.flex="1",ke.style.minWidth="0",ke.onclick=()=>{for(let Je of m.querySelectorAll("button.file-choice"))Je.classList.toggle("current",Je===ke);Sr(xe.path)},ke.ondblclick=()=>{R||(R=xe.path),I.click()};let Ne=U.indexOf(xe.path),it=p("button","wb-mini-btn mono"+(Ne>=0?" primary-ghost":""),Ne>=0?`Z${Ne+1} ✓`:g("mergeAddZ"));it.type="button",it.title=g("mergeAddZTip"),it.setAttribute("aria-pressed",String(Ne>=0)),it.style.flex="none",it.onclick=Je=>{Je.stopPropagation();let xt=U.indexOf(xe.path);xt>=0?U.splice(xt,1):U.length<32&&U.push(xe.path),Et(),ti()};let Ze=p("div","",ke,it);return Ze.style.display="flex",Ze.style.alignItems="center",Ze.style.gap="4px",Ze}))},eo=async()=>{if(X.demo){_e.hidden=!0;return}try{let xe=await X.request("atelier/dmm/stations",{signal:e});if(!Ge.open)return;let ke=xe?.stations??[];if(ke.length===0){_e.hidden=!0,_e.replaceChildren();return}_e.hidden=!1;let Ne=p("div","");Ne.style.display="flex",Ne.style.flexWrap="wrap",Ne.style.gap="6px",Ne.style.maxHeight="112px",Ne.style.overflowY="auto";for(let Ze of ke){let Je=p("span","wb2-chip mono",Ze.files.length>1?`${Ze.files.length} files · ${Ze.z_levels_hint}Z`:`${Ze.z_levels_hint}Z`),xt=p("button","wb-mini-btn",p("strong","",Ze.name),Je);xt.type="button",xt.title=`${Ze.json_path}
${Ze.files.join(`
`)}`,xt.style.display="inline-flex",xt.style.alignItems="center",xt.style.gap="6px",xt.onclick=async()=>{if(await Nt()&&!(!Ge.open||e.aborted)){xt.disabled=!0;try{await $s(Ze.files,Ze.name,Ze.z_names),Ge.close()}catch(Yt){Z(Yt.message||g("error"),!0),xt.disabled=!1}}},Ne.append(xt)}let it=p("div","wb2-lp-sec-label",g("stationPresetsTitle"));_e.replaceChildren(it,Ne)}catch{_e.hidden=!0}},Da=async()=>{if(X.demo){q=[],m.replaceChildren(Ve(g("noAssets")));return}try{let xe=await X.request("atelier/dmm/list",{query:{q:u.value.trim(),limit:500},wrap:"files",signal:e});if(!Ge.open)return;if(q=xe,!xe.length){m.replaceChildren(Ve(g("noMatchingTypes")));return}ti(),!R&&xe[0]&&(m.querySelector("button.file-choice")?.classList.add("current"),Sr(xe[0].path))}catch(xe){q=[],m.replaceChildren(Ve(xe.message||g("error")))}};u.oninput=()=>{clearTimeout(W),W=window.setTimeout(()=>{Da()},150)},I.onclick=async()=>{if(R&&await Nt()&&!(!Ge.open||e.aborted)){I.disabled=!0;try{await yn(R,Number(A.value)||1),Ge.close()}catch(xe){Z(xe.message||g("error"),!0),I.disabled=!1}}},nt.onchange=async()=>{let xe=nt.files?.[0];if(xe)try{let ke=JSON.parse(await xe.text());if(ke.format!=="dmrun-world-doc-v2")throw new Error(g("invalid_draft"));if(!await Nt()||!Ge.open||e.aborted)return;let Ne=V&&ke.path?ie.byPath(ke.path):void 0;if(Ne){if(await Dn(Ne),s!==Ne.doc)return;for(let Ze of jr(ke))if(!await ei(Ze))throw new Error(`Z${Ze}: ${g("error")}`);s.applyDraftSnapshot(ke)}else{let Ze=await La(ke);if(e.aborted)return;wn(Ze),ut()}let it=s.totalChangedTiles;Re(),Z(`${g("resume")} (${it})`),Ge.close()}catch(ke){Z(ke.message||g("invalid_draft"),!0)}},Ge.addEventListener("close",()=>clearTimeout(W),{once:!0}),eo(),Da()}function Ns(){let u=Pr(64,1,512),m=Pr(64,1,512),S=Pr(1,1,16),A=ne("/turf/open/space"),I=ne("/area/space"),R=ne("");R.placeholder="maps/custom_station.dmm",A.className=I.className=R.className="mono";let W=Vt(g("browse"),async()=>{let U=R.value.trim().split(/[\\/]/).at(-1)||"custom_station.dmm",_e=nt=>/\.dmm$/i.test(nt)?nt:`${nt}.dmm`,Te=await ha({kind:"save_file",extensions:["dmm"],default_name:_e(U),title:g("newMapTitle")},e);if(Te===null){Z(g("pickerUnavailable"),!0);return}if(!(Te.cancelled||!Te.path)){if(Te.in_workspace&&Te.relative_path)R.value=_e(Te.relative_path);else if(await Mn(g("switchWorkspaceForSave").replace("{path}",Te.path),{signal:e})){if(e.aborted)return;let nt=await mr(_e(Te.path));await In(!0),nt.relative_path&&(R.value=_e(nt.relative_path)),Z(g("workspaceSwitched").replace("{path}",nt.workspace_root))}}}),q=At(g("newMapTitle"),Di(g("createAndOpen"),[Ba(st(g("width"),u),st(g("height"),m)),st(g("zLevelsCount"),S),Ba(st(g("turfDefault"),A),st(g("areaDefault"),I)),!X.demo&&!pe&&st(g("saveToWorkspace"),mt(R,W))],async()=>{if(!await Nt()||!q.open||e.aborted)return;let U=Math.max(1,Math.min(512,Math.floor(u.valueAsNumber||32))),_e=Math.max(1,Math.min(512,Math.floor(m.valueAsNumber||32))),Te=Math.max(1,Math.min(16,Math.floor(S.valueAsNumber||1))),nt=A.value.trim()||"/turf/open/space",Rn=I.value.trim()||"/area/space",wt=pe?"":za(R.value);wt&&!X.demo&&!pe?(await X.request("atelier/dmm/create",{method:"POST",body:{path:wt,width:U,height:_e,z_levels:Te,turf:nt,area:Rn,tgm:!0},signal:e}),await yn(wt,1)):(wn(lt.createBlank(U,_e,Te,nt,Rn)),ut()),q.close()}),Vt(g("demoStation"),async()=>{await Nt()&&(!q.open||e.aborted||(wn(lt.createStarterStation()),ut(),q.close()))}));q.classList.add("wb-dialog")}function wr(u){let m=o,S=o.doc,A=ne("","checkbox");A.checked=x,A.onchange=()=>{x=A.checked};let I=ne("","checkbox");I.checked=k,I.onchange=()=>{k=I.checked};let R=null,W=pe||S.isLiveSnapshot?p("div","wb-ro-export-note",S.isLiveSnapshot?Se()?"当前为实机拉回的虚拟快照，仅支持导出 .dmm 或通过「推送到实机」写入运行内存，不会覆盖服务器原图。":"This is a virtual live snapshot. Export as .dmm or push edits to live VM memory; workspace files on disk are never overwritten.":Se()?"当前服务器工作区已开启「生产服只读保护」，禁止直接写盘覆盖仓库地图。请点击下方「导出 .dmm」下载本地，或使用「推送到实机」修改运行内存。":"Production Read-Only Workspace protection is enabled. Direct disk saves are disabled to keep the server git repo clean; export .dmm locally or Push to Live."):null;if(!X.demo&&!pe&&!S.isLiveSnapshot&&(!S.path||!S.sha256||S.isMerged)){let U=ne(S.suggestedSavePath||`_maps/${ar(S)}.dmm`);U.className="mono",U.placeholder="_maps/merged_station.dmm";let _e=ne("","checkbox"),Te=wt=>/\.dmm$/i.test(wt)?wt:`${wt}.dmm`,nt=Vt(g("browse"),async()=>{let wt=U.value.trim().split(/[\\/]/).at(-1)||`${ar(S)}.dmm`,Ct=await ha({kind:"save_file",extensions:["dmm"],default_name:Te(wt),title:g("saveMergedWorkspace")},e);if(Ct===null){Z(g("pickerUnavailable"),!0);return}if(!(Ct.cancelled||!Ct.path)){if(Ct.in_workspace&&Ct.relative_path)U.value=Te(Ct.relative_path);else if(await Mn(g("switchWorkspaceForSave").replace("{path}",Ct.path),{signal:e})){if(e.aborted)return;let Ge=await mr(Te(Ct.path));await In(!0),Ge.relative_path&&(U.value=Te(Ge.relative_path)),Z(g("workspaceSwitched").replace("{path}",Ge.workspace_root))}}}),Rn=Vt(g("saveMergedBtn"),async()=>{let wt=za(U.value);if(!wt){Z(g("saveMergedPathHint"),!0);return}let Ct=Te(wt);await js(S);let Ge=S.tilesNow(),Sr=S.serializeTgm(),Et=await X.request("atelier/dmm/save-merged",{method:"POST",body:{path:Ct,content:Sr,overwrite:_e.checked},signal:e});e.aborted||(S.path=Et.path,S.sha256=Et.sha256,S.zSources=void 0,S.displayTitle=void 0,S.suggestedSavePath=Et.path,S.markSaved(Et.sha256,Ge),m.touched=!0,ie.keep(m),V&&ie.remember(),Pe(),ge.refresh(),G(!0),Z(g("saveMergedSuccess").replace("{path}",Et.path).replace("{z}",String(Et.z_levels.length))),q.close())},"primary");R=p("div","stack",st(g("saveMergedWorkspace"),mt(U,nt)),p("label","check",_e,g("saveMergedOverwrite")),mt(Rn),p("hr","wb2-hr")),R.style.gap="8px"}let q=At(g("export"),u?p("div","wb-feedback",u):null,W,R,p("label","check",A,g("sanitizeOnSave")),p("label","check",I,g("pruneKeysOnSave")),mt(Vt(g("exportDmm"),async()=>{await Xc(S),q.close()},R?"":"primary"),Vt(g("exportDraft"),()=>{Dc(S),q.close()})));q.classList.add("wb-dialog")}function Gc(){let u=window.__dmrunLiveMapping;if(u?.open){u.open({doc:s,camera:F});return}ft.toggleBar()}function ut(){let u=be.getBoundingClientRect(),m=u.width||640,S=u.height||480;F.x=s.width/2+.5,F.y=s.height/2+.5;let A=Math.min(m*.92/s.width,S*.92/s.height);F.zoom=Math.max(4,Math.min(64,A)),yt(),G(!0)}function xr(u,m,S){let A=be.getBoundingClientRect(),I=Math.max(4,Math.min(192,F.zoom*u));if(I!==F.zoom){if(m!==void 0&&S!==void 0&&A.width>0&&A.height>0){let R=m-(A.left+A.width/2),W=S-(A.top+A.height/2),q=F.x+R/F.zoom,U=F.y-W/F.zoom;F.zoom=I,F.x=q-R/I,F.y=U+W/I}else F.zoom=I;yt(),G(!1)}}function qe(u){d=u,Ce.dataset.tool=u,z=!1,fi.hidden=u!=="connect",u==="connect"&&bn(),Pe(),G(!1)}function Ea(){if(d==="paste"&&L){L=Go(L,c),G(!1),Pe();return}if(T){T=T.map(S=>Ni(S,c)),Pe(),G(!1);return}let u=rt(v,"dir")??c?.types[v.path]?.dir??2,m={1:4,4:2,2:8,8:1,5:6,6:10,10:9,9:5}[u]??2;v={...he(v),vars:[...v.vars.filter(S=>S.key!=="dir"),{key:"dir",value:String(m)}]},Pe(),G(!1)}function kr(u){if(d==="paste"&&L){L=u==="h"?Yo(L,c):Uo(L,c),G(!1),Pe();return}if(T){T=T.map(m=>u==="h"?Or(m,c):Vr(m,c)),Pe(),G(!1);return}v=u==="h"?Or(v,c):Vr(v,c),Pe(),G(!1)}function _i(u,m){return s.contains(u,m)?T?s.setTileStack(u,m,T):s.paintPrefab(u,m,v,h||Aa?"replace_same":"add",c,l):!1}let Aa=!1;function Ia(u,m){w={x:u,y:m},C=!0,ge.setTile(w),Ue.selectTile(w),G(!1)}function Yc(u,m){let S=[B("/turf/open/space"),B("/area/space")],A=s.getStack(u,m);return!A||S.some(I=>We(I,l))?!1:s.setTileStack(u,m,[...A.filter(I=>I.kind!=="turf"&&I.kind!=="area"&&We(I,l,c?.types[I.path])),...S])}function Uc(u,m){if(!Ot||T)return!1;let S=s.getStack(u,m);if(!S)return!1;let A=v.kind==="turf"||v.kind==="area"?S.findIndex(W=>W.kind===v.kind):er(Ot,u,m),I=S[A];if(!I||We(I,l,c?.types[I.path]))return!1;let R=W=>W.kind==="turf"||W.kind==="area";return R(I)!==R(v)?!1:s.setTileStack(u,m,S.map((W,q)=>he(q===A?v:W)))}function Fs(u,m,S){if(s.contains(u,m)){if(S){let A=St(s.getStack(u,m));if(!A)return;T=A,Z(`${g("stamp")} (${u}, ${m})`)}else{let A=s.pickTopVisible(u,m,l,c);if(!A)return;T=null,v=A,ae.revealPath(A.path)}d==="erase"||d==="inspect"||d==="pan"||d==="paste"||d==="connect"?qe("brush"):Pe(),G(!1)}}function Re(){gr(),Pe(),ge.refresh(),ft.documentChanged(),K(),G(!0)}let j=null,Xt=new Map,Gt=null;function Zs(){Ci(),Gt=M=null,Xt.clear(),Ks()}function Ci(){j&&["brush","erase_free","move","move_area"].includes(j.kind)&&s.commitBatch(),j=null}function Kc(u,m){let S={pointerId:u.pointerId,startX:m.x,startY:m.y,lastX:m.x,lastY:m.y,startClientX:u.clientX,startClientY:u.clientY,startCamX:F.x,startCamY:F.y,moved:!1};if(d==="select"){j={...S,kind:"move_area",area:y};return}if(!Ot||!s.contains(m.x,m.y))return;let A=ct?.chosen,I=A?.x===m.x&&A.y===m.y&&Ws(m,A.index)?A.index:er(Ot,m.x,m.y);Ot.act.selectTile(m.x,m.y,I),Ws(m,I)&&(j={...S,kind:"move",grabbed:{...m,z:s.z,index:I},lastAt:Xs(u)})}function Ws({x:u,y:m},S){let A=s.getStack(u,m)?.[S],I=A&&c?.types[A.path];return!!(A&&A.kind!=="area"&&pt(A,l,I)&&!We(A,l,I))}function qc(u,m,S){let A=Xs(m),I=u.lastAt,R=u.nudge??{x:0,y:0};if(u.lastAt=A,m.shiftKey){if(u.nudgeFrom??={x:I.x-R.x/32,y:I.y-R.y/32},u.nudge={x:Math.round((A.x-u.nudgeFrom.x)*32),y:Math.round((A.y-u.nudgeFrom.y)*32)},u.nudge.x===R.x&&u.nudge.y===R.y)return}else{if(u.nudgeFrom=void 0,!s.contains(S.x,S.y)||S.x===u.lastX&&S.y===u.lastY)return;[u.lastX,u.lastY]=[S.x,S.y]}s.abortBatch(),s.beginBatch("move");let W=rc(s,u.grabbed,{x:u.lastX,y:u.lastY});W&&(u.nudge&&ac(s,W,u.nudge,c),Ot.act.selectTile(W.x,W.y,W.index),Re())}function Xs(u){return{x:F.x+u.clientX/F.zoom,y:F.y-u.clientY/F.zoom}}function Jc(u,m){let S=u.area,A=sc(s,S,{x:m.x-u.startX,y:m.y-u.startY});A.x===(u.shift?.x??0)&&A.y===(u.shift?.y??0)||(u.shift=A,s.abortBatch(),s.beginBatch("move_area"),oc(s,S,A,s.z,l,c),y={...S,x:S.x+A.x,y:S.y+A.y},Ia(y.x,y.y),Re())}function Qc(u){s.abortBatch(),u.area&&(y=u.area),u.grabbed&&Ot.act.selectTile(u.grabbed.x,u.grabbed.y,u.grabbed.index),Re()}function Gs(u,m){let S=gt.screenToTile(u,m,F),A=be.getBoundingClientRect();if(S.x===1&&S.y===1&&A.width>0&&A.height>0&&Math.hypot(F.x-1,F.y-1)>1.5){let I=(u-(A.left+A.width/2))/F.zoom,R=(A.top+A.height/2-m)/F.zoom;return{x:Math.floor(F.x+I+.5),y:Math.floor(F.y+R+.5)}}return S}be.addEventListener("contextmenu",u=>u.preventDefault(),{signal:e}),be.addEventListener("wheel",u=>{u.preventDefault();let m=Math.pow(1.0018,-u.deltaY);xr(m,u.clientX,u.clientY)},{passive:!1,signal:e}),be.addEventListener("pointerdown",u=>{if(Me(),Xt.set(u.pointerId,u),Xt.size===2){Ci();let[I,R]=Array.from(Xt.values());Gt={dist:Math.hypot(I.clientX-R.clientX,I.clientY-R.clientY)||1,zoom:F.zoom,midX:(I.clientX+R.clientX)/2,midY:(I.clientY+R.clientY)/2};return}be.setPointerCapture(u.pointerId);let m=Gs(u.clientX,u.clientY);if(M=s.contains(m.x,m.y)?m:null,u.button===1||u.button===2||u.button===0&&(H||d==="pan")){j={pointerId:u.pointerId,kind:"pan",startX:m.x,startY:m.y,lastX:m.x,lastY:m.y,startClientX:u.clientX,startClientY:u.clientY,startCamX:F.x,startCamY:F.y,moved:!1};return}if(u.button!==0)return;if($?.held==="replace"){Uc(m.x,m.y)&&Re(),Ia(m.x,m.y);return}if($?.held==="delete"&&u.altKey){Yc(m.x,m.y)&&Re();return}if(Aa=!!($?.strong&&u.altKey),_||z||$?.held==="pick"||u.altKey&&!Aa){z=!1,Fs(m.x,m.y,u.shiftKey),tn();return}if(E||$?.held==="delete"){u.ctrlKey||u.metaKey?j={pointerId:u.pointerId,kind:"erase_rect",startX:m.x,startY:m.y,lastX:m.x,lastY:m.y,startClientX:u.clientX,startClientY:u.clientY,startCamX:F.x,startCamY:F.y,moved:!1}:(s.beginBatch("quick_erase"),s.eraseTopVisible(m.x,m.y,l,c)&&Re(),j={pointerId:u.pointerId,kind:"erase_free",startX:m.x,startY:m.y,lastX:m.x,lastY:m.y,startClientX:u.clientX,startClientY:u.clientY,startCamX:F.x,startCamY:F.y,moved:!1}),G(!1);return}if(d==="inspect"){s.contains(m.x,m.y)&&(w={x:m.x,y:m.y},C=!0,ge.setTile(w),Ue.selectTile(w),G(!1));return}let S=y&&m.x>=y.x&&m.x<y.x+y.width&&m.y>=y.y&&m.y<y.y+y.height;if(V&&(d==="move"||d==="select"&&S)){Kc(u,m);return}if(d==="connect"){j={pointerId:u.pointerId,kind:"connect",startX:m.x,startY:m.y,lastX:m.x,lastY:m.y,startClientX:u.clientX,startClientY:u.clientY,startCamX:F.x,startCamY:F.y,moved:!1,connectPoints:s.contains(m.x,m.y)?[{x:m.x,y:m.y}]:[]},G(!1);return}if(d==="paste"){L&&s.contains(m.x,m.y)&&(w={x:m.x,y:m.y},C=!0,ge.setTile(w),Ue.selectTile(w),s.pasteBlock(m.x,m.y,L,P,c)>0&&Re());return}if(d==="fill"){if(!s.contains(m.x,m.y))return;w={x:m.x,y:m.y},C=!0,ge.setTile(w),Ue.selectTile(w);let I=s.getStack(m.x,m.y);if(!I)return;let R=T?"turf":v.kind,W=R==="area"?I.find(U=>U.kind==="area")?.path:I.find(U=>U.kind==="turf")?.path,q=Ko(s,m.x,m.y,U=>U?(R==="area"?U.find(Te=>Te.kind==="area")?.path:U.find(Te=>Te.kind==="turf")?.path)===W:!1);if(q.length>0){s.beginBatch("fill");let U=0;for(let _e of q)_i(_e.x,_e.y)&&U++;s.commitBatch(),U>0&&Re()}return}if(d==="select"){j={pointerId:u.pointerId,kind:"select",startX:m.x,startY:m.y,lastX:m.x,lastY:m.y,startClientX:u.clientX,startClientY:u.clientY,startCamX:F.x,startCamY:F.y,moved:!1},y={x:m.x,y:m.y,width:1,height:1},G(!1);return}if(d==="erase"){j={pointerId:u.pointerId,kind:"erase_rect",startX:m.x,startY:m.y,lastX:m.x,lastY:m.y,startClientX:u.clientX,startClientY:u.clientY,startCamX:F.x,startCamY:F.y,moved:!1},G(!1);return}let A=d==="line"||d==="brush"&&u.shiftKey?"line":d==="rect"||d==="brush"&&(u.ctrlKey||u.metaKey)?"rect":d==="rect_outline"?"rect_outline":"brush";A==="brush"&&(s.beginBatch("paint"),s.contains(m.x,m.y)&&(w={x:m.x,y:m.y},C=!0,ge.setTile(w),Ue.selectTile(w)),_i(m.x,m.y)&&Re()),j={pointerId:u.pointerId,kind:A,startX:m.x,startY:m.y,lastX:m.x,lastY:m.y,startClientX:u.clientX,startClientY:u.clientY,startCamX:F.x,startCamY:F.y,moved:!1},G(!1)},{signal:e}),be.addEventListener("pointermove",u=>{if(Xt.has(u.pointerId)&&Xt.set(u.pointerId,u),Gt&&Xt.size===2){let[I,R]=Array.from(Xt.values()),W=Math.hypot(I.clientX-R.clientX,I.clientY-R.clientY)||1,q=(I.clientX+R.clientX)/2,U=(I.clientY+R.clientY)/2,_e=Math.max(4,Math.min(192,Gt.zoom*(W/Gt.dist))),Te=q-Gt.midX,nt=U-Gt.midY;F.zoom=_e,F.x-=Te/F.zoom,F.y+=nt/F.zoom,Gt.midX=q,Gt.midY=U,yt(),G(!1);return}let m=Gs(u.clientX,u.clientY),S=s.contains(m.x,m.y)?m:null,A=M?.x!==S?.x||M?.y!==S?.y;if(M=S,!j||j.pointerId!==u.pointerId){A&&(yt(),G(!1));return}if(Math.hypot(u.clientX-j.startClientX,u.clientY-j.startClientY)>4&&(j.moved=!0),j.kind==="pan"){F.x=j.startCamX-(u.clientX-j.startClientX)/F.zoom,F.y=j.startCamY+(u.clientY-j.startClientY)/F.zoom,G(!1);return}if(j.kind==="move"){qc(j,u,m);return}if(!(m.x===j.lastX&&m.y===j.lastY)){if(j.kind==="move_area"){[j.lastX,j.lastY]=[m.x,m.y],Jc(j,m);return}if(j.kind==="brush"){let I=Fi(j.lastX,j.lastY,m.x,m.y),R=!1;for(let W of I)_i(W.x,W.y)&&(R=!0);j.lastX=m.x,j.lastY=m.y,R?Re():G(!1);return}if(j.kind==="erase_free"){let I=Fi(j.lastX,j.lastY,m.x,m.y),R=!1;for(let W of I)s.eraseTopVisible(W.x,W.y,l,c)&&(R=!0);j.lastX=m.x,j.lastY=m.y,R?Re():G(!1);return}if(j.lastX=m.x,j.lastY=m.y,j.kind==="connect"){if(j.connectHorizFirst===void 0&&(m.x!==j.startX||m.y!==j.startY)&&(j.connectHorizFirst=Math.abs(m.x-j.startX)>=Math.abs(m.y-j.startY)),u.shiftKey)j.connectPoints=ls(j.startX,j.startY,m.x,m.y,j.connectHorizFirst).filter(I=>s.contains(I.x,I.y));else{let I=j.connectPoints?.length?j.connectPoints:[{x:j.startX,y:j.startY}];j.connectPoints=Dl(I,m.x,m.y).filter(R=>s.contains(R.x,R.y))}yt(),G(!1);return}if(j.kind==="select"){let I=Math.max(1,Math.min(j.startX,j.lastX)),R=Math.min(s.width,Math.max(j.startX,j.lastX)),W=Math.max(1,Math.min(j.startY,j.lastY)),q=Math.min(s.height,Math.max(j.startY,j.lastY));y={x:I,y:W,width:R-I+1,height:q-W+1}}yt(),G(!1)}},{signal:e});let Ys=(u,m)=>{if(Xt.delete(u.pointerId),Xt.size<2&&(Gt=null),!j||j.pointerId!==u.pointerId)return;let S=j;if(Ci(),m){Pe(),G(!1);return}if(S.kind==="move_area"&&!S.shift&&(S.kind="select",y={x:S.startX,y:S.startY,width:1,height:1}),S.kind==="pan"){u.button===2&&!S.moved&&d==="paste"?qe("brush"):u.button===2&&!S.moved&&s.contains(S.startX,S.startY)&&$?.menuAt({x:S.startX,y:S.startY},u.clientX,u.clientY);return}if(S.kind==="brush"||S.kind==="erase_free"||S.kind==="move"||S.kind==="move_area"){Pe(),G(!0);return}if(S.kind==="line"){let A=Fi(S.startX,S.startY,S.lastX,S.lastY);s.beginBatch("line");let I=0;for(let R of A)_i(R.x,R.y)&&I++;s.commitBatch(),s.contains(S.lastX,S.lastY)&&(w={x:S.lastX,y:S.lastY},C=!0,ge.setTile(w),Ue.selectTile(w)),I>0?Re():G(!1);return}if(S.kind==="connect"){let A=S.connectPoints?.length?S.connectPoints:[{x:S.startX,y:S.startY}],I=Rt();Hl(s,A,I,c)>0?(w={x:A[A.length-1].x,y:A[A.length-1].y},C=!0,ge.setTile(w),Ue.selectTile(w),Re()):G(!1);return}if(S.kind==="rect"||S.kind==="rect_outline"){let A=Hr(S.startX,S.startY,S.lastX,S.lastY,S.kind==="rect");s.beginBatch(S.kind);let I=0;for(let R of A)_i(R.x,R.y)&&I++;s.commitBatch(),s.contains(S.lastX,S.lastY)&&(w={x:S.lastX,y:S.lastY},C=!0,ge.setTile(w),Ue.selectTile(w)),I>0?Re():G(!1);return}if(S.kind==="erase_rect"){let A=s.eraseRect(S.startX,S.startY,S.lastX,S.lastY,l,c);s.contains(S.lastX,S.lastY)&&(w={x:S.lastX,y:S.lastY},C=!0,ge.setTile(w),Ue.selectTile(w)),A>0?Re():G(!1);return}if(S.kind==="select"&&y){let A=y.x,I=y.y,R=y.x+y.width-1,W=y.y+y.height-1;L=s.copyRegion(A,I,R,W),w={x:A,y:I},C=!0,ge.setTile(w),Ue.selectTile(w),Pe(),ue==="prefabs"&&gn(),Z(Us(L)),G(!1)}};function Us({width:u,height:m}){return V?Sc(V.keys,u,m):g("clipboardReady").replace("{w}",String(u)).replace("{h}",String(m))}be.addEventListener("pointerup",u=>Ys(u,!1),{signal:e}),be.addEventListener("pointercancel",u=>Ys(u,!0),{signal:e}),be.addEventListener("pointerleave",()=>{j||(M=null,yt(),G(!1))},{signal:e}),window.addEventListener("keydown",u=>{if(V&&(!V.onMap||Ce.inert||document.querySelector("dialog[open]")))return;let m=u.ctrlKey||u.metaKey;if((j?.kind==="move"||j?.kind==="move_area")&&u.key!=="Shift"&&u.key!=="Escape"&&Ci(),m&&u.key.toLowerCase()==="s"){u.preventDefault(),_a();return}if(m&&u.key.toLowerCase()==="f"){u.preventDefault(),dt.open(v.path);return}if(m&&u.key.toLowerCase()==="o"){u.preventDefault(),Ca();return}if(!(hh(u.target)&&!/^F\d+$/.test(u.key))&&!$?.keydown(u)){if(u.key==="Alt"){!_&&!$?.strong&&(_=!0,tn(),G(!1));return}if(u.code==="Space"){u.preventDefault(),H||(H=!0,Ce.classList.add("wb2-panning"));return}if(!m&&u.key.toLowerCase()==="x"&&!u.repeat){E=!0,tn(),G(!1);return}if(m){let S=u.key.toLowerCase();if(S==="z"&&!u.shiftKey)u.preventDefault(),s.undo()&&Re();else if(S==="y"||S==="z"&&u.shiftKey)u.preventDefault(),s.redo()&&Re();else if(S==="c")u.preventDefault(),y?(L=s.copyRegion(y.x,y.y,y.x+y.width-1,y.y+y.height-1),Z(Us(L)),Pe()):w&&(L=s.copyRegion(w.x,w.y,w.x,w.y),Pe());else if(S==="x"){if(u.preventDefault(),y){let A=y.x,I=y.y,R=A+y.width-1,W=I+y.height-1;L=s.copyRegion(A,I,R,W),s.eraseRect(A,I,R,W,l,c),Re()}}else S==="v"&&L&&(u.preventDefault(),qe("paste"));return}if(u.key>="1"&&u.key<="9"){u.preventDefault(),Ke.selectSlot(Number(u.key)-1);return}if(u.key==="["){u.preventDefault(),Ke.stepPage(-1);return}if(u.key==="]"){u.preventDefault(),Ke.stepPage(1);return}switch(u.key.toLowerCase()){case"b":qe("brush");break;case"l":qe("line");break;case"c":qe("connect");break;case"r":d==="paste"||u.shiftKey?Ea():qe("rect");break;case"f":qe("fill");break;case"e":qe("erase");break;case"s":qe("select");break;case"v":L&&qe("paste");break;case"i":qe("inspect");break;case"m":V&&qe("move");break;case"p":{let S=M??w;S&&Fs(S.x,S.y,u.shiftKey);break}case"q":Ea();break;case"h":kr("h");break;case"j":kr("v");break;case"g":f=!f,Pe(),G(!1);break;case"0":ut();break;case"delete":case"backspace":y&&(u.preventDefault(),s.eraseRect(y.x,y.y,y.x+y.width-1,y.y+y.height-1,l,c)>0&&Re());break;case"escape":if(z)z=!1,tn();else if(j){let S=j;(S.kind==="move"||S.kind==="move_area")&&Qc(S),Ci()}else dt.isOpen?dt.close():Lt.hidden?d==="paste"?qe("brush"):y?y=null:Ce.classList.contains("wb-focus")&&vt.click():(Lt.hidden=!0,Wt.setAttribute("aria-pressed","false"));G(!1);break}}},{signal:e}),window.addEventListener("keyup",u=>{$?.keyup(u),u.key==="Alt"?(_=!1,tn(),G(!1)):u.code==="Space"?(H=!1,Ce.classList.remove("wb2-panning")):u.key.toLowerCase()==="x"&&(E=!1,tn(),G(!1))},{signal:e}),window.addEventListener("blur",Ks,{signal:e});function Ks(){_=!1,E=!1,H=!1,$?.release(),Ce.classList.remove("wb2-panning"),tn(),G(!1)}function ed(){if(!M&&!j)return{hover:null,ghost:null};if((_||z||$?.held==="pick")&&M)return{hover:{x:M.x,y:M.y,color:"pick"},ghost:{points:[M],valid:!0,mode:"pick"}};if(j){if(j.kind==="line"){let u=Fi(j.startX,j.startY,j.lastX,j.lastY);return{hover:M?{x:M.x,y:M.y,color:"hover"}:null,ghost:{points:u,valid:!0,mode:"line",prefabs:T??[v]}}}if(j.kind==="connect"){let u=j.connectPoints?.length?j.connectPoints:[{x:j.startX,y:j.startY}],m=Rt(),S=ds(u,m,c),A=S.length?[S[Math.floor(S.length/2)]]:void 0;return{hover:M?{x:M.x,y:M.y,color:"hover"}:null,ghost:{points:u,valid:!0,mode:"line",prefabs:A}}}if(j.kind==="rect"||j.kind==="rect_outline"){let u=Hr(j.startX,j.startY,j.lastX,j.lastY,j.kind==="rect");return{hover:M?{x:M.x,y:M.y,color:"hover"}:null,ghost:{points:u,valid:!0,mode:"rect",prefabs:T??[v]}}}if(j.kind==="erase_rect"){let u=Hr(j.startX,j.startY,j.lastX,j.lastY,!0);return{hover:M?{x:M.x,y:M.y,color:"delete"}:null,ghost:{points:u,valid:!0,mode:"erase"}}}if(j.kind==="select")return{hover:M?{x:M.x,y:M.y,color:"select"}:null,ghost:null}}if(!M)return{hover:null,ghost:null};if(E||$?.held==="delete"||d==="erase")return{hover:{x:M.x,y:M.y,color:"delete"},ghost:{points:[M],valid:!0,mode:"erase"}};if(d==="paste"&&L)return{hover:{x:M.x,y:M.y,color:"hover"},ghost:{points:[M],valid:!0,mode:"paste",block:{width:L.width,height:L.height,tiles:L.tiles}}};if(d==="connect"){let u=Rt(),m=ds([M],u,c);return{hover:{x:M.x,y:M.y,color:"hover"},ghost:{points:[M],valid:!0,mode:"place",prefabs:m.length?[m[0]]:void 0}}}return d==="brush"||d==="line"||d==="rect"||d==="rect_outline"?{hover:{x:M.x,y:M.y,color:"hover"},ghost:{points:[M],valid:!0,mode:"place",prefabs:T??[v]}}:{hover:{x:M.x,y:M.y,color:d==="inspect"?"select":"hover"},ghost:null}}function td(){let u=document.documentElement.dataset.theme==="light",{hover:m,ghost:S}=ed(),A=y??(w?{x:w.x,y:w.y,width:1,height:1}:null),I=gt.render(s,{camera:F,filter:l,grid:f,lightTheme:u,neutral:!!V,multiZPreview:b&&s.zLevels.length>1,selection:A,hover:m,ghost:S});I&&!le&&!_t.parentElement?.hidden&&gt.renderMinimap(_t,s,F,I.cssW,I.cssH,!!V),yt()}function tn(){if($){let u=_||z||$.held==="pick"?"pick":E||$.held==="delete"?"erase":"";u?Ce.dataset.mod=u:delete Ce.dataset.mod,$.status();return}_?(Qt.hidden=!1,Qt.className="wb2-mod-pill is-pick",Qt.textContent=`ALT · ${g("eyedropper")}`,Ce.dataset.mod="pick"):E?(Qt.hidden=!1,Qt.className="wb2-mod-pill is-erase",Qt.textContent=`X · ${g("quickErase")}`,Ce.dataset.mod="erase"):(Qt.hidden=!0,delete Ce.dataset.mod)}function kn(u,m){u.textContent!==m&&(u.textContent=m)}function yt(){$?.status();let u=M??w;kn(Ds,u?`X ${u.x}  Y ${u.y}  Z ${s.z}`:`${s.width}×${s.height} Z${s.z}`),kn(ki,`${Math.round(F.zoom/32*100)}%`),kn(Si,gt.backend.toUpperCase());let m=gt.backend==="webgl2"?g("backendWebgl2Tip"):g("backendCanvas2dTip");if(Si.title!==m&&(Si.title=m),d==="connect"){let I=Rt(),R=I.kind==="pipe"?` · L${I.pipingLayer}`:"";kn(hr,`CONNECT(${I.kind.toUpperCase()}) · ${I.basePath}${R}`)}else if(T)kn(hr,`${g("stamp")} (${T.length} atoms)`);else{let I=rt(v,"dir")??c?.types[v.path]?.dir??2,R=uh[I]??"";kn(hr,`${v.path}${R?` ${R}`:""} · ${h?"SMART":"ADD"}`)}let S=s.totalChangedTiles;kn(ka,S>0?`${S} Δ`:g("editedBadge")+": 0"),ka.classList.toggle("has-edits",S>0);let A=et.getStats();kn(Rs,`${A.sheetsLoaded} DMI · ${A.spritesCached} spr${A.pending?` · ${A.pending}…`:""}`)}function Pe(){let u=s.dirty;document.documentElement.dataset.worldDirty=Ce.dataset.dirty=String(u);let m=s.displayTitle?s.displayTitle:s.path?s.path.split(/[\\/]/).at(-1):g("untitled");En.textContent=m,En.title=s.path??s.displayTitle??g("untitled"),sr.textContent=`${s.width}×${s.height}`;let S=s.zLevels.map(R=>`${R}:${s.zNames?.get(R)??""}`),A=Array.from(Bt.options).map(R=>`${R.value}:${R.dataset.zname??""}`);S.join(",")!==A.join(",")&&Bt.replaceChildren(...s.zLevels.map(R=>{let W=s.zNames?.get(R),q=new Option(W?`Z${R} · ${W}`:`Z${R}`,String(R));return W&&(q.dataset.zname=W),q})),Bt.value=String(s.z),Pt.hidden=s.zLevels.length<=1,Pt.setAttribute("aria-pressed",String(b)),pn.disabled=!s.canUndo,hn.disabled=!s.canRedo;for(let[R,W]of pi)W.setAttribute("aria-pressed",String(R===d)),R==="paste"&&(W.disabled=!L);fn.setAttribute("aria-pressed",String(h)),mn.setAttribute("aria-pressed",String(f)),Un.setAttribute("aria-pressed",String(l.areaTint)),An.hidden=!L,An.textContent=P==="replace"?g("pasteModeReplace"):g("pasteModeOverlay");let I=pe||s.isLiveSnapshot;s.isLiveSnapshot?(Tt.hidden=!1,Tt.classList.add("is-snapshot"),Tt.textContent=Se()?"实机快照 · 仅导出":"LIVE SNAPSHOT · EXPORT ONLY",Tt.title=Se()?`来源：实机 Z${s.liveZ??1} 起点 (${s.liveOriginX}, ${s.liveOriginY})，不会污染服务器磁盘`:`Virtual snapshot from live Z${s.liveZ??1} origin (${s.liveOriginX}, ${s.liveOriginY}); export-only`):pe?(Tt.hidden=!1,Tt.classList.remove("is-snapshot"),Tt.textContent=Se()?"只读保护 · 仅导出":"READ-ONLY · EXPORT ONLY",Tt.title=Se()?"生产服工作区只读保护已启用：禁止覆盖服务器磁盘地图，仅支持导出 .dmm 与实时推送":"Workspace read-only guard active: disk writes blocked, export .dmm or push live edits"):Tt.hidden=!0,Y.textContent=I?g("exportDmm"):g("saveMap"),se.title=I?`${g("exportDmm")} (Ctrl+S)`:`${g("saveMap")} (Ctrl+S)`,O.hidden=!!X.demo||pe,se.classList.toggle("is-dirty",u),kt.setAttribute("aria-pressed",String(ft.isOpen||Ue.active)),kt.classList.toggle("is-live-ready",Ue.ready),kt.classList.toggle("is-live-booting",Ue.phase==="booting"),pr.hidden=!Ue.ready,tn(),yt(),$?.sync()}let qs=new ResizeObserver(()=>G(!0));qs.observe(be),window.addEventListener("resize",()=>G(!0),{signal:e}),be.addEventListener("webglcontextrestored",()=>G(!0),{signal:e});let Js=new MutationObserver(()=>G(!1));Js.observe(document.documentElement,{attributes:!0,attributeFilter:["data-theme"]});let nd=()=>{let u=(m,S)=>{let A=m.querySelector("span");A&&(A.textContent=S)};u(Pt,g("multiZPreview")),Pt.title=g("multiZPreviewTip"),O.title=g("switchWorkspace"),O.setAttribute("aria-label",g("switchWorkspace")),u(De,g("openMap")),De.title=`${g("openMap")} (Ctrl+O)`,u(tt,g("new")),u(at,g("exportDmm")),u(kt,g("liveMode")),vt.title=g("expand"),jt.title=g("toggleLeft"),Jt.title=g("toggleRight"),u(fn,g("smartReplace")),fn.title=g("smartReplaceTip"),u(mn,g("grid")),mn.title=`${g("grid")} (G)`,u(Un,g("areaTint")),u(Wt,g("layerFilter")),u(Kn,g("globalSearch")),Kn.title=`${g("globalSearch")} (Ctrl+F)`,u(hi,g("lintMap")),pn.title=`${g("undo")} (Ctrl+Z)`,hn.title=`${g("redo")} (Ctrl+Y)`,Xn.title=`${g("rotate")} (Q / R)`,Gn.title=`${g("mirrorH")} (H)`,Yn.title=`${g("mirrorV")} (J)`,qn.title=`${g("fit")} (0)`,mi.textContent=g("tabTypes"),bi.textContent=g("tabPrefabs"),gi.replaceChildren(g("tabLint"),Jn),wi.textContent=g("tabInspector"),xi.replaceChildren(g("tabLiveVv"),pr),c?(Xe.textContent=g("dmeReady").replace("{n}",String(c.type_count??Object.keys(c.types).length)).replace("{ms}",String(c.parse_ms??0)),Xe.title=`${c.dme||".dme"} · ${g("reindexDme")}`):X.demo&&(Xe.textContent=g("dmeFallback")),bn(),ue==="lint"&&Qn(),ft.refreshLocale(),Pe(),$?.relabel()};window.addEventListener("dmrun-studio-lang-changed",nd,{signal:e}),e.addEventListener("abort",()=>{ie.active&&Pa(),V&&ie.remember(),clearTimeout(Fe),cancelAnimationFrame(zt),qs.disconnect(),Js.disconnect(),gt.dispose(),et.dispose()},{once:!0}),$=Ot&&Mc(Ot),V&&n?xn(o):(w={x:Math.ceil(s.width/2),y:Math.ceil(s.height/2)},C=!1),vn(),ge.setTile(w),Ue.selectTile(w),Pe();let Ei=V||t||s.dirty?void 0:ie.drafts.ids().find(u=>!ie.list.some(m=>m.id===u&&m.doc)),Qs=Ei===void 0?void 0:ie.drafts.read(Ei);Qs&&Ei!==void 0&&ii(async()=>{if(await Mn(g("draftRecovered"),{signal:e})){if(e.aborted)return;let u=await La(Qs);if(e.aborted)return;xn(ie.restore(Ei,u)),ut(),u.path&&Z(`${u.path} (${s.width}×${s.height} · Z${s.z})`),Re()}else e.aborted||ie.drafts.drop(Ei)}),In(!1),X.demo||X.request("studio/info",{signal:e}).then(u=>{if(e.aborted)return;let m=!!u?.info?.workspace_readonly;m!==pe&&(pe=m,Pe())}).catch(()=>{}),t&&!X.demo?ii(()=>yn(t.path,t.z,{centerX:t.x+t.width/2,centerY:t.y+t.height/2,zoom:32})):oe||en||(a&&!ie.active?ii(async()=>{await Dn(a),!(e.aborted||ie.active||en&&en!==a)&&(xn(ie.add(lt.createStarterStation(),!0)),ut())}):!n||!o.camera?requestAnimationFrame(()=>ut()):requestAnimationFrame(()=>G(!0)))}function Ic(r,e,t,n,i,a){let o=0,s=0,c=null,l=!1;r.addEventListener("pointerdown",h=>{if(h.button!==0||(c=r.closest(".wb2"),!c))return;l=!0,o=h.clientX;let f=i===1?r.previousElementSibling:r.nextElementSibling;s=f?f.getBoundingClientRect().width:260,r.setPointerCapture(h.pointerId),r.classList.add("is-dragging")},{signal:a}),r.addEventListener("pointermove",h=>{if(!l||!c)return;let f=(h.clientX-o)*i,b=Math.max(t,Math.min(n,Math.round(s+f)));c.style.setProperty(e,`${b}px`)},{signal:a});let d=()=>{l=!1,r.classList.remove("is-dragging")};r.addEventListener("pointerup",d,{signal:a}),r.addEventListener("pointercancel",d,{signal:a})}ni.mount=zc;typeof window<"u"&&(window.__dmrunWorld={mount:zc});})();
//! Built-in procedural 32x32 pixel-art sprite library for DMRun World Studio 2.0.
//! Provides original, zero-dependency, lazy-initialized SS13-style pixel art
//! whenever no workspace `.dme`/`.dmi` asset is loaded (or a sheet fails to load).
