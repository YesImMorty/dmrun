"use strict";(()=>{function ls(r){let e=r.trim();if(/^[a-z][a-z0-9+.-]+:\/\//i.test(e)&&!/^[a-z]:/i.test(e))return e;let t=e.replaceAll("\\","/").replace(/^\/\/\?\/UNC\//i,"//").replace(/^\/\/\?\/(?=[a-z]:\/)/i,"");return(t.startsWith("//")?"/":"")+t.replace(/\/{2,}/g,"/")}var un=document.currentScript,{action:Nt,addMessages:vf,api:Z,area:yf,badge:wf,btn:xf,buildApiUrl:kf,buildAtelierImageUrl:Sf,copy:Mf,disclosure:Tf,el:u,field:tt,form:Yi,grid:cs,HttpError:Lf,imports:Pf,input:te,modal:zt,mono:Qt,muted:Oe,numeric:$r,panel:_f,poll:Cf,row:yt,run:pn,scoped:Ef,segment:Af,select:Bt,stack:If,t:P,toast:N,toggle:Df,withBridgeToken:Rf,withBrowse:zf}=un.services;function ei(r,e={}){return e.signal?.aborted?Promise.resolve(!1):new Promise(t=>{let i=!1,n=h=>{i||(i=!0,t(h))},a=u("button","",e.cancelLabel||P("cancel"));a.type="button",a.dataset.confirmCancel="true";let o=u("button",e.danger?"danger":"primary",e.confirmLabel||P("confirm"));o.type="button",o.dataset.confirmOk="true";let s=u("p","confirm-modal-msg",r),l=u("div","row confirm-modal-actions",a,o),c=zt(e.title||"confirm",s,l);c.classList.add("confirm-modal"),c.dataset.confirmModal="true";let d=()=>{n(!1),c.open&&c.close()};e.signal?.addEventListener("abort",d,{once:!0}),a.onclick=()=>{n(!1),c.close()},o.onclick=()=>{n(!0),c.close()},c.addEventListener("cancel",()=>n(!1),{once:!0}),c.addEventListener("close",()=>{e.signal?.removeEventListener("abort",d),n(!1)},{once:!0}),(e.danger?a:o).focus()})}function Io(r){if(!r||r.length>1024)return;let e=/^list\s*\(([^()]*)\)$/i.exec(r.trim());if(!e)return;let t=e[1].split(",");if(![9,12,16,20].includes(t.length)||t.some(n=>!n.trim()))return;let i=t.map(Number);if(i.every(Number.isFinite))return i.length<=12?[i[0],i[1],i[2],0,i[3],i[4],i[5],0,i[6],i[7],i[8],0,0,0,0,1,i[9]??0,i[10]??0,i[11]??0,0]:(i.length===16&&i.push(0,0,0,0),i)}function Do(r,e){for(let t=0;t<r.length;t+=4){let i=r[t],n=r[t+1],a=r[t+2],o=r[t+3];for(let s=0;s<4;s++)r[t+s]=i*e[s]+n*e[s+4]+a*e[s+8]+o*e[s+12]+255*e[s+16]}}var Ro=[2,1,4,8],ds=[2,1,4,8,6,10,5,9];function zo(r,e,t,i){return r+i*e+t}function Bo(r,e,t,i){return{x:r%e*t,y:Math.floor(r/e)*i,width:t,height:i}}var Gd="__builtin__/",Vt="__builtin__/turfs",De="__builtin__/objs",Ki="__builtin__/pipes",Zn="__builtin__/mobs";var Vo={black:"#1a1e24",white:"#e8eef5",red:"#e05252",crimson:"#dc2646",green:"#3dd67a",lime:"#5ce668",blue:"#4a9eff",cyan:"#4cc9f0",aqua:"#4cc9f0",yellow:"#f2c94c",gold:"#f2c94c",orange:"#f2943c",amber:"#e6a832",purple:"#a66cff",violet:"#a66cff",pink:"#f279b8",magenta:"#e65cd0",teal:"#2ca6a4",gray:"#8a96a6",grey:"#8a96a6",silver:"#b8c4d2",brown:"#9e6d47"},Oo={NORTH:1,SOUTH:2,EAST:4,WEST:8,NORTHEAST:5,SOUTHEAST:6,NORTHWEST:9,SOUTHWEST:10},Xd=new Set([1,2,4,5,6,8,9,10]),Zo=["space","floor_iron","floor_dark","floor_white","floor_plating","floor_engine","floor_hazard","floor_catwalk",...Array.from({length:16},(r,e)=>`wall-${e}`),...Array.from({length:16},(r,e)=>`rwall-${e}`)],Wo=["grille","window","window_reinforced","window_spawner","lattice","catwalk","airlock","airlock_command","airlock_engineering","airlock_medical","airlock_security","airlock_external","airlock_glass","airlock_command_glass","airlock_engineering_glass","airlock_medical_glass","airlock_security_glass","airlock_external_glass","firedoor","computer","computer_comms","computer_crew","computer_sec","computer_eng","chair","chair_office",...Array.from({length:16},(r,e)=>`table-${e}`),"light","closet","closet_command","closet_engineering","closet_medical","closet_security","crate","apc","airalarm","firealarm","vending","bed","smes","power_terminal","vent_pump","vent_scrubber","disposal_bin","decal_hazard","decal_blue","decal_teal","decal_red","decal_amber","landmark","landmark_start","spawner"],Go=["human","human_command","human_medical","human_eng","human_sec"],Ud=new Set(Zo),Yd=new Set(Wo),Kd=new Set(Go),hn=new Map;function hi(r){return typeof r=="string"&&r.startsWith(Gd)}function Xo(r,e){return hi(r)?r===Vt?Ud.has(e)||e.startsWith("space:"):r===De?Yd.has(e):r===Ki?e.startsWith("cable:")||e.startsWith("pipe:")||e.startsWith("disposal:"):r===Zn?Kd.has(e):!1:!1}function Uo(r){if(r===Vt)return[...Zo];if(r===De)return[...Wo];if(r===Zn)return[...Go];if(r===Ki)return["cable:4-8:#f2c94c","pipe:supply:smart:4","pipe:scrubbers:smart:2","disposal:segment"]}function Yo(r){let e=(r||"").toLowerCase();if(e){if(e==="/turf/closed/wall"||e.startsWith("/turf/closed/wall/")||/^\/turf\/.*\/wall(\/|$)/.test(e)){let i=e.includes("r_wall")||e.includes("reinforced")||e.includes("plastitanium")||e.includes("titanium")||e.includes("vault")?"rwall":"wall";return{kind:"turf",smoothing_flags:1,base_icon_state:i,icon_state:`${i}-0`,smoothing_groups:["builtin_wall"],can_smooth_with:["builtin_wall","builtin_wall_neighbor"]}}if(/^\/obj\/machinery\/door\/(airlock|firedoor)(\/|$)/.test(e)||/^\/obj\/structure\/window\/(reinforced\/)?fulltile(\/|$)/.test(e)||/^\/obj\/effect\/spawner\/structure\/window(\/|$)/.test(e))return{kind:"obj",smoothing_groups:["builtin_wall_neighbor"]};if(/^\/obj\/structure\/table(\/|$)/.test(e))return{kind:"obj",smoothing_flags:1,base_icon_state:"table",icon_state:"table-0",smoothing_groups:["builtin_table"],can_smooth_with:["builtin_table"]}}}function Ko(r){if(!r)return null;let e=r.trim();return!e||e==="null"?null:e.length>=2&&(e.startsWith('"')&&e.endsWith('"')||e.startsWith("'")&&e.endsWith("'"))?e.slice(1,-1).replace(/\\(["'\\])/g,"$1"):e}function pi(r){if(!r)return;let e=r.trim();if(!e||e==="null")return;let t=Number(e);return Number.isFinite(t)?t:void 0}function qd(r){if(!r)return;let e=r.trim(),t=e.toUpperCase();if(t in Oo)return Oo[t];let i=Number(e);return Number.isInteger(i)&&Xd.has(i)?i:void 0}function qo(r){return r<0?0:r>1?1:r}function Jd(r){return r<0?0:r>255?255:Math.round(r)}function Wn(r){if(!r)return null;let e=Ko(r);if(!e)return null;let t=e.trim().toLowerCase();if(!t||t==="null"||t==="none")return null;if(t in Vo)return Wn(Vo[t]);if(t.startsWith("#")){let i=t.slice(1);if(i.length===3&&/^[0-9a-f]{3}$/.test(i))return[parseInt(i[0],16)*17,parseInt(i[1],16)*17,parseInt(i[2],16)*17];if((i.length===6||i.length===8)&&/^[0-9a-f]+$/.test(i))return[parseInt(i.slice(0,2),16),parseInt(i.slice(2,4),16),parseInt(i.slice(4,6),16)]}return null}function ps(r,e,t){let i=n=>Jd(n).toString(16).padStart(2,"0");return`#${i(r)}${i(e)}${i(t)}`}function jo(r,e){let t=Wn(r);return t?ps(t[0],t[1],t[2]):e}function Jo(r,e){let t=Wn(r)??[180,180,180];return ps(t[0]*e,t[1]*e,t[2]*e)}function Qo(r,e){let t=Wn(r)??[180,180,180];return ps(t[0]+(255-t[0])*e,t[1]+(255-t[1])*e,t[2]+(255-t[2])*e)}function Qd(r,e){let t=e!==void 0&&Number.isFinite(e)?qo(e/255):1,i=Wn(r);return i?[i[0]/255,i[1]/255,i[2]/255,t]:[1,1,1,t]}function Nr(r){if(/\/directional\/north(\/|$)/.test(r))return 1;if(/\/directional\/south(\/|$)/.test(r))return 2;if(/\/directional\/east(\/|$)/.test(r))return 4;if(/\/directional\/west(\/|$)/.test(r))return 8}function Xt(r){return r===1||r===2||r===4||r===8?r:r&2?2:r&1?1:r&4?4:r&8?8:2}function el(r){let e=(r.path||"").trim();if(!e)return;let t=e.toLowerCase();if(r.kind==="area"||t==="/area"||t.startsWith("/area/"))return;let i=null,n,a,o,s,l,c=0,d=0,h=0,f=0,b=0,x;if(r.vars&&r.vars.length>0)for(let v=0;v<r.vars.length;v++){let{key:L,value:_}=r.vars[v];switch(L){case"icon_state":i=Ko(_);break;case"dir":{let y=qd(_);y!==void 0&&(n=y);break}case"color":a=_.trim()==="null"?null:_;break;case"alpha":{let y=pi(_);y!==void 0&&(o=y);break}case"layer":{let y=pi(_);y!==void 0&&(s=y);break}case"plane":{let y=pi(_);y!==void 0&&(l=y);break}case"pixel_x":{let y=pi(_);y!==void 0&&(c=y);break}case"pixel_y":{let y=pi(_);y!==void 0&&(d=y);break}case"pixel_w":{let y=pi(_);y!==void 0&&(h=y);break}case"pixel_z":{let y=pi(_);y!==void 0&&(f=y);break}case"invisibility":{let y=pi(_);y!==void 0&&(b=y);break}case"piping_layer":{let y=pi(_);y!==void 0&&Number.isInteger(y)&&y>=1&&y<=5&&(x=y);break}default:break}}let k=o!==void 0&&Number.isFinite(o)?qo(o/255):1,T=(v,L,_,y,w=!1)=>({icon:v,state:L,dir:y??n??Nr(t)??2,color:w?[1,1,1,k]:Qd(a,o),layer:s??_,plane:l??0,pixelX:c+h,pixelY:d+f,invisibility:b,gagsConfig:null,gagsColors:null});if(r.kind==="turf"||t==="/turf"||t.startsWith("/turf/")){if(t.includes("space")||t.includes("openspace")||t.includes("open_space")){let v=i&&i.trim()?`space:${i.trim()}`:"space";return T(Vt,v,2,2)}if(t.includes("/closed/")||t.includes("wall")){let v=t.includes("r_wall")||t.includes("reinforced")||t.includes("plastitanium")||t.includes("titanium")||t.includes("vault");return T(Vt,v?"rwall-0":"wall-0",2,2)}return t.includes("plating")?T(Vt,"floor_plating",2,2):t.includes("catwalk")?T(Vt,"floor_catwalk",2,2):t.includes("hazard")?T(Vt,"floor_hazard",2,2):t.includes("engine")?T(Vt,"floor_engine",2,2):t.includes("white")||t.includes("medical")||t.includes("sterile")||t.includes("freezer")?T(Vt,"floor_white",2,2):t.includes("dark")||t.includes("blue")||t.includes("command")||t.includes("bridge")?T(Vt,"floor_dark",2,2):T(Vt,"floor_iron",2,2)}if(r.kind==="mob"||t==="/mob"||t.startsWith("/mob/")){let v="human";return t.includes("captain")||t.includes("command")||t.includes("hop")?v="human_command":t.includes("medical")||t.includes("doctor")||t.includes("cmo")?v="human_medical":t.includes("engineer")||t.includes("atmos")||t.includes("ce")?v="human_eng":(t.includes("security")||t.includes("officer")||t.includes("warden"))&&(v="human_sec"),T(Zn,v,4)}if(t.includes("/effect/spawner/structure/window"))return T(De,"window_spawner",3.2,2);if(t.includes("/effect/turf_decal")||t.includes("/effect/decal")){let v="decal_hazard";return t.includes("blue")||t.includes("command")?v="decal_blue":t.includes("green")||t.includes("teal")||t.includes("medical")?v="decal_teal":t.includes("red")||t.includes("sec")?v="decal_red":(t.includes("yellow")||t.includes("amber")||t.includes("delivery"))&&(v="decal_amber"),T(De,v,2.04)}if(t.includes("/effect/landmark")){let v=t.includes("start")||t.includes("latejoin")||t.includes("spawn");return T(De,v?"landmark_start":"landmark",10,2)}if(t.includes("/effect/spawner")||t.includes("/effect/mapping_helpers")||t.includes("/effect/abstract"))return T(De,"spawner",10,2);if(/\/(cable|wire|wiring)(\/|$)/.test(t)){let v=i&&/^[0-9]+(?:-[0-9]+)*$/.test(i.trim())?i.trim():"4-8",L="#f2c94c";t.includes("/red")?L="#e05252":t.includes("/blue")?L="#4a9eff":t.includes("/green")?L="#3dd67a":t.includes("/orange")?L="#f2943c":t.includes("/cyan")?L="#4cc9f0":t.includes("/white")?L="#dce6f2":t.includes("/pink")&&(L="#f279b8");let _=jo(a,L);return T(Ki,`cable:${v}:${_}`,2.44,2,!0)}if(/\/(disposalpipe|disposal_pipe|disposal_pipes|disposals?\/pipe)/.test(t)){let v="segment";return t.includes("junction")?v="junction":t.includes("trunk")&&(v="trunk"),T(Ki,`disposal:${v}`,2.35)}if(t.includes("vent_pump"))return T(De,"vent_pump",2.46);if(t.includes("vent_scrubber"))return T(De,"vent_scrubber",2.46);if(/\/(atmospherics\/pipe|atmospherics\/components|pipes?)(\/|$)/.test(t)){let v=/(?:\/layer_?|[_-]l)([1-5])(?=\/|$)/i.exec(t),L=x??(v?Number(v[1]):t.includes("supply")?4:t.includes("scrub")?2:3),_="general";t.includes("supply")?_="supply":t.includes("scrub")?_="scrubbers":t.includes("fuel")||t.includes("orange")?_="orange":t.includes("yellow")?_="yellow":t.includes("cyan")?_="cyan":t.includes("blue")?_="blue":t.includes("red")?_="red":t.includes("green")?_="green":(t.includes("violet")||t.includes("purple"))&&(_="purple"),a&&(_=jo(a,"#74b88a"));let y="smart";return t.includes("/smart/")||(t.includes("manifold4w")?y="manifold4w":t.includes("manifold")?y="manifold":y="simple"),T(Ki,`pipe:${_}:${y}:${L}`,2.4+L*.004,n??2,!!a)}if(t.includes("firedoor")||t.includes("firelock"))return T(De,"firedoor",3.12);if(t.includes("airlock")||t.includes("/door")){let v=t.includes("glass"),L="airlock";return t.includes("external")||t.includes("highsecurity")||t.includes("vault")?L="airlock_external":t.includes("command")||t.includes("bridge")?L="airlock_command":t.includes("engineering")||t.includes("atmos")?L="airlock_engineering":t.includes("medical")||t.includes("virology")||t.includes("medbay")?L="airlock_medical":(t.includes("security")||t.includes("brig"))&&(L="airlock_security"),v&&(L+="_glass"),T(De,L,3.1)}if(t.includes("grille"))return T(De,"grille",2.9,2);if(t.includes("window")){let v=t.includes("reinforced")||t.includes("plastitanium")||t.includes("fulltile");return T(De,v?"window_reinforced":"window",3.2,2)}if(t.includes("lattice/catwalk"))return T(De,"catwalk",2.2,2);if(t.includes("lattice"))return T(De,"lattice",2.2,2);if(t.includes("computer")||t.includes("console")){let v="computer";return t.includes("communications")||t.includes("comms")?v="computer_comms":t.includes("crew")||t.includes("med_data")||t.includes("medical")?v="computer_crew":t.includes("security")||t.includes("sec_data")||t.includes("brig")?v="computer_sec":(t.includes("power")||t.includes("atmos")||t.includes("engine")||t.includes("solar"))&&(v="computer_eng"),T(De,v,3.05)}if(t.includes("chair")||t.includes("stool")){let v=t.includes("office")||t.includes("comfy")||t.includes("captain");return T(De,v?"chair_office":"chair",3.02)}if(t.includes("/table"))return T(De,"table-0",3,2);if(/\/machinery\/light(\/|$)/.test(t)||t.endsWith("/light"))return T(De,"light",3.3);if(t.includes("/closet/crate")||t.includes("/crate"))return T(De,"crate",3.04,2);if(t.includes("/closet")||t.includes("/locker")){let v="closet";return t.includes("command")||t.includes("captain")?v="closet_command":t.includes("engineering")||t.includes("atmos")?v="closet_engineering":t.includes("medical")||t.includes("medbay")||t.includes("doctor")?v="closet_medical":(t.includes("security")||t.includes("warden")||t.includes("hos"))&&(v="closet_security"),T(De,v,3.06,2)}if(t.includes("/power/apc")||t.endsWith("/apc"))return T(De,"apc",3.3,n??Nr(t)??1);if(t.includes("/power/smes")||t.endsWith("/smes"))return T(De,"smes",3.06,2);if(t.includes("/power/terminal"))return T(De,"power_terminal",2.45);if(t.includes("airalarm"))return T(De,"airalarm",3.3,n??Nr(t)??1);if(t.includes("firealarm"))return T(De,"firealarm",3.3,n??Nr(t)??1);if(t.includes("vending"))return T(De,"vending",3.06,2);if(t.includes("/bed"))return T(De,"bed",3.01,2);if(t.includes("/machinery/disposal"))return T(De,"disposal_bin",3.05,2)}function Ce(r,e=1){let t=(s,l,c,d,h)=>{if(c<=0||d<=0)return;r.fillStyle=h;let f=Math.round(s),b=Math.round(l),x=Math.round(c),k=Math.round(d);e===1?r.fillRect(f,b,x,k):e===4?r.fillRect(32-b-k,f,k,x):e===2?r.fillRect(32-f-x,32-b-k,x,k):r.fillRect(b,32-f-x,k,x)},i=(s,l,c)=>t(s,l,1,1,c),n=(s,l,c,d)=>t(s,l,c,1,d),a=(s,l,c,d)=>t(s,l,1,c,d);return{px:i,rect:t,hline:n,vline:a,box:(s,l,c,d,h)=>{n(s,l,c,h),n(s,l+d-1,c,h),a(s,l,d,h),a(s+c-1,l,d,h)}}}function eu(r){let e=2166136261;for(let t=0;t<r.length;t++)e=Math.imul(e^r.charCodeAt(t),16777619);return e>>>0}function tu(r){let e=r>>>0;return()=>{e=e+1831565813>>>0;let t=Math.imul(e^e>>>15,1|e);return t=t+Math.imul(t^t>>>7,61|t)^t,((t^t>>>14)>>>0)/4294967296}}function iu(r,e){let t=Ce(r);t.rect(0,0,32,32,"#080d18");let i=tu(eu(e||"space")^2654435769);for(let o=0;o<14;o++){let s=Math.floor(i()*32),l=Math.floor(i()*32);t.px(s,l,o%2===0?"#0d1526":"#101b30")}let n=["#e8f2ff","#9fe3ff","#ffd694","#b8ccf2","#6ec5eb"],a=7;for(let o=0;o<a;o++){let s=2+Math.floor(i()*28),l=2+Math.floor(i()*28),c=n[Math.floor(i()*n.length)];if(t.px(s,l,c),o===0){let d="rgba(180, 224, 255, 0.38)";t.px(s-1,l,d),t.px(s+1,l,d),t.px(s,l-1,d),t.px(s,l+1,d),t.px(s,l,"#ffffff")}}}function nu(r){let e=Ce(r);e.rect(0,0,32,32,"#5b6470");for(let t=0;t<2;t++)for(let i=0;i<2;i++){let n=i*16,a=t*16,o=(i+t)%2===0?"#616b78":"#5c6673";e.rect(n+1,a+1,15,15,o),e.hline(n+1,a+1,14,"#727e8e"),e.vline(n+1,a+1,14,"#6c7787"),e.hline(n+2,a+15,14,"#4f5865"),e.vline(n+15,a+2,14,"#4f5865"),e.hline(n+4,a+5,6,"#677280"),e.hline(n+7,a+10,5,"#677280"),e.hline(n,a,16,"#3b434f"),e.vline(n,a,16,"#3b434f"),e.px(n+3,a+3,"#464f5c"),e.px(n+13,a+3,"#464f5c"),e.px(n+3,a+13,"#464f5c"),e.px(n+13,a+13,"#464f5c")}}function ru(r){let e=Ce(r);e.rect(0,0,32,32,"#3a4556");for(let t=0;t<2;t++)for(let i=0;i<2;i++){let n=i*16,a=t*16;e.rect(n+1,a+1,15,15,(i+t)%2===0?"#3c485a":"#374252"),e.hline(n+1,a+1,14,"#4a586e"),e.vline(n+1,a+1,14,"#455267"),e.hline(n+2,a+15,14,"#2f3847"),e.vline(n+15,a+2,14,"#2f3847"),e.hline(n,a,16,"#232a36"),e.vline(n,a,16,"#232a36")}e.hline(2,15,12,"#4d6d96"),e.hline(18,15,12,"#4d6d96"),e.vline(15,2,12,"#4d6d96"),e.vline(15,18,12,"#4d6d96"),e.rect(15,15,2,2,"#6389b8")}function au(r){let e=Ce(r);e.rect(0,0,32,32,"#cfd8e0");for(let t=0;t<2;t++)for(let i=0;i<2;i++){let n=i*16,a=t*16;e.rect(n+1,a+1,15,15,(i+t)%2===0?"#d5dfe7":"#cdd7e0"),e.hline(n+1,a+1,14,"#e6eef4"),e.vline(n+1,a+1,14,"#e0e9f0"),e.hline(n+2,a+15,14,"#b8c5d1"),e.vline(n+15,a+2,14,"#b8c5d1"),e.hline(n,a,16,"#9aaab8"),e.vline(n,a,16,"#9aaab8")}e.rect(15,15,2,2,"#879dae"),e.px(0,0,"#879dae")}function su(r){let e=Ce(r);e.rect(0,0,32,32,"#3c434d"),e.box(0,0,32,32,"#252a32"),e.hline(1,1,30,"#4c5562"),e.vline(1,1,30,"#48515d"),e.hline(1,30,30,"#2f353e"),e.vline(30,1,30,"#2f353e"),e.hline(2,16,28,"#292f38"),e.hline(2,17,28,"#47505c"),e.vline(16,2,28,"#292f38"),e.vline(17,2,28,"#47505c");for(let i=4;i<28;i++)i>13&&i<19||(e.px(i,i,"#2c323b"),e.px(i+1,i,"#48515e"));let t=[[3,3],[27,3],[3,27],[27,27],[13,3],[19,3],[13,27],[19,27],[3,13],[3,19],[27,13],[27,19]];for(let[i,n]of t)e.px(i,n,"#22272f"),e.px(i+1,n+1,"#596370")}function ou(r){let e=Ce(r);e.rect(0,0,32,32,"#3d444f"),e.box(0,0,32,32,"#252a32");for(let t=1;t<7;t++)for(let i=1;i<31;i++){let n=i+t>>2&1;e.px(i,t,n===0?"#d9a226":"#242830"),e.px(i,31-t,n===0?"#d9a226":"#242830")}e.hline(1,7,30,"#232830"),e.hline(1,24,30,"#232830"),e.rect(2,8,28,16,"#49525f"),e.hline(2,8,28,"#5d6878"),e.hline(2,23,28,"#38404b"),e.px(4,10,"#2c323c"),e.px(27,10,"#2c323c"),e.px(4,21,"#2c323c"),e.px(27,21,"#2c323c")}function lu(r){let e=Ce(r);e.rect(0,0,32,32,"#363d47"),e.box(0,0,32,32,"#22272e");for(let t=4;t<=26;t+=6)for(let i=4;i<=24;i+=8)e.rect(i,t,5,3,"#1f242c"),e.hline(i,t+3,5,"#505a68");e.rect(1,1,5,2,"#d49b28"),e.rect(26,1,5,2,"#d49b28"),e.rect(1,29,5,2,"#d49b28"),e.rect(26,29,5,2,"#d49b28")}function Ho(r,e){let t=Ce(r);e||t.rect(0,0,32,32,"#19202a"),t.box(0,0,32,32,"#2c3440"),t.box(1,1,30,30,"#647080"),t.hline(1,1,30,"#8391a3"),t.vline(1,1,30,"#7a8799");for(let i=5;i<28;i+=4)t.vline(i,2,28,"#4c5766"),t.vline(i+1,2,28,"#768394");for(let i=5;i<28;i+=4)t.hline(2,i,28,"#4c5766"),t.hline(2,i+1,28,"#768394");t.rect(2,15,28,2,"#5b6778"),t.rect(15,2,2,28,"#5b6778");for(let[i,n]of[[2,2],[28,2],[2,28],[28,28]])t.rect(i,n,2,2,"#98a6b8")}function cu(r,e,t){let i=Ce(r),n=(e&1)!==0,a=(e&2)!==0,o=(e&4)!==0,s=(e&8)!==0;if(!t){i.rect(0,0,32,32,"#7e8b9b");let _=n?0:4,y=a?32:24,w=s?0:4,E=o?32:28;if(i.rect(w,_,E-w,y-_,"#7e8b9b"),E-w>=12&&y-_>=12&&(i.box(w+3,_+3,E-w-6,y-_-6,"#6d7a8a"),i.hline(w+4,_+4,E-w-8,"#8c99aa")),i.hline(w,12,E-w,"#738090"),i.vline(16,_,y-_,"#738090"),s||(i.rect(0,0,2,32,"#242b36"),i.rect(2,n?0:2,2,a?32-(n?0:2):28-(n?0:2),"#98a6b8")),o||(i.rect(30,0,2,32,"#242b36"),i.rect(28,n?0:2,2,a?32-(n?0:2):28-(n?0:2),"#546070")),n||(i.rect(0,0,32,2,"#242b36"),i.rect(s?0:2,2,(o?32:30)-(s?0:2),2,"#a4b3c4"),i.hline(s?0:3,4,(o?32:29)-(s?0:3),"#8b98a8")),!a){let M=s?0:2,C=(o?32:30)-M;i.hline(M,23,C,"#627082"),i.rect(M,24,C,6,"#546070");for(let A=6;A<=26;A+=6)A>M+1&&A<M+C-2&&(i.vline(A,24,6,"#465160"),i.vline(A+1,24,6,"#5e6b7c"));i.rect(0,30,32,2,"#242b36"),s||i.rect(0,24,2,8,"#242b36"),o||i.rect(30,24,2,8,"#242b36")}!n&&!s&&(i.px(5,5,"#4a5564"),i.px(6,6,"#9aa8ba")),!n&&!o&&(i.px(26,5,"#4a5564"),i.px(25,6,"#9aa8ba")),!a&&!s&&(i.px(5,20,"#4a5564"),i.px(6,21,"#9aa8ba")),!a&&!o&&(i.px(26,20,"#4a5564"),i.px(25,21,"#9aa8ba"));return}i.rect(0,0,32,32,"#8e99a8");let l=n?0:4,c=a?32:24,d=s?0:4,h=o?32:28,f=Math.max(4,d+2),b=Math.max(4,l+1),x=Math.min(28,h-2),k=Math.min(24,c-2),T=x-f,v=k-b;if(T>=8&&v>=8){i.rect(f,b,T,v,"#626d7d"),i.box(f,b,T,v,"#333c4a");let _=Math.max(T,v)-2;for(let E=0;E<_;E++){let M=f+1+Math.floor(E*(T-3)/Math.max(1,_-1)),C=b+1+Math.floor(E*(v-3)/Math.max(1,_-1)),A=k-2-Math.floor(E*(v-3)/Math.max(1,_-1));i.rect(M,C,2,2,"#394352"),i.px(M,C,"#9aa6b5"),i.rect(M,A,2,2,"#394352"),i.px(M,A,"#9aa6b5")}let y=Math.floor((f+x)/2)-2,w=Math.floor((b+k)/2)-2;i.rect(y,w,4,4,"#7a8696"),i.box(y,w,4,4,"#2f3745"),i.px(y+1,w+1,"#b4c0cf")}if(n&&(i.rect(13,0,6,b+1,"#6f7b8c"),i.vline(13,0,b+1,"#333c4a"),i.vline(18,0,b+1,"#333c4a"),i.vline(14,0,b,"#a6b3c2")),a&&(i.rect(13,k-1,6,33-k,"#6f7b8c"),i.vline(13,k-1,33-k,"#333c4a"),i.vline(18,k-1,33-k,"#333c4a"),i.vline(14,k,32-k,"#a6b3c2")),s&&(i.rect(0,11,f+1,6,"#6f7b8c"),i.hline(0,11,f+1,"#333c4a"),i.hline(0,16,f+1,"#333c4a"),i.hline(0,12,f,"#a6b3c2")),o&&(i.rect(x-1,11,33-x,6,"#6f7b8c"),i.hline(x-1,11,33-x,"#333c4a"),i.hline(x-1,16,33-x,"#333c4a"),i.hline(x,12,32-x,"#a6b3c2")),s||(i.rect(0,0,2,32,"#1c222b"),i.rect(2,n?0:2,2,a?32-(n?0:2):28-(n?0:2),"#aebacc"),i.vline(4,n?0:4,(a?32:24)-(n?0:4),"#465060")),o||(i.rect(30,0,2,32,"#1c222b"),i.rect(28,n?0:2,2,a?32-(n?0:2):28-(n?0:2),"#586475"),i.vline(27,n?0:4,(a?32:24)-(n?0:4),"#38414f")),n||(i.rect(0,0,32,2,"#1c222b"),i.rect(s?0:2,2,(o?32:30)-(s?0:2),2,"#b8c4d4"),i.hline(s?0:4,4,(o?32:28)-(s?0:4),"#465060")),!a){let _=s?0:2,y=(o?32:30)-_;i.hline(_,23,y,"#333c4a"),i.rect(_,24,y,6,"#495364"),i.hline(_,24,y,"#6b788a");for(let w=8;w<=24;w+=8)w>_+1&&w<_+y-2&&(i.vline(w,24,6,"#28303b"),i.vline(w+1,24,6,"#657285"));i.rect(0,30,32,2,"#1c222b"),s||i.rect(0,24,2,8,"#1c222b"),o||i.rect(30,24,2,8,"#1c222b")}let L=[[3,3],[27,3],[3,21],[27,21]];for(let[_,y]of L)i.rect(_,y,2,2,"#28303d"),i.px(_,y,"#c6d2e0")}function tl(r){let e=Ce(r);e.box(1,1,30,30,"#2f3844"),e.box(2,2,28,28,"#7c8896");for(let t=7;t<=25;t+=6)e.vline(t,2,28,"#333d4a"),e.vline(t+1,2,28,"#8a96a6"),e.hline(2,t,28,"#333d4a"),e.hline(2,t+1,28,"#8a96a6");for(let t=7;t<=25;t+=6)for(let i=7;i<=25;i+=6)e.px(i+1,t+1,"#bcc8d6")}function du(r){let e=Ce(r);e.rect(0,14,32,4,"#38424f"),e.hline(0,15,32,"#7e8c9e"),e.hline(0,17,32,"#242a33"),e.rect(14,0,4,32,"#38424f"),e.vline(15,0,32,"#7e8c9e"),e.vline(17,0,32,"#242a33");for(let t=3;t<14;t++)e.px(t,t,"#5c6878"),e.px(31-t,t,"#5c6878"),e.px(t,31-t,"#5c6878"),e.px(31-t,31-t,"#5c6878");e.rect(13,13,6,6,"#4d5866"),e.box(13,13,6,6,"#242a33"),e.px(15,15,"#a4b2c4")}function us(r,e,t=!1){t&&tl(r);let i=Ce(r),n=e?"rgba(110, 210, 245, 0.52)":"rgba(130, 224, 252, 0.44)";i.rect(2,2,28,28,n),i.box(3,3,26,26,"rgba(165, 238, 255, 0.55)");for(let a=0;a<9;a++)i.px(6+a,14-a,"rgba(245, 253, 255, 0.78)"),i.px(7+a,14-a,"rgba(245, 253, 255, 0.42)");for(let a=0;a<6;a++)i.px(16+a,24-a,"rgba(235, 250, 255, 0.62)");for(let a=0;a<4;a++)i.px(11+a,20-a,"rgba(255, 255, 255, 0.48)");if(e){i.box(0,0,32,32,"#242c38"),i.box(1,1,30,30,"#68778a"),i.hline(1,1,30,"#97a6b8"),i.vline(1,1,30,"#8c9bad"),i.box(2,2,28,28,"#364150");for(let[a,o]of[[1,1],[27,1],[1,27],[27,27]])i.rect(a,o,4,4,"#586678"),i.box(a,o,4,4,"#242c38"),i.px(a+1,o+1,"#aebcc9")}else i.box(0,0,32,32,"#354556"),i.box(1,1,30,30,"#8ad6f2")}var $o={airlock:{panel:"#7a8796",panelHi:"#9aa7b8",panelLo:"#566170",stripe:"#495463",led:"#3de678"},airlock_command:{panel:"#2d64b8",panelHi:"#4884de",panelLo:"#1e4582",stripe:"#e0b84c",led:"#3de678"},airlock_engineering:{panel:"#d49b28",panelHi:"#edb947",panelLo:"#966b14",stripe:"#2d333d",led:"#3de678"},airlock_medical:{panel:"#dce6ee",panelHi:"#f2f7fa",panelLo:"#b2c2d0",stripe:"#2ca6a4",led:"#3de678",medicalCross:!0},airlock_security:{panel:"#b83238",panelHi:"#da4d54",panelLo:"#7d1d22",stripe:"#2d333d",led:"#ffaa33"},airlock_external:{panel:"#3f4754",panelHi:"#5c6676",panelLo:"#2a303a",stripe:"#e6b32e",led:"#ff5c5c",hazard:!0}};function uu(r,e,t){let i=e.endsWith("_glass"),n=i?e.slice(0,-6):e,a=$o[n]??$o.airlock,s=Ce(r,t===4||t===8?4:1);if(s.rect(0,0,32,32,"#222933"),s.rect(1,1,30,30,"#4b5564"),s.rect(1,1,4,30,"#626e7f"),s.vline(1,1,30,"#8391a3"),s.rect(27,1,4,30,"#4d5866"),s.vline(30,1,30,"#2f3742"),s.rect(5,1,22,3,"#363f4c"),s.rect(5,28,22,3,"#363f4c"),s.rect(5,4,10,24,a.panel),s.rect(17,4,10,24,a.panel),s.hline(5,4,10,a.panelHi),s.vline(5,4,24,a.panelHi),s.hline(17,4,10,a.panelHi),s.vline(17,4,24,a.panelHi),s.hline(5,27,10,a.panelLo),s.vline(14,4,24,a.panelLo),s.hline(17,27,10,a.panelLo),s.vline(26,4,24,a.panelLo),a.hazard)for(let l=5;l<=8;l++)for(let c=6;c<=25;c++){if(c===15||c===16)continue;let d=c+l>>2&1;s.px(c,l,d===0?"#e6b32e":"#1e232b"),s.px(c,31-l,d===0?"#e6b32e":"#1e232b")}else s.rect(6,6,8,3,a.stripe),s.rect(18,6,8,3,a.stripe),s.rect(6,23,8,3,a.stripe),s.rect(18,23,8,3,a.stripe);i?(s.rect(7,10,6,12,"rgba(110, 212, 245, 0.72)"),s.rect(19,10,6,12,"rgba(110, 212, 245, 0.72)"),s.box(6,9,8,14,"#2b3542"),s.box(18,9,8,14,"#2b3542"),s.px(8,12,"#e8faff"),s.px(9,11,"#e8faff"),s.px(20,12,"#e8faff"),s.px(21,11,"#e8faff")):a.medicalCross?(s.rect(11,14,10,4,"#2ca6a4"),s.rect(14,11,4,10,"#2ca6a4")):(s.box(7,11,6,10,a.panelLo),s.box(19,11,6,10,a.panelLo)),s.rect(15,3,2,26,"#1a2029"),s.rect(15,13,2,6,a.led),s.px(15,14,"#d6ffe4"),s.rect(2,14,2,4,a.led),s.rect(28,14,2,4,a.led)}function pu(r,e){let i=Ce(r,e===4||e===8?4:1);i.box(0,0,32,32,"#24191b"),i.rect(1,1,30,5,"#b83832"),i.rect(1,26,30,5,"#b83832"),i.rect(1,1,4,30,"#992c27"),i.rect(27,1,4,30,"#992c27"),i.rect(5,6,22,4,"#5d6672"),i.rect(5,22,22,4,"#5d6672"),i.hline(5,6,22,"#e6b32e"),i.hline(5,25,22,"#e6b32e"),i.rect(2,14,2,4,"#ff6b35"),i.rect(28,14,2,4,"#ff6b35")}var No={computer:{bg:"#10323c",fg:"#46d8d0",hi:"#a8fff8",led:"#3de678"},computer_comms:{bg:"#0e2f56",fg:"#48c9ff",hi:"#b8f0ff",led:"#48c9ff"},computer_crew:{bg:"#0d3824",fg:"#3df288",hi:"#b5ffd4",led:"#3df288"},computer_sec:{bg:"#42141a",fg:"#ff5c66",hi:"#ffb8bd",led:"#ff5c66"},computer_eng:{bg:"#3b290c",fg:"#ffc845",hi:"#fff0b3",led:"#ffc845"}};function hu(r,e,t){let i=Ce(r),n=Xt(t),a=No[e]??No.computer;if(i.rect(4,26,24,4,"rgba(8, 12, 20, 0.42)"),n===2){i.rect(4,3,24,25,"#1d232c"),i.rect(5,4,22,5,"#8390a1"),i.hline(5,4,22,"#a3b0c2"),i.rect(5,9,22,12,"#39424f"),i.rect(6,10,20,10,"#19202a"),i.rect(7,11,18,8,a.bg),e==="computer_crew"?(i.hline(8,15,3,a.fg),i.px(11,14,a.hi),i.px(12,12,a.hi),i.px(13,16,a.fg),i.px(14,15,a.fg),i.hline(15,15,4,a.fg),i.px(19,13,a.hi),i.px(20,16,a.fg),i.hline(21,15,3,a.fg),i.hline(8,12,4,"#24a85a"),i.hline(8,17,10,"#24a85a")):e==="computer_comms"?(i.hline(8,12,16,a.hi),i.hline(8,14,11,a.fg),i.hline(8,16,14,a.fg),i.rect(21,14,3,4,a.hi)):(i.hline(8,12,12,a.hi),i.hline(8,14,15,a.fg),i.hline(8,16,9,a.fg),i.hline(8,18,13,a.fg)),i.rect(5,21,22,6,"#677485"),i.hline(5,21,22,"#8794a6");for(let o=7;o<=21;o+=2)i.px(o,23,"#2b333f"),i.px(o,25,"#2b333f");i.px(24,23,a.led),i.px(24,25,"#ff5c5c")}else if(n===1){i.rect(4,3,24,25,"#1d232c"),i.rect(5,4,22,3,a.fg),i.rect(5,7,22,20,"#6c7888"),i.hline(5,7,22,"#92a0b2"),i.rect(7,10,18,13,"#546070");for(let o=12;o<=20;o+=2)i.hline(9,o,14,"#2b333f");i.rect(5,24,22,3,"#495463")}else if(n===4){i.rect(4,4,24,24,"#1d232c"),i.rect(5,5,13,22,"#738091"),i.hline(5,5,13,"#99a7b8"),i.vline(5,5,22,"#8c99ab");for(let o=9;o<=21;o+=3)i.hline(7,o,7,"#4b5666");i.rect(18,7,5,18,"#252d38"),i.rect(19,9,4,14,a.bg),i.vline(20,10,12,a.fg),i.vline(21,11,8,a.hi),i.rect(23,8,4,16,"#667384");for(let o=10;o<=21;o+=2)i.px(25,o,"#2b333f");i.px(25,23,a.led)}else{i.rect(4,4,24,24,"#1d232c"),i.rect(14,5,13,22,"#738091"),i.hline(14,5,13,"#99a7b8");for(let o=9;o<=21;o+=3)i.hline(18,o,7,"#4b5666");i.rect(9,7,5,18,"#252d38"),i.rect(9,9,4,14,a.bg),i.vline(11,10,12,a.fg),i.vline(10,11,8,a.hi),i.rect(5,8,4,16,"#667384");for(let o=10;o<=21;o+=2)i.px(6,o,"#2b333f");i.px(6,23,a.led)}}function fu(r,e,t){let i=Ce(r),n=Xt(t),a=e?"#35537a":"#515f70",o=e?"#4b71a3":"#6c7c91",s=e?"#233956":"#3a4554",l=e?"#2a313c":"#8896a8",c="#1a2029";i.rect(8,24,16,4,"rgba(8, 12, 20, 0.38)"),e?(i.rect(8,22,3,3,"#272e38"),i.rect(21,22,3,3,"#272e38"),i.rect(14,24,4,3,"#272e38"),i.rect(10,21,12,2,"#4b5563")):(i.rect(9,21,2,6,"#626e7e"),i.rect(21,21,2,6,"#626e7e"),i.px(9,26,c),i.px(21,26,c)),i.rect(8,11,16,12,c),i.rect(9,12,14,10,a),i.hline(9,12,14,o),i.hline(9,21,14,s),e&&(n===1||n===2?(i.rect(6,12,3,10,c),i.rect(7,13,1,8,"#4b5769"),i.rect(23,12,3,10,c),i.rect(24,13,1,8,"#4b5769")):(i.rect(10,9,12,3,c),i.rect(11,10,10,1,"#4b5769"),i.rect(10,21,12,3,c),i.rect(11,22,10,1,"#4b5769"))),n===1?(i.rect(8,18,16,6,c),i.rect(9,19,14,4,s),i.hline(9,19,14,o),i.hline(10,22,12,l)):n===2?(i.rect(8,5,16,8,c),i.rect(9,6,14,6,a),i.hline(9,6,14,o),i.hline(9,11,14,s),e&&i.rect(12,4,8,3,o)):n===4?(i.rect(6,7,6,16,c),i.rect(7,8,4,14,a),i.vline(7,8,14,o),i.vline(10,8,14,s)):(i.rect(20,7,6,16,c),i.rect(21,8,4,14,a),i.vline(21,8,14,o),i.vline(24,8,14,s))}function mu(r,e){let t=Ce(r),i=(e&1)!==0,n=(e&2)!==0,a=(e&4)!==0,o=(e&8)!==0,s=o?0:2,l=a?32:30,c=i?0:3,d=n?32:25;n||(t.rect(s+1,28,l-s-2,3,"rgba(8, 12, 20, 0.36)"),o||(t.rect(s+1,25,3,5,"#242c36"),t.vline(s+2,25,4,"#6f7d8f")),a||(t.rect(l-4,25,3,5,"#242c36"),t.vline(l-3,25,4,"#6f7d8f"))),t.rect(s,c,l-s,d-c,"#99a7b7"),t.hline(s+3,Math.min(d-4,c+5),Math.max(0,l-s-6),"#a6b4c4"),t.hline(s+4,Math.min(d-3,c+11),Math.max(0,l-s-9),"#8f9dad"),i||(t.hline(s,c,l-s,"#242c36"),t.hline(o?0:s+1,c+1,(a?32:l-1)-(o?0:s+1),"#c4d0de")),o||(t.vline(s,c,d-c,"#242c36"),t.vline(s+1,i?0:c+1,(n?32:d-1)-(i?0:c+1),"#b5c2d1")),a||(t.vline(l-1,c,d-c,"#242c36"),t.vline(l-2,i?0:c+1,(n?32:d-1)-(i?0:c+1),"#758394")),n||(t.hline(s+(o?0:1),d-3,l-s-(o?0:1)-(a?0:1),"#728091"),t.rect(s,d-2,l-s,2,"#596575"),t.hline(s,d,l-s,"#242c36"),o||t.vline(s,d-2,3,"#242c36"),a||t.vline(l-1,d-2,3,"#242c36"))}function bu(r,e){let t=Ce(r,Xt(e));t.rect(6,2,20,8,"rgba(255, 244, 184, 0.22)"),t.rect(8,3,16,5,"rgba(255, 248, 204, 0.34)"),t.rect(7,0,18,5,"#252c36"),t.rect(8,0,3,4,"#677586"),t.rect(21,0,3,4,"#677586"),t.rect(10,1,12,3,"#fff4b8"),t.hline(11,2,10,"#ffffff")}function gu(r,e){let t=Ce(r,Xt(e));t.rect(7,1,18,14,"#1d232c"),t.rect(8,2,16,12,"#808d9e"),t.hline(8,2,16,"#a6b3c4"),t.hline(8,13,16,"#576373"),t.rect(10,4,12,5,"#1d2733"),t.rect(11,5,2,2,"#3de678"),t.rect(15,5,2,2,"#4ab8ff"),t.rect(19,5,2,2,"#ffd24a"),t.rect(10,10,8,2,"#394452"),t.rect(19,10,3,2,"#3de678")}function vu(r,e){let t=Ce(r,Xt(e));t.rect(9,1,14,11,"#1d232c"),t.rect(10,2,12,9,"#9aa8b8"),t.rect(11,4,10,4,"#153242"),t.hline(12,5,8,"#4cc9f0"),t.px(12,9,"#3de678"),t.px(15,9,"#4cc9f0")}function yu(r,e){let t=Ce(r,Xt(e));t.rect(10,1,12,11,"#261518"),t.rect(11,2,10,9,"#c4353c"),t.rect(13,4,6,5,"#e6eef5"),t.hline(14,6,4,"#c4353c"),t.px(18,3,"#ffd24a")}function wu(r,e){let t=Ce(r),i="#7b8899",n="#9aa7b8",a="#556170",o="#475261",s="#3de678";e==="closet_medical"?(i="#dce6ee",n="#f2f7fa",a="#adbcc9",o="#2ca6a4"):e==="closet_command"?(i="#2f5da8",n="#487ed1",a="#1f3f75",o="#e0b84c"):e==="closet_engineering"?(i="#c99224",n="#e8b446",a="#8c6211",o="#2f3540"):e==="closet_security"&&(i="#ad3036",n="#d44a50",a="#731c20",o="#2d333d",s="#ffaa33"),t.rect(5,27,22,3,"rgba(8, 12, 20, 0.42)"),t.rect(6,3,20,26,"#1b212a"),t.rect(7,4,18,24,i),t.hline(7,4,18,n),t.vline(7,4,24,n),t.hline(7,27,18,a),t.vline(24,4,24,a),t.hline(10,7,12,a),t.hline(10,9,12,a),t.hline(10,11,12,a),t.rect(7,14,18,3,o),t.vline(21,5,22,a),t.rect(19,18,2,5,"#dce6f2"),t.px(19,18,"#ffffff"),t.rect(10,19,2,2,s)}function xu(r){let e=Ce(r);e.rect(4,26,24,3,"rgba(8, 12, 20, 0.42)"),e.rect(4,6,24,22,"#1c222b"),e.rect(5,7,22,20,"#6d7a8a"),e.hline(5,7,22,"#92a0b2"),e.rect(7,10,18,14,"#546070"),e.hline(7,14,18,"#3e4856"),e.hline(7,19,18,"#3e4856"),e.rect(13,12,6,3,"#d9a226")}function ku(r){let e=Ce(r);e.rect(4,27,24,3,"rgba(8, 12, 20, 0.42)"),e.rect(5,2,22,27,"#1a2029"),e.rect(6,3,20,25,"#3b5678"),e.hline(6,3,20,"#5e82ad"),e.rect(8,5,16,3,"#4cc9f0"),e.hline(9,6,14,"#d4f7ff"),e.rect(7,9,13,12,"#152536"),e.box(7,9,13,12,"#24364a");let t=[["#ff5c66","#ffd24a","#4cc9f0","#3de678"],["#4cc9f0","#ff9442","#e8eef5","#ff5c66"],["#3de678","#ffd24a","#a66cff","#4cc9f0"]];for(let i=0;i<3;i++){let n=10+i*4;e.hline(8,n+2,11,"#4e6278");for(let a=0;a<4;a++)e.rect(8+a*3,n,2,2,t[i][a])}e.rect(21,9,4,12,"#263447"),e.px(22,11,"#3de678"),e.px(22,13,"#ffd24a"),e.rect(22,16,2,3,"#8a99ad"),e.rect(8,23,12,4,"#1c2430"),e.hline(9,24,10,"#4e5d70")}function Su(r){let e=Ce(r);e.rect(5,27,22,3,"rgba(8, 12, 20, 0.36)"),e.rect(5,3,22,25,"#1e252e"),e.rect(6,4,20,23,"#8a96a6"),e.hline(6,4,20,"#aebbc9"),e.rect(7,6,18,20,"#e6eef5"),e.rect(9,7,14,5,"#ffffff"),e.hline(9,11,14,"#c0cedb"),e.box(8,6,16,6,"#c8d5e2"),e.rect(7,13,18,13,"#2f7e9c"),e.hline(7,13,18,"#d4e2ec"),e.hline(7,14,18,"#47a3c4"),e.hline(7,24,18,"#215c73"),e.vline(24,14,12,"#215c73"),e.rect(6,25,20,2,"#6c7888")}function Mu(r){let e=Ce(r);e.rect(3,27,26,3,"rgba(8, 12, 20, 0.44)"),e.rect(3,3,26,25,"#1a2029"),e.rect(4,4,24,23,"#546070"),e.hline(4,4,24,"#7a8899");for(let t=6;t<=14;t+=3)e.rect(t,7,2,16,"#c97a2b"),e.vline(t,7,16,"#eb9d49");e.rect(18,7,8,16,"#1a222c"),e.rect(20,9,4,3,"#3de678"),e.rect(20,13,4,3,"#ffd24a"),e.rect(20,17,4,3,"#ff9442"),e.rect(6,24,20,2,"#d9a226")}function Tu(r,e){let t=Ce(r,Xt(e));t.rect(9,10,14,14,"#1c222b"),t.rect(10,11,12,12,"#6a7686"),t.rect(12,13,8,8,"#c97a2b"),t.rect(14,15,4,4,"#f2c94c"),t.rect(14,4,4,7,"#8a96a6")}function Fo(r,e){let t=Ce(r),i=e?"#ef476f":"#4cc9f0",n=e?"#8c1d38":"#1d6e8a";t.rect(7,7,18,18,"#1e252e"),t.rect(8,8,16,16,"#788596"),t.box(8,8,16,16,i),t.rect(10,10,12,12,"#242c38");for(let a=11;a<=20;a+=3)t.hline(11,a,10,"#5e6b7c"),t.hline(11,a+1,10,n);t.px(9,9,"#e8f8ff")}function Lu(r){let e=Ce(r);e.rect(5,26,22,3,"rgba(8, 12, 20, 0.4)"),e.rect(6,5,20,22,"#1c222b"),e.rect(7,6,18,20,"#687a8c"),e.hline(7,6,18,"#8da2b8"),e.rect(9,9,14,7,"#1e2630"),e.hline(10,10,12,"#3a4859"),e.rect(10,19,12,4,"#d9a226"),e.hline(11,21,10,"#242930"),e.rect(20,7,2,2,"#3de678")}function Pu(r,e,t){let i=Ce(r),n=e.split("-").map(d=>Number(d.trim())).filter(d=>Number.isInteger(d)&&d>=0&&d<=10),a=n.length>0?n:[4,8],o="#1b2029",s=Jo(t,.68),l=Qo(t,.45),c=(d,h)=>{let f=Math.floor(d/2),b=15-f;i.rect(b,b,d,d,h);for(let x=0;x<a.length;x++){let k=a[x];if(k===0)i.rect(b-1,b-1,d+2,d+2,h);else if(k===1)i.rect(b,0,d,15+f+1,h);else if(k===2)i.rect(b,b,d,32-b,h);else if(k===4)i.rect(b,b,32-b,d,h);else if(k===8)i.rect(0,b,15+f+1,d,h);else{let T=k&4?1:-1,v=k&2?1:-1;for(let L=0;L<=16;L++)i.rect(15+T*L-f,15+v*L-f,d,d,h)}}};c(5,o),c(3,s),c(2,t),c(1,l)}function _u(r){if(r.startsWith("#"))return r;switch(r){case"supply":return"#4cc9f0";case"scrubbers":return"#ef476f";case"orange":return"#f59e0b";case"yellow":return"#f2c94c";case"cyan":return"#38d9e8";case"blue":return"#4a9eff";case"red":return"#e85454";case"green":return"#4ad982";case"purple":return"#a66cff";default:return"#74b88a"}}function Cu(r,e){return r==="manifold4w"?15:r==="manifold"?15&~Xt(e):e===5||e===6||e===9||e===10?e:e===4||e===8?12:3}function Eu(r,e,t,i,n){let a=Ce(r),o=_u(e),s="#18202b",l=Jo(o,.58),c=Qo(o,.48),h=(Math.max(1,Math.min(5,i))-3)*6,f=15+h,b=15+h,x=Cu(t,n),k=(x&1)!==0,T=(x&2)!==0,v=(x&4)!==0,L=(x&8)!==0,_=(y,w,E=0)=>{let M=f-Math.floor(y/2)+E,C=b-Math.floor(y/2)+E;a.rect(M,C,y,y,w),k&&a.rect(M,0,y,C+y,w),T&&a.rect(M,C,y,32-C,w),L&&a.rect(0,C,M+y,y,w),v&&a.rect(M,C,32-M,y,w)};_(6,s),_(4,l),_(3,o),_(1,c,0),k&&b>4&&a.rect(f-3,2,6,2,l),T&&b<27&&a.rect(f-3,28,6,2,l),L&&f>4&&a.rect(2,b-3,2,6,l),v&&f<27&&a.rect(28,b-3,2,6,l)}function Au(r,e){if(r==="junction")switch(Xt(e)){case 1:return 7;case 2:return 11;case 4:return 14;case 8:return 13}return e===5||e===6||e===9||e===10?e:e===4||e===8?12:3}function Iu(r,e,t){let i=Ce(r),n=Au(e,t),a=(n&1)!==0,o=(n&2)!==0,s=(n&4)!==0,l=(n&8)!==0,c=(f,b,x=0)=>{let k=16-Math.floor(f/2)+x;i.rect(k,k,f,f,b),a&&i.rect(k,0,f,k+f,b),o&&i.rect(k,k,f,32-k,b),l&&i.rect(0,k,k+f,f,b),s&&i.rect(k,k,32-k,f,b)};c(9,"#22272f"),c(7,"#505863"),c(5,"#6f7885"),c(2,"#929cab",-1);let d=f=>{i.rect(11,f,10,3,"#252a33"),i.rect(12,f+1,8,1,"#9a7254"),i.px(12,f+1,"#c49c7c"),i.px(19,f+1,"#634834")},h=f=>{i.rect(f,11,3,10,"#252a33"),i.rect(f+1,12,1,8,"#9a7254"),i.px(f+1,12,"#c49c7c"),i.px(f+1,19,"#634834")};a&&d(3),o&&d(26),l&&h(3),s&&h(26),e==="trunk"&&(i.rect(10,10,12,12,"#22272f"),i.rect(11,11,10,10,"#8a664b"),i.rect(13,13,6,6,"#363e4a"),i.px(12,12,"#c49c7c"),i.px(19,12,"#c49c7c"),i.px(12,19,"#c49c7c"),i.px(19,19,"#c49c7c"))}function Du(r,e,t){let i=Ce(r),n=Xt(t),a="#7e8c9c",o="#9aa8ba",s="#566270";e==="human_command"?(a="#2c5aa0",o="#4478c9",s="#1c3b6b"):e==="human_medical"?(a="#d8e4ed",o="#f0f7fc",s="#a8b8c7"):e==="human_eng"?(a="#d49b28",o="#f0bc4d",s="#8f6514"):e==="human_sec"&&(a="#b33036",o="#d94c52",s="#751b1f");let l="#f0c4a0",c="#d4a17d",d="#4a3222",h="#694934",f="#181d26";i.rect(10,27,12,3,"rgba(8, 12, 20, 0.42)"),i.rect(11,3,10,9,f),i.rect(12,4,8,7,l),i.hline(12,10,8,c),n===2?(i.rect(12,4,8,3,d),i.hline(13,4,5,h),i.px(12,7,d),i.px(19,7,d),i.px(14,8,"#1b2430"),i.px(17,8,"#1b2430")):n===1?(i.rect(12,4,8,6,d),i.hline(13,4,6,h)):n===4?(i.rect(12,4,8,3,d),i.rect(12,6,3,4,d),i.px(18,8,"#1b2430")):(i.rect(12,4,8,3,d),i.rect(17,6,3,4,d),i.px(13,8,"#1b2430")),i.rect(10,11,12,10,f),i.rect(11,12,10,8,a),i.hline(11,12,10,o),i.vline(11,12,8,o),i.vline(20,12,8,s),i.rect(14,12,4,2,"#dbe6f2"),n===2&&i.rect(17,14,2,2,"#ffd24a"),i.rect(8,12,3,8,f),i.rect(9,13,1,5,a),i.px(9,18,l),i.rect(21,12,3,8,f),i.rect(22,13,1,5,s),i.px(22,18,l),i.rect(11,19,10,2,"#2c333f"),i.rect(15,19,2,2,"#e0b84c"),i.rect(11,21,10,5,f),i.rect(12,21,3,4,a),i.rect(17,21,3,4,s),i.vline(15,21,5,f),i.vline(16,21,5,f),i.rect(11,25,5,4,f),i.rect(12,26,3,2,"#2f3745"),i.px(12,26,"#546072"),i.rect(16,25,5,4,f),i.rect(17,26,3,2,"#2f3745"),i.px(17,26,"#546072")}function Ru(r,e,t){let i=Ce(r,Xt(t));if(e==="decal_hazard"){for(let a=1;a<=5;a++)for(let o=0;o<32;o++){let s=o+a>>2&1;i.px(o,a,s===0?"rgba(230, 179, 46, 0.90)":"rgba(28, 32, 40, 0.85)")}i.hline(0,6,32,"rgba(20, 24, 30, 0.72)");return}let n="rgba(230, 179, 46, 0.85)";e==="decal_blue"?n="rgba(64, 140, 232, 0.85)":e==="decal_teal"?n="rgba(44, 178, 176, 0.85)":e==="decal_red"&&(n="rgba(218, 66, 74, 0.85)"),i.rect(0,1,32,4,n),i.hline(0,5,32,"rgba(20, 26, 36, 0.45)")}function zu(r,e){let t=Ce(r),i=e==="landmark_start",n=i?"#3df288":e==="spawner"?"#c078ff":"#4cc9f0";t.rect(4,4,24,24,"rgba(14, 24, 40, 0.74)"),t.box(4,4,24,24,n),t.rect(2,2,4,1,n),t.rect(2,2,1,4,n),t.rect(26,2,4,1,n),t.rect(29,2,1,4,n),t.rect(2,29,4,1,n),t.rect(2,26,1,4,n),t.rect(26,29,4,1,n),t.rect(29,26,1,4,n),i?(t.hline(12,10,8,"#e6fff0"),t.rect(11,11,2,4,"#e6fff0"),t.hline(12,15,8,"#e6fff0"),t.rect(19,16,2,4,"#e6fff0"),t.hline(12,20,8,"#e6fff0")):(t.hline(9,16,4,n),t.hline(19,16,4,n),t.vline(16,9,4,n),t.vline(16,19,4,n),t.rect(14,14,4,4,"#eef6ff"))}function ye(r){if(typeof document>"u"||typeof document.createElement!="function")return;let e=document.createElement("canvas");e.width=32,e.height=32;let t=null;try{t=e.getContext("2d")}catch{return}if(t)return t.imageSmoothingEnabled=!1,r(t),{source:e,sx:0,sy:0,sw:32,sh:32,width:32,height:32,u0:0,v0:0,u1:1,v1:1}}function Bu(r,e,t){if(r===Vt){if(e==="space"||e.startsWith("space:"))return ye(n=>iu(n,e));if(e==="floor_iron")return ye(nu);if(e==="floor_dark")return ye(ru);if(e==="floor_white")return ye(au);if(e==="floor_plating")return ye(su);if(e==="floor_hazard")return ye(ou);if(e==="floor_engine")return ye(lu);if(e==="floor_catwalk")return ye(n=>Ho(n,!1));let i=/^(r?wall)-(\d+)$/.exec(e);if(i){let n=i[1]==="rwall",a=Number(i[2])&15;return ye(o=>cu(o,a,n))}return}if(r===De){if(e==="grille")return ye(tl);if(e==="lattice")return ye(du);if(e==="catwalk")return ye(n=>Ho(n,!0));if(e==="window")return ye(n=>us(n,!1,!1));if(e==="window_reinforced")return ye(n=>us(n,!0,!1));if(e==="window_spawner")return ye(n=>us(n,!0,!0));if(e==="firedoor")return ye(n=>pu(n,t));if(e.startsWith("airlock"))return ye(n=>uu(n,e,t));if(e.startsWith("computer"))return ye(n=>hu(n,e,t));if(e==="chair"||e==="chair_office")return ye(n=>fu(n,e==="chair_office",t));let i=/^table-(\d+)$/.exec(e);if(i){let n=Number(i[1])&15;return ye(a=>mu(a,n))}return e==="light"?ye(n=>bu(n,t)):e==="apc"?ye(n=>gu(n,t)):e==="airalarm"?ye(n=>vu(n,t)):e==="firealarm"?ye(n=>yu(n,t)):e==="crate"?ye(xu):e.startsWith("closet")?ye(n=>wu(n,e)):e==="vending"?ye(ku):e==="bed"?ye(Su):e==="smes"?ye(Mu):e==="power_terminal"?ye(n=>Tu(n,t)):e==="vent_pump"?ye(n=>Fo(n,!1)):e==="vent_scrubber"?ye(n=>Fo(n,!0)):e==="disposal_bin"?ye(Lu):e.startsWith("decal_")?ye(n=>Ru(n,e,t)):e==="landmark"||e==="landmark_start"||e==="spawner"?ye(n=>zu(n,e)):void 0}if(r===Ki){if(e.startsWith("cable:")){let i=e.slice(6),n=i.lastIndexOf(":"),a=n>=0?i.slice(0,n):i,o=n>=0?i.slice(n+1):"#f2c94c";return ye(s=>Pu(s,a,o))}if(e.startsWith("pipe:")){let i=e.split(":"),n=i[1]||"general",a=i[2]||"smart",o=Number(i[3])||2;return ye(s=>Eu(s,n,a,o,t))}if(e.startsWith("disposal:")){let i=e.slice(9)||"segment";return ye(n=>Iu(n,i,t))}return}if(r===Zn)return e.startsWith("human")?ye(i=>Du(i,e,t)):void 0}function Vu(r,e){return r===Vt?!1:r===Zn?!0:r===Ki?!e.startsWith("cable:"):r===De?e.startsWith("airlock")||e==="firedoor"||e.startsWith("computer")||e==="chair"||e==="chair_office"||e==="light"||e==="apc"||e==="airalarm"||e==="firealarm"||e==="power_terminal"||e.startsWith("decal_"):!1}function il(r){if(!hi(r.icon))return;let e=Vu(r.icon,r.state)?r.dir:2,t=`${r.icon}\0${r.state}\0${e}`;if(hn.has(t))return hn.get(t)??void 0;let i=Bu(r.icon,r.state,e);if(i){if(hn.size>=1024){let n=hn.keys().next().value;n!==void 0&&hn.delete(n)}hn.set(t,i)}return i}var Ou=typeof document<"u"?document.currentScript?.services?.api:void 0,hs=512,cl=48*1024*1024,ju=8*1024*1024,Hu=2048,fs=2048,nl=6,rl=16384,Gr=1024,$u=25,Nu=32,Fu={black:[0,0,0],white:[255,255,255],red:[255,0,0],green:[0,128,0],blue:[0,0,255],cyan:[0,255,255],aqua:[0,255,255],yellow:[255,255,0],orange:[255,165,0],purple:[128,0,128],pink:[255,192,203],gray:[128,128,128],grey:[128,128,128],silver:[192,192,192],gold:[255,215,0],teal:[0,128,128],lime:[0,255,0],maroon:[128,0,0],navy:[0,0,128],olive:[128,128,0],fuchsia:[255,0,255],magenta:[255,0,255],brown:[165,42,42],darkred:[139,0,0],darkgreen:[0,100,0],darkblue:[0,0,139],darkgray:[169,169,169],darkgrey:[169,169,169],lightgray:[211,211,211],lightgrey:[211,211,211],lightblue:[173,216,230],lightgreen:[144,238,144],indigo:[75,0,130],violet:[238,130,238],coral:[255,127,80],crimson:[220,20,60],turquoise:[64,224,208],tan:[210,180,140],beige:[245,245,220]},al={NORTH:1,SOUTH:2,EAST:4,WEST:8,NORTHEAST:5,SOUTHEAST:6,NORTHWEST:9,SOUTHWEST:10},dl=new Set(ds);function fi(r){return r<0?0:r>1?1:r}function Gn(r){let e=r.trim();return!e||e==="null"?null:e.length>=2&&(e.startsWith('"')&&e.endsWith('"')||e.startsWith("'")&&e.endsWith("'"))?e.slice(1,-1).replace(/\\(["'\\])/g,"$1"):e}function Fr(r){if(!r)return"";let e=Gn(r)??"";return e=e.trim().replace(/\\/g,"/").replace(/^\.\//,"").replace(/^\/+/,""),!e||e.length>512||/[\0-\x1f\x7f:%?#]/.test(e)||e.split("/").some(i=>!i||i==="."||i==="..")?"":e}function Vi(r){let e=r.trim();if(!e||e==="null")return;let t=Number(e);return Number.isFinite(t)?t:void 0}function Zu(r){let e=r.trim();if(!e)return;let t=e.toUpperCase();if(t in al)return al[t];let i=Number(e);if(Number.isInteger(i)&&dl.has(i))return i}function Wu(r){let e=r.path||"";return r.kind==="area"||e.startsWith("/area")?1:r.kind==="turf"||e.startsWith("/turf")?2:r.kind==="mob"||e.startsWith("/mob")?4:/\/(effect\/decal|effect\/turf_decal)(\/|$)/i.test(e)?2.04:/\/(disposalpipe|disposal_pipe|disposal_pipes|disposals?\/pipe)/i.test(e)?2.35:/\/(atmospherics\/pipe|atmospherics\/components|pipe|pipes)(\/|$)/i.test(e)?2.4:/\/(cable|wire|wiring)(\/|$)/i.test(e)?2.44:/\/(effect\/mapping_helpers|effect\/spawner|effect\/abstract|effect\/landmark|effect\/trigger|effect\/light_emitter)(\/|$)/i.test(e)?10:3}function sl(r,e){let t=e!==void 0&&Number.isFinite(e)?fi(e/255):1;if(r==null)return[1,1,1,t];let i=Gn(String(r));if(!i)return[1,1,1,t];let n=i.trim().toLowerCase();if(!n||n==="null"||n==="none")return[1,1,1,t];if(n.startsWith("#")){let s=n.slice(1);if(s.length===3&&/^[0-9a-f]{3}$/.test(s)){let l=parseInt(s[0],16)/15,c=parseInt(s[1],16)/15,d=parseInt(s[2],16)/15;return[l,c,d,t]}if(s.length===4&&/^[0-9a-f]{4}$/.test(s)){let l=parseInt(s[0],16)/15,c=parseInt(s[1],16)/15,d=parseInt(s[2],16)/15,h=parseInt(s[3],16)/15;return[l,c,d,fi(h*t)]}if(s.length===6&&/^[0-9a-f]{6}$/.test(s)){let l=parseInt(s.slice(0,2),16)/255,c=parseInt(s.slice(2,4),16)/255,d=parseInt(s.slice(4,6),16)/255;return[l,c,d,t]}if(s.length===8&&/^[0-9a-f]{8}$/.test(s)){let l=parseInt(s.slice(0,2),16)/255,c=parseInt(s.slice(2,4),16)/255,d=parseInt(s.slice(4,6),16)/255,h=parseInt(s.slice(6,8),16)/255;return[l,c,d,fi(h*t)]}return[1,1,1,t]}let a=Fu[n];if(a)return[a[0]/255,a[1]/255,a[2]/255,t];let o=/^rgba?\(\s*([+-]?\d+(?:\.\d+)?)\s*,\s*([+-]?\d+(?:\.\d+)?)\s*,\s*([+-]?\d+(?:\.\d+)?)(?:\s*,\s*([+-]?\d+(?:\.\d+)?))?\s*\)$/.exec(n);if(o){let s=fi(Number(o[1])/255),l=fi(Number(o[2])/255),c=fi(Number(o[3])/255),d=1;if(o[4]!==void 0){let h=Number(o[4]);d=h>1?fi(h/255):fi(h)}return[s,l,c,fi(d*t)]}return[1,1,1,t]}function fn(r,e){if(!r||!e)return;let t=r.types;if(!t)return;let i=e.trim();if(!i)return;let n=t[i];if(n)return n;for(;;){let a=i.lastIndexOf("/");if(a<=0)break;i=i.slice(0,a);let o=t[i];if(o)return o}}function Gu(r){return typeof ImageBitmap<"u"&&r instanceof ImageBitmap}function ti(r){if(Gu(r))try{r.close()}catch{}else typeof HTMLImageElement<"u"&&r instanceof HTMLImageElement&&r.removeAttribute("src")}function ms(r,e="image/png"){let t=r.includes(",")?r.slice(r.indexOf(",")+1):r,i=atob(t),n=new Uint8Array(i.length);for(let a=0;a<i.length;a++)n[a]=i.charCodeAt(a);return new Blob([n],{type:e})}async function Zr(r,e){if(e.throwIfAborted(),typeof createImageBitmap=="function"){let n=await createImageBitmap(r);return e.aborted&&(n.close(),e.throwIfAborted()),n}let t=URL.createObjectURL(r),i=new Image;try{return i.src=t,await i.decode(),e.throwIfAborted(),i}finally{URL.revokeObjectURL(t)}}function Wr(r){return typeof HTMLImageElement<"u"&&r instanceof HTMLImageElement?{w:r.naturalWidth||r.width,h:r.naturalHeight||r.height}:{w:r.width,h:r.height}}function Xu(r,e){if(r===1)return 0;if(r===4){let t=Ro.indexOf(e);return t>=0?t:e&2?0:e&1?1:e&4?2:e&8?3:0}if(r===8){let t=ds.indexOf(e);return t>=0?t:0}return 0}function ol(r){if(!r||!Array.isArray(r.states))return!1;let{width:e,height:t,cols:i,rows:n,sheet_width:a,sheet_height:o}=r;return!(![e,t,i,n,a,o].every(s=>Number.isSafeInteger(s)&&s>0)||e>Gr||t>Gr||a>rl||o>rl||a*o>cl||i*e>a||n*t>o)}function ll(r){let e=new Map,t=[],i=new Set;for(let n of r){i.has(n.name)||(i.add(n.name),t.push(n.name));let a=e.get(n.name);(!a||a.movement&&!n.movement)&&e.set(n.name,n)}return{map:e,names:t}}var Xr=class{constructor(e,t){this._onInvalidate=e;this.apiClient=t??Ou}_onInvalidate;index;controller=new AbortController;apiClient;spritesCached=0;gagsCached=0;sheetPixels=0;gagsPixels=0;lastSheet;sheets=new Map;failedSheets=new Set;queuedSheets=new Set;viewportKey="";evictedSheets=new Set;evictedGags=new Set;sheetQueue=[];activeSheetLoads=0;bundleEndpointUnsupported=!1;gagsCache=new Map;gagsQueued=new Map;gagsInFlight=new Set;gagsFlushTimer;spriteResolveUnsupported=!1;watchers=new Set;evictionListeners=new Set;notifyScheduled=!1;setIndex(e){this.index=e,this.evictedSheets.clear(),this.evictedGags.clear(),this.scheduleNotify()}beginViewport(e){this.viewportKey!==e&&(this.viewportKey=e,this.evictedSheets.clear(),this.evictedGags.clear())}getIndex(){return this.index}resolveVisual(e){let t=fn(this.index,e.path),i=Fr(t?.icon),n=t?.icon_state??"",a=t?.icon_state!==void 0&&t?.icon_state!==null,o=t?.dir&&dl.has(t.dir)?t.dir:2,s=t?.color,l=t?.alpha,c=t?.layer??Wu(e),d=t?.plane??0,h=t?.pixel_x??0,f=t?.pixel_y??0,b=t?.pixel_w??0,x=t?.pixel_z??0,k=t?.invisibility??0,T=t?.greyscale_config,v=t?.greyscale_colors;if(e.vars&&e.vars.length>0)for(let E of e.vars){let M=E.key,C=E.value;switch(M){case"icon":i=Fr(C);break;case"icon_state":{n=Gn(C)??"",a=!0;break}case"dir":{let A=Zu(C);A!==void 0&&(o=A);break}case"color":s=C.trim()==="null"?null:C;break;case"alpha":{let A=Vi(C);A!==void 0&&(l=A);break}case"layer":{let A=Vi(C);A!==void 0&&(c=A);break}case"plane":{let A=Vi(C);A!==void 0&&(d=A);break}case"pixel_x":{let A=Vi(C);A!==void 0&&(h=A);break}case"pixel_y":{let A=Vi(C);A!==void 0&&(f=A);break}case"pixel_w":{let A=Vi(C);A!==void 0&&(b=A);break}case"pixel_z":{let A=Vi(C);A!==void 0&&(x=A);break}case"invisibility":{let A=Vi(C);A!==void 0&&(k=A);break}case"greyscale_config":T=Gn(C);break;case"greyscale_colors":v=Gn(C);break;default:break}}!a&&t?.base_icon_state&&(n=t.base_icon_state);let L=T&&T.trim()&&T.trim()!=="null"?T.trim():null,_=v&&v.trim()&&v.trim()!=="null"?v.trim():null,y=Io(s),w=!!(i&&!hi(i)&&this.failedSheets.has(i));if((!i||w)&&!L){let E=el(e);if(!E)return;E.plane=d,t?.layer!=null&&(E.layer=c),E.pixelX=h+b,E.pixelY=f+x,E.matrix=y;let M=sl(s,l);return t?.color&&!e.vars?.some(C=>C.key==="color")?E.color=M:E.color[3]=M[3],E}return{icon:i,state:n,dir:o,color:sl(s,l),matrix:y,layer:c,plane:d,pixelX:h+b,pixelY:f+x,invisibility:k,gagsConfig:L,gagsColors:_}}getSprite(e){if(this.controller.signal.aborted)return;if(hi(e.icon))return il(e);if(e.gagsConfig){let n=`${e.icon}\0${e.gagsConfig}\0${e.gagsColors??""}\0${e.state}\0${e.dir}`;if(this.gagsCache.has(n)){let a=this.gagsCache.get(n);if(a)return this.touchGagsLru(n,a),a}else this.enqueueGags({key:n,config:e.gagsConfig,colors:e.gagsColors??"",icon:e.icon,state:e.state,dir:e.dir})}let t=e.icon;if(!t)return;let i=this.sheets.get(t);if(!i){this.enqueueSheet(t);return}return i!==this.lastSheet&&(this.sheets.delete(t),this.sheets.set(t,i),this.lastSheet=i),this.extractSpriteFromSheet(i,e.state,e.dir)}hasSheetState(e,t){if(hi(e))return Xo(e,t);let i=Fr(e);if(!i)return!1;let n=this.sheets.get(i);if(!n){this.enqueueSheet(i);return}return n.stateMap.has(t)}getTypeThumbnail(e,t=2){let a={kind:fn(this.index,e)?.kind??(e.startsWith("/turf")?"turf":e.startsWith("/area")?"area":e.startsWith("/mob")?"mob":"obj"),path:e,vars:t!==2?[{key:"dir",value:String(t)}]:[]},o=this.resolveVisual(a);if(o)return this.getSprite(o)}getSheetStates(e){if(hi(e))return Uo(e);let t=Fr(e);if(!t)return;let i=this.sheets.get(t);if(!i){this.enqueueSheet(t);return}return i.stateNames}getStats(){return{sheetsLoaded:this.sheets.size,spritesCached:this.spritesCached,gagsCached:this.gagsCached,pending:this.activeSheetLoads+this.sheetQueue.length+this.gagsQueued.size+this.gagsInFlight.size}}watch(e){return this.watchers.add(e),()=>{this.watchers.delete(e)}}onEvict(e){return this.evictionListeners.add(e),()=>{this.evictionListeners.delete(e)}}dispose(){this.controller.abort(),this.gagsFlushTimer!==void 0&&(clearTimeout(this.gagsFlushTimer),this.gagsFlushTimer=void 0),this.sheetQueue.length=0,this.queuedSheets.clear(),this.evictedSheets.clear(),this.evictedGags.clear(),this.failedSheets.clear(),this.gagsQueued.clear(),this.gagsInFlight.clear();for(let e of this.sheets.values())this.notifyEvict(e.image),ti(e.image);this.sheets.clear(),this.lastSheet=void 0,this.sheetPixels=this.gagsPixels=this.spritesCached=this.gagsCached=0;for(let e of this.gagsCache.values())e&&(this.notifyEvict(e.source),ti(e.source));this.gagsCache.clear(),this.watchers.clear(),this.evictionListeners.clear()}notifyEvict(e){for(let t of this.evictionListeners)try{t(e)}catch{}}scheduleNotify(){this.notifyScheduled||this.controller.signal.aborted||(this.notifyScheduled=!0,queueMicrotask(()=>{if(this.notifyScheduled=!1,!this.controller.signal.aborted){this._onInvalidate();for(let e of this.watchers)try{e()}catch{}}}))}extractSpriteFromSheet(e,t,i){let n=`${t}\0${i}`;if(e.sprites.has(n))return e.sprites.get(n)??void 0;e.sprites.size>=Hu&&(e.sprites.delete(e.sprites.keys().next().value),this.spritesCached--),this.spritesCached++;let a=e.stateMap.get(t);if(!a&&t&&(a=e.stateMap.get(`${t}-0`)),!a&&t){let x=t.toLowerCase();for(let[k,T]of e.stateMap)if(k.toLowerCase()===x){a=T;break}}if(!a&&t===""&&e.meta.states.length===1&&(a=e.meta.states[0]),!a||a.frames<1){e.sprites.set(n,null);return}let o=a.dirs===8||a.dirs===4?a.dirs:1,s=Xu(o,i),l=zo(a.first_slot,o,s,0),c=e.meta.cols*e.meta.rows;if(!Number.isSafeInteger(l)||l<0||l>=c){e.sprites.set(n,null);return}let d=Bo(l,e.meta.cols,e.meta.width,e.meta.height),h=e.meta.sheet_width,f=e.meta.sheet_height,b={source:e.image,sx:d.x,sy:d.y,sw:d.width,sh:d.height,width:e.meta.width,height:e.meta.height,u0:d.x/h,v0:d.y/f,u1:(d.x+d.width)/h,v1:(d.y+d.height)/f};return e.sprites.set(n,b),b}enqueueSheet(e){this.controller.signal.aborted||this.sheets.has(e)||this.failedSheets.has(e)||this.queuedSheets.has(e)||this.queuedSheets.size>=hs||this.evictedSheets.size>=hs||this.evictedSheets.has(e)||(this.queuedSheets.add(e),this.activeSheetLoads<nl?this.loadSheet(e):this.sheetQueue.push(e))}async loadSheet(e){this.activeSheetLoads++;let{signal:t}=this.controller;try{let i=await this.fetchSheetMetaAndImage(e,t);if(t.throwIfAborted(),!i){this.failedSheets.add(e),this.scheduleNotify();return}this.insertSheetLru(i),this.scheduleNotify()}catch{t.aborted||(this.failedSheets.add(e),this.scheduleNotify())}finally{if(this.queuedSheets.delete(e),this.activeSheetLoads--,!t.aborted&&this.sheetQueue.length>0&&this.activeSheetLoads<nl){let i=this.sheetQueue.shift();this.loadSheet(i)}}}insertSheetLru(e){this.lastSheet=e;let t=e.meta.sheet_width*e.meta.sheet_height,i=this.sheets.get(e.path);for(i&&(this.sheets.delete(e.path),this.spritesCached-=i.sprites.size,this.sheetPixels-=i.meta.sheet_width*i.meta.sheet_height,this.notifyEvict(i.image),ti(i.image));this.sheets.size>=hs||this.sheetPixels+t>cl;){let n=this.sheets.keys().next().value;if(n===void 0)break;let a=this.sheets.get(n);this.sheets.delete(n),this.evictedSheets.add(n),a&&(this.spritesCached-=a.sprites.size,this.sheetPixels-=a.meta.sheet_width*a.meta.sheet_height,this.notifyEvict(a.image),ti(a.image))}this.sheetPixels+=t,this.sheets.set(e.path,e)}async fetchSheetMetaAndImage(e,t){if(!this.bundleEndpointUnsupported)try{let c=await this.apiRequest("atelier/dmi/bundle",{query:{path:e},signal:t});t.throwIfAborted();let d=c.meta??(c.states?{path:c.path??e,width:c.width??32,height:c.height??32,sheet_width:c.sheet_width??32,sheet_height:c.sheet_height??32,cols:c.cols??1,rows:c.rows??1,states:c.states}:void 0),h=c.png_base64??c.image_base64??c.data_url;if(ol(d)&&typeof h=="string"&&h.length>0){let f=ms(h,"image/png"),b=await Zr(f,t),x=Wr(b);if(x.w===d.sheet_width&&x.h===d.sheet_height){let{map:k,names:T}=ll(d.states);return{path:e,meta:d,image:b,stateMap:k,stateNames:T,sprites:new Map}}ti(b)}}catch(c){if(t.aborted)throw c;let d=c?.status;(d===404||d===405||d===501)&&(this.bundleEndpointUnsupported=!0)}let[i,n]=await Promise.all([this.apiRequest("atelier/dmi/meta",{query:{path:e},signal:t,wrap:"meta"}),this.fetchImageBlob(e,t)]);if(t.throwIfAborted(),!ol(i))return;let a=await Zr(n,t),o=Wr(a);if(o.w!==i.sheet_width||o.h!==i.sheet_height){ti(a);return}let{map:s,names:l}=ll(i.states);return{path:e,meta:i,image:a,stateMap:s,stateNames:l,sprites:new Map}}async apiRequest(e,t={}){if(this.apiClient)return this.apiClient.request(e,t);let i=new URLSearchParams;if(t.query)for(let[c,d]of Object.entries(t.query))d!==void 0&&i.set(c,String(d));let n=e.startsWith("/api/v1/")?e:`/api/v1/${e.replace(/^\/+/,"")}`,a=i.toString()?`${n}?${i.toString()}`:n,o=await fetch(a,{method:t.method??"GET",signal:t.signal,cache:"no-store",credentials:"same-origin",headers:{Accept:"application/json",...t.body?{"Content-Type":"application/json"}:{}},body:t.body?JSON.stringify(t.body):void 0});if(!o.ok){let c=new Error(`HTTP ${o.status}`);throw c.status=o.status,c}let s=await o.json(),l=s?.data??s;return t.wrap&&l&&typeof l=="object"&&t.wrap in l?l[t.wrap]:l}async fetchImageBlob(e,t){let i=this.apiClient?.token??"",n=this.apiClient?.bridgeToken??"",a=await fetch("/api/v1/atelier/dmi/image?path="+encodeURIComponent(e),{signal:t,cache:"no-store",redirect:"error",credentials:"same-origin",headers:{Accept:"image/png",...i?{Authorization:"Bearer "+i}:{},...n?{"X-DMRun-Token":n}:{}}});if(t.throwIfAborted(),a.status===401&&this.apiClient?.onUnauthorized(),!a.ok){let s=new Error(`HTTP ${a.status}`);throw s.status=a.status,s}let o=a.headers.get("content-type")??"";if(o&&!o.startsWith("image/png"))throw new Error("unexpected content-type for dmi/image");return a.blob()}touchGagsLru(e,t){this.gagsCache.delete(e),this.gagsCache.set(e,t)}insertGagsLru(e,t){if(this.controller.signal.aborted){t&&ti(t.source);return}t&&(t.sw>Gr||t.sh>Gr)&&(ti(t.source),t=null);let i=t?t.sw*t.sh:0,n=this.gagsCache.get(e);for(n&&(this.gagsCache.delete(e),this.gagsCached--,this.gagsPixels-=n.sw*n.sh,this.notifyEvict(n.source),ti(n.source));this.gagsCache.size>=fs||this.gagsPixels+i>ju;){let a=this.gagsCache.keys().next().value;if(a===void 0)break;let o=this.gagsCache.get(a);this.gagsCache.delete(a),this.evictedGags.add(a),o&&(this.gagsCached--,this.gagsPixels-=o.sw*o.sh,this.notifyEvict(o.source),ti(o.source))}t&&this.gagsCached++,this.gagsPixels+=i,this.gagsCache.set(e,t)}enqueueGags(e){this.controller.signal.aborted||this.spriteResolveUnsupported||this.gagsCache.has(e.key)||this.gagsQueued.has(e.key)||this.gagsInFlight.has(e.key)||this.gagsQueued.size>=fs||this.evictedGags.size>=fs||this.evictedGags.has(e.key)||(this.gagsQueued.set(e.key,e),this.scheduleGags())}scheduleGags(){!this.controller.signal.aborted&&this.gagsQueued.size&&!this.gagsInFlight.size&&this.gagsFlushTimer===void 0&&(this.gagsFlushTimer=setTimeout(()=>{this.gagsFlushTimer=void 0,this.flushGagsQueue()},$u))}async flushGagsQueue(){if(this.controller.signal.aborted||this.gagsQueued.size===0)return;let e=[];for(let[i,n]of this.gagsQueued)if(e.push(n),this.gagsQueued.delete(i),this.gagsInFlight.add(i),e.length>=Nu)break;let{signal:t}=this.controller;try{let i=await this.apiRequest("atelier/sprite/resolve",{method:"POST",body:{items:e.map(s=>({id:s.key,greyscale_config:s.config,greyscale_colors:s.colors||void 0,icon:s.icon||void 0,icon_state:s.state,dir:s.dir}))},signal:t});t.throwIfAborted();let n=Array.isArray(i)?i:i.results??i.items??i.sprites??[],a=new Map;for(let s=0;s<n.length;s++){let l=n[s],c=l.id??l.key??e[s]?.key;c&&a.set(c,l)}let o=!1;await Promise.all(e.map(async s=>{let l=a.get(s.key),c=l?.png_base64??l?.image_base64??l?.data_url;if(!c){this.insertGagsLru(s.key,null);return}try{let d=ms(c,"image/png"),h=await Zr(d,t),f=Wr(h),b=l?.width||f.w,x=l?.height||f.h,k={source:h,sx:0,sy:0,sw:f.w,sh:f.h,width:b,height:x,u0:0,v0:0,u1:1,v1:1};this.insertGagsLru(s.key,k),o=!0}catch{this.insertGagsLru(s.key,null)}})),o&&this.scheduleNotify()}catch(i){if(!t.aborted){let n=i?.status;if(n===404||n===405||n===501){this.spriteResolveUnsupported=!0,this.gagsQueued.clear();let a=!1;for(let o of e){if(t.aborted)break;if(!o.config.toLowerCase().endsWith(".json")){this.insertGagsLru(o.key,null);continue}try{let s=o.colors.match(/#[0-9a-fA-F]{3,8}/g)??[],l=await this.apiRequest("atelier/gags/render",{method:"POST",body:{config_path:o.config,icon_state:o.state||void 0,icon_path:o.icon||void 0,colors:s,dir:o.dir,frame:0},signal:t});if(l?.png_base64){let c=ms(l.png_base64,"image/png"),d=await Zr(c,t),h=Wr(d);this.insertGagsLru(o.key,{source:d,sx:0,sy:0,sw:h.w,sh:h.h,width:l.width||h.w,height:l.height||h.h,u0:0,v0:0,u1:1,v1:1}),a=!0;continue}}catch{}this.insertGagsLru(o.key,null)}a&&this.scheduleNotify()}else for(let a of e)this.insertGagsLru(a.key,null)}}finally{for(let i of e)this.gagsInFlight.delete(i.key);this.scheduleGags()}}};var ul=["area","turf","cables","pipes","disposals","decals","objects","mobs","helpers"],Uu=/\/(effect\/mapping_helpers|effect\/spawner|effect\/abstract|effect\/landmark|effect\/trigger|effect\/light_emitter)(\/|$)/i,Yu=/\/(effect\/decal|effect\/turf_decal)(\/|$)/i,Ku=/\/(cable|wire|wiring)(\/|$)/i,qu=/\/(disposalpipe|disposal_pipe|disposal_pipes|disposals?\/pipe)/i,Ju=/\/(atmospherics\/pipe|atmospherics\/components|pipe|pipes)(\/|$)/i,Qu=/(?:\/layer_?|[_-]l)([1-5])(?=\/|$)/i;function qi(r={}){return{area:!0,turf:!0,cables:!0,pipes:!0,disposals:!0,decals:!0,objects:!0,mobs:!0,helpers:!1,...r}}function Ji(r={}){return{area:!1,turf:!1,cables:!1,pipes:!1,disposals:!1,decals:!1,objects:!1,mobs:!1,helpers:!1,...r}}function Qi(){return{1:!0,2:!0,3:!0,4:!0,5:!0}}function pl(){return{visible:qi(),locked:Ji(),pipeLayers:Qi(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]}}var ep={all:{visible:qi({helpers:!0}),locked:Ji(),pipeLayers:Qi(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]},structure:{visible:qi({area:!1,turf:!0,cables:!1,pipes:!1,disposals:!1,decals:!1,objects:!0,mobs:!1,helpers:!1}),locked:Ji(),pipeLayers:Qi(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]},atmos:{visible:qi({area:!1,turf:!0,cables:!1,pipes:!0,disposals:!0,decals:!1,objects:!1,mobs:!1,helpers:!1}),locked:Ji(),pipeLayers:Qi(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]},power:{visible:qi({area:!1,turf:!0,cables:!0,pipes:!1,disposals:!1,decals:!1,objects:!1,mobs:!1,helpers:!1}),locked:Ji(),pipeLayers:Qi(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]},areas:{visible:qi({area:!0,turf:!0,cables:!1,pipes:!1,disposals:!1,decals:!1,objects:!1,mobs:!1,helpers:!1}),locked:Ji(),pipeLayers:Qi(),areaTint:!0,areaLabels:!0,includePaths:[],excludePaths:[]},playview:{visible:qi({area:!1,turf:!0,cables:!0,pipes:!0,disposals:!0,decals:!0,objects:!0,mobs:!0,helpers:!1}),locked:Ji(),pipeLayers:Qi(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]}};function tp(r){return{visible:{...r.visible},locked:{...r.locked},pipeLayers:{...r.pipeLayers},areaTint:r.areaTint,areaLabels:r.areaLabels,includePaths:[...r.includePaths],excludePaths:[...r.excludePaths]}}function hl(r,e){let t=tp(ep[r]);return e&&(t.locked={...e.locked}),t}function fl(r,e){if(r.vars?.length)for(let t=r.vars.length-1;t>=0;t--){let i=r.vars[t];if(i.key===e){let n=Number(i.value.trim());return Number.isFinite(n)?n:void 0}}}function mi(r,e){let t=r.path||"";return r.kind==="area"||t==="/area"||t.startsWith("/area/")?"area":r.kind==="turf"||t==="/turf"||t.startsWith("/turf/")?"turf":r.kind==="mob"||t==="/mob"||t.startsWith("/mob/")?"mobs":Uu.test(t)?"helpers":Yu.test(t)?"decals":Ku.test(t)?"cables":qu.test(t)?"disposals":Ju.test(t)?"pipes":(fl(r,"invisibility")??e?.invisibility??0)>=100?"helpers":"objects"}function Xn(r,e){let t=fl(r,"piping_layer");if(t!==void 0&&Number.isInteger(t)&&t>=1&&t<=5)return t;let i=e?.piping_layer;if(typeof i=="number"&&Number.isInteger(i)&&i>=1&&i<=5)return i;let n=Qu.exec(r.path||"");if(n){let a=Number(n[1]);if(a>=1&&a<=5)return a}}function mt(r,e,t){let i=mi(r,t);if(!e.visible[i])return!1;if(i==="pipes"){let o=Xn(r,t);if(o!==void 0&&o>=1&&o<=5&&e.pipeLayers[o]===!1)return!1}let n=e.includePaths&&e.includePaths.length>0,a=e.excludePaths&&e.excludePaths.length>0;if(n||a){let o=(r.path||"").toLowerCase();if(n){let s=!1,l=!1;for(let c of e.includePaths){let d=c.trim().toLowerCase();if(d&&(s=!0,o.includes(d))){l=!0;break}}if(s&&!l)return!1}if(a)for(let s of e.excludePaths){let l=s.trim().toLowerCase();if(l&&o.includes(l))return!1}}return!0}function We(r,e,t){let i=mi(r,t);return!!e.locked[i]}function ml(r){let e=2166136261;for(let t=0;t<r.length;t++)e=Math.imul(e^r.charCodeAt(t),16777619);return(e>>>0)%360}function Un(r,e=.35){return`hsla(${ml(r)}, 78%, 55%, ${e})`}function mn(r,e=.35){let t=ml(r)/60,i=.78,n=.55,a=(1-Math.abs(2*n-1))*i,o=a*(1-Math.abs(t%2-1)),s=n-a/2,l=0,c=0,d=0;return t<1?(l=a,c=o):t<2?(l=o,c=a):t<3?(c=a,d=o):t<4?(c=o,d=a):t<5?(l=o,d=a):(l=a,d=o),[l+s,c+s,d+s,e]}function Ur(r,e=""){let t=e.toLowerCase();switch(r){case"turf":return t.includes("space")||t.includes("openspace")||t.includes("open_space")?[.05,.08,.14,.35]:t.includes("wall")?[.36,.42,.52,1]:t.includes("plating")?[.28,.32,.38,1]:t.includes("floor")||t.includes("carpet")?[.46,.5,.56,1]:t.includes("lava")?[.85,.32,.12,1]:t.includes("water")||t.includes("chasm")?[.14,.3,.52,1]:[.3,.35,.42,1];case"cables":return[.98,.75,.25,.85];case"pipes":return[.25,.82,.96,.85];case"disposals":return[.68,.52,.38,.85];case"decals":return[.55,.62,.7,.45];case"mobs":return[.42,.92,.58,.92];case"helpers":return[.86,.45,.96,.68];case"area":return mn(e,.28);default:return t.includes("window")||t.includes("grille")?[.42,.76,.94,.78]:t.includes("door")||t.includes("airlock")?[.74,.66,.44,.92]:t.includes("table")||t.includes("rack")||t.includes("chair")?[.56,.64,.72,.88]:t.includes("machinery")||t.includes("computer")?[.34,.68,.88,.9]:[.64,.7,.78,.82]}}function ip(r){return r==="/area"||r.startsWith("/area/")?"area":r==="/turf"||r.startsWith("/turf/")?"turf":r==="/obj"||r.startsWith("/obj/")?"obj":r==="/mob"||r.startsWith("/mob/")?"mob":"unknown"}var np=9,ys=10,rp=13,ap=32,en=34,sp=39,bs=40,gs=41,Yn=42,bl=44,Oi=47,op=59,gl=61,lp=92,Kn=123,vs=125;function vl(r){return r===ap||r===np||r===ys||r===rp||r===12||r===11}function bi(r,e){let t=r.length;for(;e<t;){let i=r.charCodeAt(e);if(vl(i)){e++;continue}if(i===Oi&&e+1<t){let n=r.charCodeAt(e+1);if(n===Oi){for(e+=2;e<t&&r.charCodeAt(e)!==ys;)e++;continue}if(n===Yn){for(e+=2;e+1<t&&!(r.charCodeAt(e)===Yn&&r.charCodeAt(e+1)===Oi);)e++;e=Math.min(t,e+2);continue}}break}return e}function yl(r,e,t){let i=r.length,n=e+1;for(;n<i;){let a=r.charCodeAt(n);if(a===lp){n+=2;continue}if(a===t)return n+1;n++}return i}function cp(r,e){let t=r.length,i=[],n=e,a=n,o=0,s=0;for(;n<t;){let c=r.charCodeAt(n);if(c===Kn&&n+1<t&&r.charCodeAt(n+1)===en){for(n+=2;n+1<t&&!(r.charCodeAt(n)===en&&r.charCodeAt(n+1)===vs);)n++;n=Math.min(t,n+2);continue}if(c===en||c===sp){n=yl(r,n,c);continue}if(c===Oi&&n+1<t){let d=r.charCodeAt(n+1);if(d===Oi){for(n+=2;n<t&&r.charCodeAt(n)!==ys;)n++;continue}if(d===Yn){for(n+=2;n+1<t&&!(r.charCodeAt(n)===Yn&&r.charCodeAt(n+1)===Oi);)n++;n=Math.min(t,n+2);continue}}if(c===bs){o++,n++;continue}if(c===gs){o>0&&o--,n++;continue}if(c===Kn){s++,n++;continue}if(c===vs){if(s===0&&o===0){i.push(r.slice(a,n)),n++;break}s>0&&s--,n++;continue}if(c===op&&o===0&&s===0){i.push(r.slice(a,n)),n++,a=n;continue}n++}let l=[];for(let c of i){let d=c.trim();if(!d)continue;let h=d.indexOf("=");if(h<0)continue;let f=d.slice(0,h).trim(),b=d.slice(h+1).trim();f&&l.push({key:f,value:b})}return{vars:l,end:n}}function dp(r,e){let t=r.length,i=[],n=e;for(;n<t;){for(n=bi(r,n);n<t&&r.charCodeAt(n)===bl;)n++,n=bi(r,n);if(n>=t)break;if(r.charCodeAt(n)===gs){n++;break}let a=n;for(;n<t;){let l=r.charCodeAt(n);if(vl(l)||l===Kn||l===bl||l===gs)break;if(l===Oi&&n+1<t){let c=r.charCodeAt(n+1);if(c===Oi||c===Yn)break}n++}let o=r.slice(a,n).trim(),s=[];if(n=bi(r,n),n<t&&r.charCodeAt(n)===Kn){let l=cp(r,n+1);s=l.vars,n=l.end}o?i.push({kind:ip(o),path:o,vars:s}):n===a&&n++}return{stack:i,end:n}}function up(r){let e=r.length,t=r.charCodeAt(0)===65279?1:0,i=new Map,n=[],a=new Set,o=0,s=!1;for(;t<e&&(t=bi(r,t),!(t>=e));){let c=r.charCodeAt(t);if(c===en){let d=yl(r,t,en),h=r.slice(t+1,Math.max(t+1,d-1));if(h.length>0&&o===0&&(o=h.length),t=bi(r,d),t<e&&r.charCodeAt(t)===gl&&(t=bi(r,t+1)),t<e&&r.charCodeAt(t)===bs){let f=t,b=dp(r,t+1);t=b.end,!s&&r.slice(f,t).includes(`
`)&&(s=!0),h.length>0&&i.set(h,b.stack)}continue}if(c===bs){let d=t+1,h=r.indexOf(")",d);if(h<0)break;let f=r.slice(d,h).split(","),b=Number.parseInt(f[0]?.trim()??"",10),x=Number.parseInt(f[1]?.trim()??"",10),k=Number.parseInt(f[2]?.trim()??"",10);if(t=bi(r,h+1),t<e&&r.charCodeAt(t)===gl&&(t=bi(r,t+1)),t<e&&r.charCodeAt(t)===Kn&&(t=bi(r,t+1)),t>=e||r.charCodeAt(t)!==en){t++;continue}let T=t+1,v=T;for(;v<e&&!(r.charCodeAt(v)===en&&(v+1>=e||r.charCodeAt(v+1)===vs));)v++;let L=r.slice(T,v);if(t=Math.min(e,v+2),Number.isFinite(b)&&Number.isFinite(x)&&Number.isFinite(k)&&b>=1&&x>=1&&k>=1){let _=[];for(let y of L.split(/\r?\n/)){let w=y.trim();w.length>0&&_.push(w)}_.length>0&&(n.push({x0:b,y0:x,z0:k,rows:_}),a.add(k))}continue}t++}if(i.size===0||n.length===0||o===0)throw new Error("Invalid or empty .dmm file");let l=Array.from(a).sort((c,d)=>c-d);return{dict:i,blocks:n,zLevels:l,keyLen:o,tgm:s}}var qn=4096*4096;function bn(r,e,t){if(![r,e,t].every(i=>Number.isSafeInteger(i)&&i>0)||r>4096||e>4096||r*e*t>qn)throw new Error(`DMM dimensions ${r}x${e}x${t} exceed browser limit`)}function pp(r,e,t,i=qn){let{dict:n,blocks:a,zLevels:o,keyLen:s,tgm:l}=r,c=1,d=1;for(let b of a)if(b.z0===t){d=Math.max(d,b.y0+b.rows.length-1);for(let x of b.rows){let k=Math.floor(x.length/s);k>0&&(c=Math.max(c,b.x0+k-1))}}if(bn(c,d,1),c*d>i)throw new Error("DMM exceeds browser tile budget");let h=new Array(c*d).fill(null),f=Object.create(null);for(let b of a){if(b.z0!==t)continue;let x=b.rows.length;for(let k=0;k<x;k++){let T=b.rows[k],v=b.y0+(x-1-k);if(v<1||v>d)continue;let L=Math.floor(T.length/s),_=(v-1)*c;for(let y=0;y<L;y++){let w=b.x0+y;if(w<1||w>c)continue;let E=T.slice(y*s,(y+1)*s),M=n.get(E);M&&(h[_+(w-1)]=E,E in f||(f[E]=M))}}}return{path:e,sha256:"",tgm:l,width:c,height:d,z:t,z_levels:o,x:1,y:1,keys:h,dictionary:f}}function Yr(r,e,t=qn){let i=up(r),n=new Map;for(let a of i.blocks){let o=n.get(a.z0);o?o.push(a):n.set(a.z0,[a])}return i.zLevels.map(a=>{let o=pp({...i,blocks:n.get(a)},e,a,t);return t-=o.keys.length,o})}var hp=200,fp={1:4,4:2,2:8,8:1,5:6,6:10,10:9,9:5};var mp={1:1,2:2,4:8,8:4,5:9,9:5,6:10,10:6},bp={1:2,2:1,4:4,8:8,5:6,6:5,9:10,10:9};function nt(r){return r==="/area"||r.startsWith("/area/")?"area":r==="/turf"||r.startsWith("/turf/")?"turf":r==="/obj"||r.startsWith("/obj/")?"obj":r==="/mob"||r.startsWith("/mob/")?"mob":"unknown"}function B(r,e=[]){return{kind:nt(r),path:r,vars:e.map(t=>({key:t.key,value:t.value}))}}function le(r){return{kind:r.kind||nt(r.path),path:r.path,vars:r.vars.length?r.vars.map(e=>({key:e.key,value:e.value})):[]}}function Lt(r){return r===null?null:r.map(le)}function Jr(r,e){for(let t=0;t<r.vars.length;t++)if(r.vars[t].key===e)return r.vars[t].value}function qe(r,e,t){let i=le(r),n=i.vars.findIndex(a=>a.key===e);return t===null?n>=0&&i.vars.splice(n,1):n>=0?i.vars[n].value=t:i.vars.push({key:e,value:t}),i}function ot(r,e){let t=Jr(r,e);if(t===void 0)return;let i=t.trim();if(!/^-?\d+(?:\.\d+)?$/.test(i))return;let n=Number(i);return Number.isFinite(n)?n:void 0}function Kr(r){let e=Object.is(r,-0)?0:r;return Number.isInteger(e),String(e)}function gi(r,e){return r?.types[e]}function ws(r,e,t,i){let n=le(r),a=ot(n,"dir");if(a!==void 0&&e[a]!==void 0)n=qe(n,"dir",String(e[a]));else if(a===void 0&&i&&(n.kind==="obj"||n.kind==="mob")){let d=gi(i,n.path)?.dir;if(d!==void 0&&e[d]!==void 0){let h=e[d];h!==d&&(n=qe(n,"dir",String(h)))}}let o=ot(n,"pixel_x"),s=ot(n,"pixel_y");if(o!==void 0||s!==void 0){let[d,h]=t(o??0,s??0);n=qe(n,"pixel_x",d===0?null:Kr(d)),n=qe(n,"pixel_y",h===0?null:Kr(h))}let l=ot(n,"pixel_w"),c=ot(n,"pixel_z");if(l!==void 0||c!==void 0){let[d,h]=t(l??0,c??0);n=qe(n,"pixel_w",d===0?null:Kr(d)),n=qe(n,"pixel_z",h===0?null:Kr(h))}return n}function Jn(r,e){return ws(r,fp,(t,i)=>[i,-t],e)}function Qr(r,e){return ws(r,mp,(t,i)=>[-t,i],e)}function ea(r,e){return ws(r,bp,(t,i)=>[t,-i],e)}function Sl(r,e){let t=r.height,i=r.width,n=new Array(t*i).fill(null);for(let a=0;a<r.height;a++)for(let o=0;o<r.width;o++){let s=r.tiles[a*r.width+o],l=a,c=r.width-1-o;n[c*t+l]=s?s.map(d=>Jn(d,e)):null}return{width:t,height:i,tiles:n,label:r.label}}function Ml(r,e){let t=new Array(r.width*r.height).fill(null);for(let i=0;i<r.height;i++)for(let n=0;n<r.width;n++){let a=r.tiles[i*r.width+n],o=r.width-1-n;t[i*r.width+o]=a?a.map(s=>Qr(s,e)):null}return{width:r.width,height:r.height,tiles:t,label:r.label}}function Tl(r,e){let t=new Array(r.width*r.height).fill(null);for(let i=0;i<r.height;i++)for(let n=0;n<r.width;n++){let a=r.tiles[i*r.width+n],o=r.height-1-i;t[o*r.width+n]=a?a.map(s=>ea(s,e)):null}return{width:r.width,height:r.height,tiles:t,label:r.label}}function vi(r){if(r===null)return"NULL";let e="";for(let t=0;t<r.length;t++){let i=r[t];if(t>0&&(e+=""),e+=i.kind+""+i.path,i.vars.length)for(let n=0;n<i.vars.length;n++)e+=""+i.vars[n].key+"="+i.vars[n].value}return e}function qr(r,e){if(r===e)return!0;if(r===null||e===null||r.length!==e.length)return!1;for(let t=0;t<r.length;t++){let i=r[t],n=e[t];if(i.path!==n.path||i.kind!==n.kind||i.vars.length!==n.vars.length)return!1;for(let a=0;a<i.vars.length;a++)if(i.vars[a].key!==n.vars[a].key||i.vars[a].value!==n.vars[a].value)return!1}return!0}function wl(r,e){let t=r.path,i=gi(e,t),n=ot(r,"dir")??i?.dir??2;return r.kind==="turf"?"turf":r.kind==="area"?"area":/^\/obj\/structure\/cable(?:\/|$)/.test(t)?"cable":/^\/obj\/machinery\/atmospherics\/(?:pipe|components|unary|binary|trinary)(?:\/|$)/.test(t)?`pipe:${Xn(r,i)??ot(r,"piping_layer")??i?.piping_layer??2}`:/^\/obj\/structure\/disposalpipe(?:\/|$)/.test(t)?"disposalpipe":/^\/obj\/machinery\/door\/firedoor(?:\/|$)/.test(t)?"firedoor":/^\/obj\/machinery\/door(?:\/|$)/.test(t)?"door":/^\/obj\/(?:structure\/window|effect\/spawner\/structure\/window)(?:\/|$)/.test(t)?/fulltile|reinforced\/full|spawner\/structure\/window/.test(t)?"window:full":`window:${n}`:/^\/obj\/structure\/grille(?:\/|$)/.test(t)?"grille":/^\/obj\/structure\/lattice(?:\/|$)/.test(t)?"lattice":/^\/obj\/machinery\/light(?:\/|$)/.test(t)?`light:${n}`:/^\/obj\/machinery\/power\/apc(?:\/|$)/.test(t)?"apc":/^\/obj\/structure\/table(?:\/|$)/.test(t)?"table":/^\/obj\/structure\/chair(?:\/|$)/.test(t)?"chair":/^\/obj\/machinery\/computer(?:\/|$)/.test(t)?"computer":/^\/obj\/structure\/closet(?:\/|$)/.test(t)?"closet":/^\/obj\/effect\/turf_decal(?:\/|$)/.test(t)?`decal:${t}:${n}`:`exact:${t}:${n}`}function Qn(r,e,t,i){let n=[],a=r,o=e,s=Math.abs(t-r),l=Math.abs(i-e),c=r<t?1:-1,d=e<i?1:-1,h=s-l;for(;n.push({x:a,y:o}),!(a===t&&o===i);){let f=2*h;f>-l&&(h-=l,a+=c),f<s&&(h+=s,o+=d)}return n}function ta(r,e,t,i,n){let a=Math.min(r,t),o=Math.max(r,t),s=Math.min(e,i),l=Math.max(e,i),c=[];for(let d=s;d<=l;d++)for(let h=a;h<=o;h++)(n||h===a||h===o||d===s||d===l)&&c.push({x:h,y:d});return c}function Ll(r,e,t,i,n=65536){if(!r.contains(e,t))return[];if(!i(r.getStack(e,t)))return[];let a=r.width*r.height,o=new Uint8Array(a),s=new Int32Array(Math.min(a,n+1)),l=new Int32Array(Math.min(a,n+1)),c=[],d=0,h=0,f=r.tileIndex(e,t);for(o[f]=1,s[h]=e,l[h]=t,h++;d<h&&c.length<n;){let b=s[d],x=l[d];d++,c.push({x:b,y:x});let k=[[b+1,x],[b-1,x],[b,x+1],[b,x-1]];for(let T=0;T<4;T++){let v=k[T][0],L=k[T][1];if(!r.contains(v,L))continue;let _=r.tileIndex(v,L);o[_]||i(r.getStack(v,L))&&(o[_]=1,h<s.length&&(s[h]=v,l[h]=L,h++))}}return c}function Pl(r){return r.replace(/(?:[._-]?z\d+|_level\d+)$/i,"")||r}function xl(r){let t=(r[0]??"merged").split(/[\\/]/).at(-1)?.replace(/\.dmm$/i,"")??"merged",i=Pl(t);return r.length>1?`${i} (${r.length} files)`:t}function kl(r,e){let t=(r[0]??"").replace(/\\/g,"/"),i=t.lastIndexOf("/"),n=i>=0?t.slice(0,i):"_maps",o=(e?e.trim().replace(/[^\w.-]+/g,"_").replace(/^_+|_+$/g,""):Pl((i>=0?t.slice(i+1):t).replace(/\.dmm$/i,"")||"station"))||"station",s=o.endsWith("_merged")?"":"_merged";return`${n}/${o}${s}.dmm`}var dt=class r{path=null;sha256=null;tgm=!0;width;height;z;zLevels;zSources;zNames;displayTitle;suggestedSavePath;isLiveSnapshot=!1;liveZ;liveOriginX=1;liveOriginY=1;revision=1;savedRevision=1;diffTiles;lintHighlights=new Map;searchHighlights=new Set;player;layers=new Map;originals=new Map;diffByZ=new Map;dirtyIndices=new Set;dirtyAll=!0;undoStack=[];redoStack=[];activeBatch=null;constructor(e,t,i=1,n=[i]){this.width=Math.max(1,Math.floor(e)),this.height=Math.max(1,Math.floor(t)),this.z=i,this.zLevels=n.length?[...n]:[i],this.diffTiles=new Set,this.diffByZ.set(i,this.diffTiles)}static createBlank(e=32,t=32,i=1,n="/turf/open/floor/iron",a="/area/space"){let o=Array.from({length:Math.max(1,Math.min(32,i))},(h,f)=>f+1),s=new r(e,t,1,o),l=[B(n),B(a)],c=s.width*s.height;bn(s.width,s.height,o.length);let d=new Array(c).fill(l);for(let h of o)s.layers.set(h,d),s.originals.set(h,d),s.diffByZ.set(h,new Set);return s.diffTiles=s.diffByZ.get(1),s.dirtyAll=!0,s}static createLiveSnapshot(e){let t=Math.max(1,Math.floor(e.width)),i=Math.max(1,Math.floor(e.height));bn(t,i,1);let n=new r(t,i,1,[1]);n.path=null,n.sha256=null,n.isLiveSnapshot=!0,n.liveZ=Math.max(1,Math.floor(e.liveZ)),n.liveOriginX=Math.max(1,Math.floor(e.liveOriginX??1)),n.liveOriginY=Math.max(1,Math.floor(e.liveOriginY??1)),n.displayTitle=e.title,n.zNames=new Map([[1,e.zLabel||`Live Z${n.liveZ}`]]);let a=t*i,o=[B("/turf/open/space"),B("/area/space")],s=new Array(a),l=new Array(a);for(let c=0;c<a;c++){let d=e.tiles[c],h=d&&d.length>0?d.map(le):o;s[c]=h,l[c]=h}return n.layers.set(1,s),n.originals.set(1,l),n.diffByZ.set(1,new Set),n.diffTiles=n.diffByZ.get(1),n.dirtyAll=!0,n}static createStarterStation(){let i=new r(32,24,1,[1]),n=768,a=[B("/turf/open/space"),B("/area/space")],o=[B("/turf/open/floor/iron"),B("/area/station/hallway/primary")],s=[B("/turf/closed/wall"),B("/area/station/hallway/primary")],l=[B("/turf/open/floor/iron/white"),B("/area/station/medical/medbay")],c=[B("/turf/closed/wall"),B("/area/station/medical/medbay")],d=[B("/turf/open/floor/plating"),B("/area/station/engineering")],h=[B("/turf/open/floor/hazard"),B("/area/station/engineering")],f=[B("/turf/closed/wall"),B("/area/station/engineering")],b=[B("/turf/closed/wall/r_wall"),B("/area/station/command/bridge")],x=[B("/turf/open/floor/iron/dark"),B("/area/station/command/bridge")],k=M=>[B("/obj/structure/grille"),B("/obj/structure/window/reinforced/fulltile"),B("/turf/open/floor/plating"),B(M)],T=k("/area/station/hallway/primary"),v=k("/area/station/medical/medbay"),L=k("/area/station/command/bridge"),_=new Array(n).fill(a),y=(M,C,A)=>{_[(C-1)*32+(M-1)]=A},w=(M,C,...A)=>{let $=(C-1)*32+(M-1),z=_[$]??a;_[$]=[...A,...z]};for(let M=4;M<=21;M++)for(let C=4;C<=29;C++){if(C>=21){C===21||C===29||M===4||M===21?(M===4||M===21)&&C>=24&&C<=26||C===29&&M>=10&&M<=14?y(C,M,L):y(C,M,b):y(C,M,x);continue}if(C<=11&&M>=15){C===4||C===11||M===15||M===21?M===21&&(C===6||C===7)?y(C,M,v):y(C,M,c):y(C,M,l);continue}if(C<=11&&M<=10){y(C,M,C===4||C===11||M===4||M===10?f:d);continue}C===4||M===4||M===21?(M===4||M===21)&&C>=14&&C<=17?y(C,M,T):y(C,M,s):y(C,M,o)}y(8,9,h),y(6,7,h),y(4,12,[B("/obj/machinery/door/airlock/external",[{key:"dir",value:"4"}]),B("/turf/open/floor/plating"),B("/area/station/hallway/primary")]),y(8,15,[B("/obj/machinery/door/airlock/medical",[{key:"dir",value:"2"}]),...l]),y(8,10,[B("/obj/machinery/door/airlock/engineering",[{key:"dir",value:"2"}]),...d]),y(21,12,[B("/obj/machinery/door/airlock/command",[{key:"dir",value:"4"}]),...x]);let E=(M,C,A,$,z="segment")=>{w(M,C,B("/obj/structure/cable",[{key:"icon_state",value:A}]),B("/obj/machinery/atmospherics/pipe/smart/manifold4w/supply/hidden/layer4",[{key:"piping_layer",value:"4"},{key:"dir",value:String($)}]),B("/obj/machinery/atmospherics/pipe/smart/manifold4w/scrubbers/hidden/layer2",[{key:"piping_layer",value:"2"},{key:"dir",value:String($)}]),B(`/obj/structure/disposalpipe/${z}`,[{key:"dir",value:String($)}]))};w(6,6,B("/obj/machinery/power/terminal",[{key:"dir",value:"8"}]),B("/obj/structure/cable",[{key:"icon_state",value:"0-4"}])),E(7,6,"4-8",4),E(8,6,"1-8",9);for(let M=7;M<=11;M++)E(8,M,"1-2",2);E(8,12,"2-4",6);for(let M=9;M<=25;M++)E(M,12,"4-8",4);return E(26,12,"0-8",4,"trunk"),w(5,19,B("/obj/structure/bed")),w(5,17,B("/obj/structure/bed")),w(9,20,B("/obj/machinery/computer/med_data",[{key:"dir",value:"2"}])),w(9,19,B("/obj/structure/chair/office",[{key:"dir",value:"1"}])),w(10,20,B("/obj/structure/closet/medical")),w(7,20,B("/obj/machinery/light",[{key:"dir",value:"1"}])),w(6,16,B("/obj/machinery/atmospherics/components/unary/vent_pump/on/layer4",[{key:"dir",value:"2"}])),w(5,9,B("/obj/machinery/power/apc",[{key:"dir",value:"1"}])),w(6,9,B("/obj/structure/closet/engineering")),w(9,9,B("/obj/machinery/light",[{key:"dir",value:"1"}])),w(5,8,B("/obj/machinery/computer/power",[{key:"dir",value:"4"}])),w(6,8,B("/obj/structure/chair",[{key:"dir",value:"8"}])),w(5,6,B("/obj/machinery/power/smes/engineering")),w(10,6,B("/obj/structure/closet/crate")),w(5,12,B("/obj/effect/turf_decal",[{key:"dir",value:"8"}])),w(20,12,B("/obj/effect/turf_decal/tile/blue",[{key:"dir",value:"4"}])),w(15,12,B("/obj/effect/landmark/start")),w(6,14,B("/obj/machinery/light",[{key:"dir",value:"1"}])),w(12,20,B("/obj/machinery/vending")),w(13,20,B("/obj/machinery/disposal/bin")),w(15,20,B("/obj/machinery/light",[{key:"dir",value:"1"}])),w(18,20,B("/obj/machinery/power/apc",[{key:"dir",value:"1"}])),w(19,20,B("/obj/machinery/light",[{key:"dir",value:"1"}])),w(14,16,B("/obj/structure/table")),w(15,16,B("/obj/structure/table")),w(16,16,B("/obj/structure/table")),w(14,15,B("/obj/structure/chair",[{key:"dir",value:"1"}])),w(16,15,B("/obj/structure/chair",[{key:"dir",value:"1"}])),w(15,17,B("/obj/structure/chair",[{key:"dir",value:"2"}])),w(15,7,B("/obj/structure/table")),w(16,7,B("/obj/structure/table")),w(15,6,B("/obj/structure/chair",[{key:"dir",value:"1"}])),w(12,5,B("/obj/structure/closet")),w(13,5,B("/obj/structure/closet")),w(15,5,B("/obj/machinery/light",[{key:"dir",value:"2"}])),w(19,5,B("/obj/machinery/light",[{key:"dir",value:"2"}])),w(24,16,B("/obj/machinery/computer/communications",[{key:"dir",value:"2"}])),w(25,16,B("/obj/machinery/computer/crew",[{key:"dir",value:"2"}])),w(26,16,B("/obj/machinery/computer/security",[{key:"dir",value:"2"}])),w(24,15,B("/obj/structure/chair/office",[{key:"dir",value:"1"}])),w(25,15,B("/obj/structure/chair/office",[{key:"dir",value:"1"}])),w(26,15,B("/obj/structure/chair/office",[{key:"dir",value:"1"}])),w(25,13,B("/mob/living/carbon/human",[{key:"dir",value:"2"}])),w(24,8,B("/obj/structure/table")),w(25,8,B("/obj/structure/table")),w(26,8,B("/obj/structure/table")),w(25,9,B("/obj/structure/chair/office",[{key:"dir",value:"2"}])),w(22,19,B("/obj/structure/closet/command")),w(22,18,B("/obj/structure/closet")),w(22,6,B("/obj/structure/closet/security")),w(23,20,B("/obj/machinery/power/apc",[{key:"dir",value:"1"}])),w(25,20,B("/obj/machinery/light",[{key:"dir",value:"1"}])),w(25,5,B("/obj/machinery/light",[{key:"dir",value:"2"}])),w(26,10,B("/obj/machinery/atmospherics/components/unary/vent_scrubber/on/layer2",[{key:"dir",value:"1"}])),i.layers.set(1,_),i.originals.set(1,_),i.diffByZ.set(1,new Set),i.diffTiles=i.diffByZ.get(1),i.savedRevision=i.revision,i.dirtyAll=!0,i}static fromFullMap(e){let t=e.z_levels?.length?[...e.z_levels]:[e.z||1],i=new r(e.width,e.height,e.z||t[0],t);return i.path=e.path,i.sha256=e.sha256,i.tgm=e.tgm,i.loadZLevel(e),i.savedRevision=i.revision,i}static fromMergedMap(e,t,i){let n=e.z_levels?.length?[...e.z_levels]:[1],a=new r(e.width,e.height,1,n);if(a.tgm=!0,a.loadZLevelPadded(e.first_layer,1,!0),i&&i.length>0&&(a.zNames=new Map,i.forEach((o,s)=>{o&&o.trim()&&a.zNames.set(s+1,o.trim())})),e.saved_path&&e.sha256)a.path=e.saved_path,a.sha256=e.sha256,a.zSources=void 0,a.displayTitle=void 0,a.suggestedSavePath=e.saved_path;else{a.path=null,a.sha256=null,a.zSources=new Map;for(let s of e.sources)a.zSources.set(s.z,{path:s.path,sourceZ:s.source_z});let o=Array.from(new Set(e.sources.map(s=>s.path)));a.displayTitle=t?.trim()||xl(o),a.suggestedSavePath=kl(o,t)}return a.savedRevision=a.revision,a.dirtyAll=!0,a}static mergeParsedMaps(e){if(!e.length)throw new Error("mergeParsedMaps requires at least one .dmm map");let t=[],i=1,n=1,a=qn;for(let l of e){let c=Yr(l.text,l.name,a);for(let d of c)i=Math.max(i,d.width),n=Math.max(n,d.height),bn(i,n,t.length+1),a-=d.keys.length,t.push(d)}let o=t.map((l,c)=>c+1),s=new r(i,n,1,o);s.path=null,s.sha256=null,s.tgm=!0,s.displayTitle=xl(e.map(l=>l.name)),s.suggestedSavePath=kl(e.map(l=>l.name));for(let l=0;l<t.length;l++)s.loadZLevelPadded(t[l],l+1,l===0);return s.switchZ(1),s.savedRevision=s.revision,s.dirtyAll=!0,s}get isMerged(){return!!(this.zSources&&this.zSources.size>0)}loadZLevel(e,t){let i=t?.switchTo??!0,n=t?.targetZ??(e.z||1);this.layers.size===0?(this.path=e.path,this.sha256=e.sha256,this.tgm=e.tgm,this.width=e.width,this.height=e.height,e.z_levels?.length&&(this.zLevels=[...e.z_levels])):e.z_levels?.length&&!this.zSources&&(this.zLevels=[...e.z_levels]),this.installLayer(e,n,i,null)}loadZLevelPadded(e,t,i=!0){this.installLayer(e,t,i,[B("/turf/open/space"),B("/area/space")])}installLayer(e,t,i,n){bn(this.width,this.height,this.layers.size+ +!this.layers.has(t));let a=new Map;for(let[d,h]of Object.entries(e.dictionary))a.set(d,h.map(f=>({kind:f.kind||nt(f.path),path:f.path,vars:f.vars?.map(b=>({key:b.key,value:b.value}))??[]})));let o=new Array(this.width*this.height).fill(n),s=Math.min(this.width,e.width),l=Math.min(this.height,e.height);for(let d=0;d<l;d++)for(let h=0;h<s;h++){let f=e.keys[d*e.width+h];f!=null&&(o[d*this.width+h]=a.get(f)??n)}this.layers.set(t,o),this.originals.set(t,o),this.zLevels.includes(t)||(this.zLevels=[...this.zLevels,t].sort((d,h)=>d-h));let c=new Set;this.diffByZ.set(t,c),i&&(this.z=t),this.z===t&&(this.diffTiles=c),this.markAllDirty(),this.revision++}hasZLoaded(e){return this.layers.has(e)}hasOpenspaceTurf(e=this.z){let t=this.layers.get(e);if(!t)return!1;let i=new Set;for(let n=0;n<t.length;n++){let a=t[n];if(!(!a||i.has(a))){i.add(a);for(let o=0;o<a.length;o++){let s=a[o];if((s.kind==="turf"||s.path.startsWith("/turf"))&&(s.path==="/turf/open/openspace"||s.path.startsWith("/turf/open/openspace/")))return!0}}}return!1}switchZ(e){if(!this.layers.has(e))return!1;if(this.z===e)return!0;this.z=e;let t=this.diffByZ.get(e);return t||(t=new Set,this.diffByZ.set(e,t)),this.diffTiles=t,this.dirtyAll=!0,this.dirtyIndices.clear(),this.revision++,!0}contains(e,t){return e>=1&&e<=this.width&&t>=1&&t<=this.height}tileIndex(e,t){return(t-1)*this.width+(e-1)}tileCoords(e){return{x:e%this.width+1,y:Math.floor(e/this.width)+1}}getStack(e,t,i=this.z){if(!this.contains(e,t))return null;let n=this.layers.get(i);return n?n[(t-1)*this.width+(e-1)]??null:null}getOriginalStack(e,t,i=this.z){if(!this.contains(e,t))return null;let n=this.originals.get(i);return n?n[(t-1)*this.width+(e-1)]??null:null}consumeDirty(){if(this.dirtyAll)return this.dirtyAll=!1,this.dirtyIndices.clear(),"all";if(this.dirtyIndices.size===0)return this.dirtyIndices;let e=new Set(this.dirtyIndices);return this.dirtyIndices.clear(),e}markAllDirty(){this.dirtyAll=!0,this.dirtyIndices.clear()}get totalChangedTiles(){let e=0;for(let t of this.diffByZ.values())e+=t.size;return e}get dirty(){return this.totalChangedTiles>0}get canUndo(){return this.undoStack.length>0}get canRedo(){return this.redoStack.length>0}beginBatch(e){if(this.activeBatch){this.activeBatch.depth++;return}this.activeBatch={label:e,depth:1,byKey:new Map}}commitBatch(){if(!this.activeBatch||(this.activeBatch.depth--,this.activeBatch.depth>0))return;let e=this.activeBatch;this.activeBatch=null;let t=[];for(let i of e.byKey.values())qr(i.before,i.after)||t.push(i);t.length&&(this.undoStack.push({label:e.label,entries:t}),this.undoStack.length>hp&&this.undoStack.shift(),this.redoStack.length=0)}abortBatch(){if(!this.activeBatch)return;let e=this.activeBatch;this.activeBatch=null;for(let t of e.byKey.values())this.applyDirect(t.z,t.idx,t.before)}applyDirect(e,t,i){let n=this.layers.get(e);if(!n)return;n===this.originals.get(e)&&(n=n.slice(),this.layers.set(e,n)),n[t]=i;let a=this.originals.get(e)?.[t]??null,o=this.diffByZ.get(e);o||(o=new Set,this.diffByZ.set(e,o)),qr(i,a)?o.delete(t):o.add(t),e===this.z&&(this.diffTiles=o,this.dirtyAll||this.dirtyIndices.add(t)),this.revision++}setTileStack(e,t,i,n=this.z){if(!this.contains(e,t))return!1;let a=this.layers.get(n);if(!a)return!1;let o=this.tileIndex(e,t),s=a[o]??null,l=Lt(i);if(qr(s,l))return!1;let c=!this.activeBatch;c&&this.beginBatch("edit");let d=`${n}:${o}`,h=this.activeBatch.byKey.get(d);return h?h.after=l:this.activeBatch.byKey.set(d,{z:n,idx:o,before:Lt(s),after:l}),this.applyDirect(n,o,l),c&&this.commitBatch(),!0}paintPrefab(e,t,i,n="replace_same",a,o){if(!this.contains(e,t))return!1;let s=this.getStack(e,t);if(s===null)return!1;let l=le(i);l.kind=l.kind||nt(l.path);let c=gi(a,l.path);if(o&&We(l,o,c))return!1;let d=s.map(le);if(l.kind==="area"){let f=d.findIndex(b=>b.kind==="area");return f>=0?d[f]=l:d.push(l),this.setTileStack(e,t,d)}if(l.kind==="turf"){let f=d.findIndex(b=>b.kind==="turf");if(f>=0)d[f]=l;else{let b=d.findIndex(x=>x.kind==="area");b>=0?d.splice(b,0,l):d.push(l)}return this.setTileStack(e,t,d)}if(n==="replace_layer"){let f=mi(l,c);for(let b=d.length-1;b>=0;b--){if(d[b].kind==="turf"||d[b].kind==="area")continue;let x=gi(a,d[b].path);mi(d[b],x)===f&&(!o||!We(d[b],o,x))&&d.splice(b,1)}}else if(n==="replace_same"){let f=wl(l,a),b=!1;for(let x=d.length-1;x>=0;x--){if(d[x].kind==="turf"||d[x].kind==="area")continue;let k=gi(a,d[x].path);if(!(o&&We(d[x],o,k))&&wl(d[x],a)===f){d[x]=l,b=!0;break}}if(b)return this.setTileStack(e,t,d)}let h=d.findIndex(f=>f.kind==="turf"||f.kind==="area");return h>=0?d.splice(h,0,l):d.push(l),this.setTileStack(e,t,d)}eraseTopVisible(e,t,i,n,a="/turf/open/space"){let o=this.getStack(e,t);if(!o||o.length===0)return!1;let s=o.map(le);for(let c=s.length-1;c>=0;c--){let d=s[c];if(d.kind==="turf"||d.kind==="area")continue;let h=gi(n,d.path);if(mt(d,i,h)&&!We(d,i,h))return s.splice(c,1),this.setTileStack(e,t,s)}let l=s.findIndex(c=>c.kind==="turf");if(l>=0){let c=s[l],d=gi(n,c.path);if(mt(c,i,d)&&!We(c,i,d)&&c.path!==a)return s[l]=B(a),this.setTileStack(e,t,s)}return!1}eraseCategory(e,t,i,n,a="/turf/open/space"){let o=this.getStack(e,t);if(!o)return!1;let s=o.map(le),l=!1;if(i==="turf"){let c=s.findIndex(d=>d.kind==="turf");c>=0&&s[c].path!==a&&(s[c]=B(a),l=!0)}else if(i==="area"){let c=s.findIndex(d=>d.kind==="area");c>=0&&s[c].path!=="/area/space"&&(s[c]=B("/area/space"),l=!0)}else for(let c=s.length-1;c>=0;c--){let d=s[c];d.kind==="turf"||d.kind==="area"||mi(d,gi(n,d.path))===i&&(s.splice(c,1),l=!0)}return l?this.setTileStack(e,t,s):!1}eraseRect(e,t,i,n,a,o){let s=Math.max(1,Math.min(e,i)),l=Math.min(this.width,Math.max(e,i)),c=Math.max(1,Math.min(t,n)),d=Math.min(this.height,Math.max(t,n)),h=0;this.beginBatch("erase_rect");for(let f=c;f<=d;f++)for(let b=s;b<=l;b++)this.eraseTopVisible(b,f,a,o)&&h++;return this.commitBatch(),h}mutateVar(e,t,i,n,a){let o=this.getStack(e,t);if(!o||i<0||i>=o.length)return!1;let s=o.map(le);return s[i]=qe(s[i],n,a),this.setTileStack(e,t,s)}replaceStackItemPath(e,t,i,n){let a=this.getStack(e,t);if(!a||i<0||i>=a.length)return!1;let o=a.map(le);return o[i]={...o[i],kind:nt(n),path:n},this.setTileStack(e,t,o)}reorderStack(e,t,i,n){let a=this.getStack(e,t);if(!a||i<0||i>=a.length||n<0||n>=a.length||i===n)return!1;let o=a.map(le),[s]=o.splice(i,1);return o.splice(n,0,s),this.setTileStack(e,t,o)}deleteStackItem(e,t,i){let n=this.getStack(e,t);if(!n||i<0||i>=n.length)return!1;let a=n[i];if(a.kind==="turf"&&n.filter(s=>s.kind==="turf").length<=1||a.kind==="area"&&n.filter(s=>s.kind==="area").length<=1)return!1;let o=n.map(le);return o.splice(i,1),this.setTileStack(e,t,o)}duplicateStackItem(e,t,i){let n=this.getStack(e,t);if(!n||i<0||i>=n.length)return!1;let a=n[i];if(a.kind==="turf"||a.kind==="area")return!1;let o=n.map(le);return o.splice(i+1,0,le(a)),this.setTileStack(e,t,o)}addStackItem(e,t,i){return this.paintPrefab(e,t,i,"add")}countPath(e){let t=0;for(let i of this.layers.get(this.z)??[])for(let n of i??[])n.path===e&&t++;return t}replacePath(e,t){let i=0;this.beginBatch("replace_all");for(let n=1;n<=this.height;n++)for(let a=1;a<=this.width;a++){let o=this.getStack(a,n);o?.some(s=>s.path===e)&&this.setTileStack(a,n,o.map(s=>s.path!==e?s:(i++,t)))}return this.commitBatch(),i}sanitizePrefab(e,t,i,n){let a=this.getStack(e,t);if(!a||i<0||i>=a.length)return 0;let o=a[i],s=o.vars.filter(d=>{let h=n[d.key];return h===void 0?!0:d.value.trim()!==h.trim()}),l=o.vars.length-s.length;if(l<=0)return 0;let c=a.map(le);return c[i].vars=s.map(d=>({key:d.key,value:d.value})),this.setTileStack(e,t,c),l}sanitizeTile(e,t,i){let n=this.getStack(e,t);if(!n)return 0;let a=0,o=n.map(s=>{let l=i(s.path);if(!l||!s.vars.length)return le(s);let c=s.vars.filter(d=>{let h=l[d.key];return h===void 0||d.value.trim()!==h.trim()});return a+=s.vars.length-c.length,{kind:s.kind,path:s.path,vars:c.map(d=>({key:d.key,value:d.value}))}});return a>0&&this.setTileStack(e,t,o),a}undo(){this.activeBatch&&this.commitBatch();let e=this.undoStack.pop();if(!e)return!1;for(let t=e.entries.length-1;t>=0;t--){let i=e.entries[t];this.applyDirect(i.z,i.idx,Lt(i.before))}return this.redoStack.push(e),!0}redo(){this.activeBatch&&this.commitBatch();let e=this.redoStack.pop();if(!e)return!1;for(let t=0;t<e.entries.length;t++){let i=e.entries[t];this.applyDirect(i.z,i.idx,Lt(i.after))}return this.undoStack.push(e),!0}copyRegion(e,t,i,n){let a=Math.max(1,Math.min(e,i)),o=Math.min(this.width,Math.max(e,i)),s=Math.max(1,Math.min(t,n)),l=Math.min(this.height,Math.max(t,n)),c=Math.max(1,o-a+1),d=Math.max(1,l-s+1),h=new Array(c*d).fill(null);for(let f=0;f<d;f++)for(let b=0;b<c;b++)h[f*c+b]=Lt(this.getStack(a+b,s+f));return{width:c,height:d,tiles:h,label:`${c}×${d} (${a},${s})`}}pasteBlock(e,t,i,n="replace",a){let o=0;this.beginBatch("paste");for(let s=0;s<i.height;s++)for(let l=0;l<i.width;l++){let c=e+l,d=t+s;if(!this.contains(c,d))continue;let h=i.tiles[s*i.width+l];if(h)if(n==="replace")this.setTileStack(c,d,h)&&o++;else{let f=!1;for(let b of h)b.kind!=="area"&&(b.kind==="turf"&&b.path.includes("/space")||this.paintPrefab(c,d,b,"replace_same",a)&&(f=!0));f&&o++}}return this.commitBatch(),o}pickTopVisible(e,t,i,n){let a=this.getStack(e,t);if(!a)return null;for(let s=a.length-1;s>=0;s--){let l=a[s];if(l.kind!=="area"&&mt(l,i,gi(n,l.path)))return le(l)}let o=a.find(s=>s.kind==="turf");return o?le(o):a[0]?le(a[0]):null}buildDiffEdits(e=!0){let t=new Map,i=[];for(let[n,a]of this.diffByZ.entries()){let o=this.layers.get(n);if(!(!o||a.size===0))for(let s of a){let l=o[s];if(!l)continue;let{x:c,y:d}=this.tileCoords(s);if(!e){i.push({x:c,y:d,z:n,stack:l.map(le)});continue}let h=vi(l),f=t.get(h);f?(f.repeat??=[],f.repeat.push([c,d,n])):t.set(h,{x:c,y:d,z:n,stack:l.map(le)})}}return e?Array.from(t.values()):i}buildAllEdits(){let e=new Map;for(let[t,i]of this.layers.entries())for(let n=0;n<i.length;n++){let a=i[n];if(!a)continue;let{x:o,y:s}=this.tileCoords(n),l=vi(a),c=e.get(l);c?(c.repeat??=[],c.repeat.push([o,s,t])):e.set(l,{x:o,y:s,z:t,stack:a.map(le)})}return Array.from(e.values())}buildSavePayload(e){if(!this.path||!this.sha256)throw new Error("Cannot save in-place: map has no workspace path or sha256");return{path:this.path,sha256:this.sha256,edits:this.buildDiffEdits(e?.groupRepeats??!0),...e?.sanitize!==void 0&&{sanitize:e.sanitize},...e?.pruneUnusedKeys!==void 0&&{prune_unused_keys:e.pruneUnusedKeys},...e?.dme&&{dme:e.dme}}}buildExportFullPayload(e){return this.path&&this.sha256?this.buildSavePayload(e):{width:this.width,height:this.height,edits:this.buildAllEdits(),...e?.sanitize!==void 0&&{sanitize:e.sanitize},...e?.pruneUnusedKeys!==void 0&&{prune_unused_keys:e.pruneUnusedKeys},...e?.dme&&{dme:e.dme}}}serializeTgm(){return this.exportToTgmString()}exportToTgmString(){let e="abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ",t=e.length,i=L=>{if(!L.vars||L.vars.length===0)return L.path;let _=L.vars.map(y=>`	${y.key} = ${y.value}`).join(`;
`);return`${L.path}{
${_}
	}`},n=[B("/turf/open/space"),B("/area/space")],a=new Map,o=[],s=this.getLoadedZLevels(),l=[],c=new Set,d=!1;for(let L of s){let _=this.layers.get(L);if(_)for(let y=0;y<_.length;y++){let w=_[y];if(!w){d=!0;continue}let E=vi(w);c.has(E)||(c.add(E),l.push({canonical:E,stack:w}))}}if(d||l.length===0){let L=vi(n);c.has(L)||(c.add(L),l.push({canonical:L,stack:n}))}let h=1,f=t;for(;f<Math.max(1,l.length);)h++,f*=t;let b=L=>{let _=L,y="";for(let w=0;w<h;w++)y=e[_%t]+y,_=Math.floor(_/t);return y};l.forEach(({canonical:L,stack:_},y)=>{let w=b(y);a.set(L,w),o.push({key:w,stack:_})});let x=["//MAP CONVERTED BY dmm2tgm.py THIS HEADER COMMENT PREVENTS RECONVERSION, DO NOT REMOVE"];for(let L of o)x.push(`"${L.key}" = (`),L.stack.forEach((_,y)=>{let w=y<L.stack.length-1?",":")";x.push(`${i(_)}${w}`)});x.push("");let k=a.get(vi(n))??o[0]?.key??b(0),v=this.width*this.height*s.length<=2e6;for(let L of s){let _=this.layers.get(L);if(_)if(v)for(let y=1;y<=this.width;y++){x.push(`(${y},1,${L}) = {"`);for(let w=this.height;w>=1;w--){let E=_[this.tileIndex(y,w)],M=E?a.get(vi(E))??k:k;x.push(M)}x.push('"}')}else{x.push(`(1,1,${L}) = {"`);for(let y=this.height;y>=1;y--){let w="";for(let E=1;E<=this.width;E++){let M=_[this.tileIndex(E,y)];w+=M?a.get(vi(M))??k:k}x.push(w)}x.push('"}')}}return x.join(`
`)+`
`}tilesNow(){return new Map([...this.layers].map(([e,t])=>[e,t===this.originals.get(e)?t:t.slice()]))}*changedTiles(){for(let[e,t]of this.diffByZ)for(let i of t)yield{...this.tileCoords(i),z:e}}markSaved(e,t){e&&(this.sha256=e);for(let[i,n]of this.diffByZ.entries()){let a=this.layers.get(i);if(!a||t&&!t.has(i))continue;let o=t?.get(i)??a;if(this.originals.set(i,o),n.clear(),o!==a){for(let s=0;s<a.length;s++)a[s]!==o[s]&&!qr(a[s],o[s])&&n.add(s);n.size||this.layers.set(i,o)}}this.savedRevision=this.revision,this.dirtyAll=!0}collectAllPaths(){let e=new Set,t=new Set;for(let i of this.layers.values())for(let n=0;n<i.length;n++){let a=i[n];if(!(!a||e.has(a))){e.add(a);for(let o=0;o<a.length;o++)t.add(a[o].path)}}return t}getLoadedZLevels(){return Array.from(this.layers.keys()).sort((e,t)=>e-t)}toDraftSnapshot(){return{format:"dmrun-world-doc-v2",path:this.path,sha256:this.sha256,width:this.width,height:this.height,z:this.z,z_levels:[...this.zLevels],edits:this.path&&this.sha256&&!this.zSources?this.buildDiffEdits(!0):this.buildAllEdits(),updated_at:Date.now(),...this.displayTitle&&{title:this.displayTitle},...this.suggestedSavePath&&{suggested_path:this.suggestedSavePath},...this.zNames&&{z_names:[...this.zNames]},...this.zSources?.size&&{z_sources:[...this.zSources]},...this.isLiveSnapshot&&{live:{z:this.liveZ,x:this.liveOriginX,y:this.liveOriginY}}}}static fromDraft(e){let t=r.createBlank(e.width,e.height,e.z_levels?.length||1);if(t.displayTitle=e.title,t.suggestedSavePath=e.suggested_path,e.z_names&&(t.zNames=new Map(e.z_names)),e.z_sources){t.zSources=new Map(e.z_sources);let i=ia(e);for(let n of t.zLevels)i.has(n)||(t.layers.delete(n),t.originals.delete(n))}return e.live&&(t.isLiveSnapshot=!0,t.liveZ=e.live.z,t.liveOriginX=e.live.x,t.liveOriginY=e.live.y),t.applyDraftSnapshot(e),t.switchZ(e.z),t}applyDraftSnapshot(e){if(e.format!=="dmrun-world-doc-v2")throw new Error("Unsupported draft format");let t=0;this.beginBatch("restore_draft");for(let i of e.edits)if(this.hasZLoaded(i.z)&&this.setTileStack(i.x,i.y,i.stack,i.z)&&t++,i.repeat)for(let[n,a,o]of i.repeat)this.hasZLoaded(o)&&this.setTileStack(n,a,i.stack,o)&&t++;return this.commitBatch(),t}};function ia(r){return new Set(r.edits.flatMap(e=>[e.z,...(e.repeat??[]).map(([,,t])=>t)]))}var na=1,gp=2,Cl=4,vp=8,yp=16,El=1,Al=2,Il=4,Dl=8,Rl=16,zl=32,Bl=64,Vl=128,wp=/\/(wall|r_wall|table|window|grille|carpet|catwalk|shuttle|mineral|sandstone|cult|wood|titanium|plastitanium|abductor|clockwork|lattice|railing)(\/|$)/i,xp=/^(.+)-(\d+)$/,kp=/^\/turf\/closed\/wall(\/|$)/i,Sp=/^\/obj\/(machinery\/door\/airlock|structure\/window\/(reinforced\/)?fulltile|effect\/spawner\/structure\/window)(\/|$)/i;function Ol(r,e){let t=fn(r,e);if(t)return t;if(!r||r.type_count===0)return Yo(e)}function xs(r,e){if(r.vars?.length)for(let t=r.vars.length-1;t>=0;t--){let i=r.vars[t];if(i.key===e){let n=i.value.trim();return!n||n==="null"?"":n.length>=2&&(n.startsWith('"')&&n.endsWith('"')||n.startsWith("'")&&n.endsWith("'"))?n.slice(1,-1):n}}}function _l(r,e){if(r.vars?.length)for(let t=r.vars.length-1;t>=0;t--){let i=r.vars[t];if(i.key===e){let n=Number(i.value.trim());return Number.isFinite(n)?n:void 0}}}function Mp(r,e){let t=_l(r,"smoothing_flags");if(t!==void 0)return t|0;if(e?.smoothing_flags)return e.smoothing_flags|0;let i=_l(r,"smooth");if(i&&i>0){let a=na;return i&4&&(a|=gp),i&8&&(a|=Cl),a}let n=xs(r,"icon_state")??e?.icon_state??"";return e?.base_icon_state&&n===`${e.base_icon_state}-0`||n.endsWith("-0")&&wp.test(r.path||"")?na:0}function Tp(r,e){let t=xs(r,"base_icon_state");if(t)return t;if(e?.base_icon_state)return e.base_icon_state;let i=xs(r,"icon_state")??e?.icon_state??"";if(!i)return"";let n=xp.exec(i);return n?n[1]:i}function ks(r){let t=(r.startsWith("/")?r.slice(1):r).split("/");return t.length>=4&&t[0]==="turf"&&t[1]==="open"&&t[2]==="floor"?"/"+t.slice(0,4).join("/"):"/"+t.slice(0,Math.min(3,t.length)).join("/")}function Lp(r,e,t){let i=t?.smoothing_groups,n=e.path||"";for(let a=0;a<r.length;a++){let o=r[a];if(o&&(i&&i.length>0&&i.includes(o)||o.charCodeAt(0)===47&&(n===o||n.startsWith(o+"/"))))return!0}return!1}function Pp(r,e,t,i,n,a,o){if(a.kind==="area"||a.path.startsWith("/area"))return!1;let s=e?.can_smooth_with,l=e?.smoothing_groups;if(s&&s.length>0)return!!(Lp(s,a,o)||!o&&a.path===r.path);if(l&&l.length>0){let c=o?.smoothing_groups;if(c&&c.length>0){for(let d=0;d<l.length;d++)if(c.includes(l[d]))return!0;return!1}if(o)return!1}return!!(a.path===r.path||a.kind===r.kind&&ks(a.path)===t||(n&vp)!==0&&ks(a.path)===t||i&&Sp.test(a.path))}function _p(r,e,t,i,n,a,o){let s=(a&Cl)!==0,l=ks(i.path||""),c=kp.test(i.path||""),d=(T,v)=>{if(T<1||T>r.width||v<1||v>r.height)return s;let L=r.getStack(T,v);if(!L||L.length===0)return!1;for(let _=0;_<L.length;_++){let y=L[_];if(y.kind==="area")continue;let w=Ol(o,y.path);if(Pp(i,n,l,c,a,y,w))return!0}return!1},h=d(e,t+1),f=d(e,t-1),b=d(e+1,t),x=d(e-1,t),k=(h?El:0)|(f?Al:0)|(b?Il:0)|(x?Dl:0);return h&&b&&d(e+1,t+1)&&(k|=Rl),h&&x&&d(e-1,t+1)&&(k|=zl),f&&b&&d(e+1,t-1)&&(k|=Bl),f&&x&&d(e-1,t-1)&&(k|=Vl),k}function Cp(r){let e=(r&El)!==0,t=(r&Al)!==0,i=(r&Il)!==0,n=(r&Dl)!==0,a=(r&Rl)!==0,o=(r&zl)!==0,s=(r&Bl)!==0,l=(r&Vl)!==0;return[{state:e&&n?o?"1-f":"1-nw":e?"1-n":n?"1-w":"1-i",dir:2},{state:e&&i?a?"2-f":"2-ne":e?"2-n":i?"2-e":"2-i",dir:2},{state:t&&n?l?"3-f":"3-sw":t?"3-s":n?"3-w":"3-i",dir:2},{state:t&&i?s?"4-f":"4-se":t?"4-s":i?"4-e":"4-i",dir:2}]}function jl(r,e,t,i,n){if(i.kind==="area"||i.kind==="mob")return;let a=Ol(n,i.path),o=Mp(i,a);if(o===0)return;let s=_p(r,e,t,i,a,o,n);if((o&yp)!==0&&(o&na)===0)return Cp(s);let l=Tp(i,a);if(l)return[{state:`${l}-${s}`,dir:2}]}var tr=8,er=16,Ss=8192,Ep=/^(.+)-(\d+)$/,Ap=`#version 300 es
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
`,Ip=`#version 300 es
precision highp float;
precision highp int;
precision highp sampler2D;

in vec2 v_uv;
in vec4 v_color;
flat in int v_texSlot;

uniform sampler2D u_tex[${tr}];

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
`;function Hl(r){let e=Math.round(Math.max(0,Math.min(1,r[0]))*255),t=Math.round(Math.max(0,Math.min(1,r[1]))*255),i=Math.round(Math.max(0,Math.min(1,r[2]))*255),n=Math.max(0,Math.min(1,r[3]));return`rgba(${e},${t},${i},${n})`}function Dp(r){return typeof HTMLImageElement<"u"&&r instanceof HTMLImageElement?{w:r.naturalWidth||r.width||1,h:r.naturalHeight||r.height||1}:{w:r.width||1,h:r.height||1}}function Rp(r){let e=r.replace(/^\/area\/?/,"");if(!e)return"area";let t=e.split("/");return t.length<=2?t.join("/"):t.slice(-2).join("/")}function Ls(r){return r==="/area/space"||r.startsWith("/area/space/")||r==="/area/template_noop"}function Zl(r){return r==="/turf/open/openspace"||r.startsWith("/turf/open/openspace/")}function $l(r){if(!r)return!1;for(let e=0;e<r.length;e++){let t=r[e];if((t.kind==="turf"||t.path.startsWith("/turf"))&&Zl(t.path))return!0}return!1}function Ms(r,e){return[r[0]*e[0],r[1]*e[1],r[2]*e[2],r[3]]}var zp=[.68,.72,.8],Bp=[.48,.52,.62];function Nl(r){switch(r){case"area":return 1;case"turf":return 2;case"decals":return 2.04;case"disposals":return 2.35;case"pipes":return 2.4;case"cables":return 2.44;case"objects":return 3;case"mobs":return 4;case"helpers":return 10}}function Ts(r){switch(r){case"turf":return{w:32,h:32,ox:0,oy:0};case"decals":return{w:28,h:28,ox:2,oy:2};case"cables":return{w:12,h:12,ox:4,oy:10};case"pipes":return{w:12,h:12,ox:16,oy:10};case"disposals":return{w:14,h:14,ox:9,oy:9};case"helpers":return{w:12,h:12,ox:18,oy:18};case"mobs":return{w:20,h:24,ox:6,oy:4};default:return{w:22,h:22,ox:5,oy:5}}}function Vp(r){switch(r){case"pick":return[.24,.96,.52,.96];case"delete":return[1,.3,.36,.96];case"select":return[1,.78,.26,.96];default:return[1,1,1,.62]}}function Op(r){switch(r){case"error":return[.96,.24,.3,.95];case"warning":return[.98,.72,.16,.95];case"info":return[.24,.84,.98,.92]}}var jp={strongWall:[182,198,216],wall:[142,162,186],door:[222,172,74],window:[88,192,236],lava:[228,78,34],water:[34,82,138],space:[10,18,34],plating:[44,52,64],mob:[96,220,140],object:[84,108,134],floor:[52,66,86]},Hp={strongWall:[206,206,206],wall:[164,164,164],door:[150,132,98],window:[116,130,142],lava:[140,76,52],water:[58,76,96],space:[20,20,20],plating:[46,46,46],mob:[132,150,132],object:[94,94,94],floor:[68,68,68]};function Fl(r,e){if(!r||r.length===0)return e?[14,14,14,255]:[8,15,28,255];let t="",i="",n=!1,a=!1,o=!1,s=!1,l=!1,c=!1,d=!1,h=!1,f=!1,b=!1;for(let L=0;L<r.length;L++){let _=r[L],y=_.path||"",w=y.toLowerCase();if(_.kind==="area"||w.startsWith("/area")){t=y;continue}if(_.kind==="turf"||w.startsWith("/turf")){i=w,w.includes("space")||w.includes("openspace")||w.includes("open_space")?d=!0:w.includes("r_wall")||w.includes("reinforced")?(a=!0,n=!0):w.includes("wall")||w.includes("/closed/")?n=!0:w.includes("lava")?h=!0:w.includes("water")||w.includes("chasm")?f=!0:w.includes("plating")&&(b=!0);continue}if(_.kind==="mob"){c=!0;continue}w.includes("window")||w.includes("grille")?o=!0:w.includes("door")||w.includes("airlock")?s=!0:!w.includes("effect/")&&!w.includes("cable")&&!w.includes("pipe")&&(l=!0)}let x=a?"strongWall":n?"wall":s?"door":o?"window":h?"lava":f?"water":d||!i?"space":b?"plating":c?"mob":l?"object":"floor",[k,T,v]=(e?Hp:jp)[x];if(!e&&t&&!d&&!n&&!s&&!o&&!Ls(t)){let L=mn(t,1),_=.24;k=Math.round(k*(1-_)+L[0]*255*_),T=Math.round(T*(1-_)+L[1]*255*_),v=Math.round(v*(1-_)+L[2]*255*_)}return[k,T,v,255]}var ra=class{constructor(e,t){this._canvas=e;this._atlas=t;this.initWebGL2()?this.backend="webgl2":(this.backend="canvas2d",this.ctx2d=this._canvas.getContext("2d")),this.unwatch=t.watch?.(()=>{this.sceneCache=void 0}),typeof t?.onEvict=="function"&&(this.unsubscribeEvict=t.onEvict(i=>{this.sceneCache=void 0,this.deleteTextureForSource(i)})),this.backend==="webgl2"&&typeof e.addEventListener=="function"&&(this.onContextLostBound=i=>{i.preventDefault(),this.contextLost=!0},this.onContextRestoredBound=()=>{this.contextLost=!1,this.textures.clear(),this.initWebGL2()},e.addEventListener("webglcontextlost",this.onContextLostBound),e.addEventListener("webglcontextrestored",this.onContextRestoredBound))}_canvas;_atlas;backend;gl=null;ctx2d=null;program=null;vao=null;quadVbo=null;instanceVbo=null;uCamera=null;uViewport=null;uTex=null;whiteTex=null;textures=new Map;instanceData=new Float32Array(Ss*er);instanceCount=0;batchTextures=[];currentLinearFilter=!1;contextLost=!1;drawList=[];areaLabels=new Map;spriteIds=new WeakMap;nextSpriteId=0;lastTint;variants=new Map;variantPixels=0;sceneCache;unwatch;lastMinimap;minimapCache=null;disposed=!1;unsubscribeEvict;onContextLostBound;onContextRestoredBound;initWebGL2(){let e=null;try{e=this._canvas.getContext("webgl2",{alpha:!1,antialias:!1,depth:!1,stencil:!1,powerPreference:"high-performance",preserveDrawingBuffer:!1})}catch{e=null}if(!e)return!1;let t=(f,b)=>{let x=e.createShader(f);return x?(e.shaderSource(x,b),e.compileShader(x),e.getShaderParameter(x,e.COMPILE_STATUS)?x:(e.deleteShader(x),null)):null},i=t(e.VERTEX_SHADER,Ap),n=t(e.FRAGMENT_SHADER,Ip);if(!i||!n)return i&&e.deleteShader(i),n&&e.deleteShader(n),!1;let a=e.createProgram();if(!a)return e.deleteShader(i),e.deleteShader(n),!1;if(e.attachShader(a,i),e.attachShader(a,n),e.linkProgram(a),e.deleteShader(i),e.deleteShader(n),!e.getProgramParameter(a,e.LINK_STATUS))return e.deleteProgram(a),!1;let o=e.createVertexArray(),s=e.createBuffer(),l=e.createBuffer();if(!o||!s||!l)return o&&e.deleteVertexArray(o),s&&e.deleteBuffer(s),l&&e.deleteBuffer(l),e.deleteProgram(a),!1;e.bindVertexArray(o),e.bindBuffer(e.ARRAY_BUFFER,s),e.bufferData(e.ARRAY_BUFFER,new Float32Array([0,0,1,0,0,1,1,1]),e.STATIC_DRAW),e.enableVertexAttribArray(0),e.vertexAttribPointer(0,2,e.FLOAT,!1,0,0),e.vertexAttribDivisor(0,0),e.bindBuffer(e.ARRAY_BUFFER,l),e.bufferData(e.ARRAY_BUFFER,this.instanceData.byteLength,e.STREAM_DRAW);let c=er*4;for(let f=1;f<=4;f++)e.enableVertexAttribArray(f),e.vertexAttribPointer(f,4,e.FLOAT,!1,c,(f-1)*16),e.vertexAttribDivisor(f,1);e.bindVertexArray(null),e.bindBuffer(e.ARRAY_BUFFER,null),e.useProgram(a),this.uCamera=e.getUniformLocation(a,"u_camera"),this.uViewport=e.getUniformLocation(a,"u_viewport"),this.uTex=e.getUniformLocation(a,"u_tex[0]");let d=new Int32Array(tr);for(let f=0;f<tr;f++)d[f]=f;e.uniform1iv(this.uTex,d);let h=e.createTexture();return h&&(e.activeTexture(e.TEXTURE0),e.bindTexture(e.TEXTURE_2D,h),e.texParameteri(e.TEXTURE_2D,e.TEXTURE_MIN_FILTER,e.NEAREST),e.texParameteri(e.TEXTURE_2D,e.TEXTURE_MAG_FILTER,e.NEAREST),e.texParameteri(e.TEXTURE_2D,e.TEXTURE_WRAP_S,e.CLAMP_TO_EDGE),e.texParameteri(e.TEXTURE_2D,e.TEXTURE_WRAP_T,e.CLAMP_TO_EDGE),e.texImage2D(e.TEXTURE_2D,0,e.RGBA,1,1,0,e.RGBA,e.UNSIGNED_BYTE,new Uint8Array([255,255,255,255]))),this.whiteTex=h,e.disable(e.DEPTH_TEST),e.disable(e.CULL_FACE),e.enable(e.BLEND),e.blendEquation(e.FUNC_ADD),e.blendFuncSeparate(e.SRC_ALPHA,e.ONE_MINUS_SRC_ALPHA,e.ONE,e.ONE_MINUS_SRC_ALPHA),this.gl=e,this.program=a,this.vao=o,this.quadVbo=s,this.instanceVbo=l,!0}cssSize(){if(typeof this._canvas.getBoundingClientRect=="function"){let i=this._canvas.getBoundingClientRect();if(i&&i.width>0&&i.height>0)return{left:i.left,top:i.top,width:i.width,height:i.height}}let e=this._canvas.clientWidth||this._canvas.width||1,t=this._canvas.clientHeight||this._canvas.height||1;return{left:0,top:0,width:e,height:t}}sizeCanvas(){let e=this.cssSize(),t=this._canvas.ownerDocument?.defaultView?.devicePixelRatio||(typeof window<"u"?window.devicePixelRatio:0)||1,i=Math.min(Math.max(1,t),8192/Math.max(1,e.width,e.height),Math.sqrt(16e6/Math.max(1,e.width*e.height))),n=Math.max(1,Math.round(e.width*i)),a=Math.max(1,Math.round(e.height*i));return this._canvas.width!==n&&(this._canvas.width=n),this._canvas.height!==a&&(this._canvas.height=a),{cssW:e.width,cssH:e.height,backingW:n,backingH:a,dpr:n/Math.max(1,e.width)}}screenToTile(e,t,i){let{left:n,top:a,width:o,height:s}=this.cssSize(),l=Math.max(1,i.zoom),c=e-n,d=t-a,h=i.x+(c-o*.5)/l,f=i.y-(d-s*.5)/l;return{x:Math.floor(h+.5)||0,y:Math.ceil(f-.5)||0}}tileToScreen(e,t,i){let{width:n,height:a}=this.cssSize(),o=Math.max(1,i.zoom),s=n*.5+(e-i.x-.5)*o,l=a*.5+(i.y-t-.5)*o;return{left:s,top:l,size:o}}invalidateAll(){this.sceneCache=void 0,this._atlas.beginViewport?.(""),this.drawList.length=0,this.lastMinimap=void 0,this.minimapCache=null}deleteTextureForSource(e){let t=this.textures.get(e);t&&(this.instanceCount&&this.batchTextures.includes(t.tex)&&this.flushGLBatch(),this.textures.delete(e),this.gl&&!this.gl.isContextLost()&&this.gl.deleteTexture(t.tex))}getOrUploadTexture(e,t){let i=this.gl;if(!i||this.contextLost)return null;let n=this.textures.get(e);if(n){if(n.filterLinear!==t){i.activeTexture(i.TEXTURE0),i.bindTexture(i.TEXTURE_2D,n.tex);let a=t?i.LINEAR:i.NEAREST;i.texParameteri(i.TEXTURE_2D,i.TEXTURE_MIN_FILTER,a),i.texParameteri(i.TEXTURE_2D,i.TEXTURE_MAG_FILTER,a),n.filterLinear=t}}else{this.textures.size>=2048&&this.deleteTextureForSource(this.textures.keys().next().value);let a=i.createTexture();if(!a)return null;let o=Dp(e);i.activeTexture(i.TEXTURE0),i.bindTexture(i.TEXTURE_2D,a),i.pixelStorei(i.UNPACK_FLIP_Y_WEBGL,!1),i.pixelStorei(i.UNPACK_PREMULTIPLY_ALPHA_WEBGL,!1);let s=t?i.LINEAR:i.NEAREST;i.texParameteri(i.TEXTURE_2D,i.TEXTURE_MIN_FILTER,s),i.texParameteri(i.TEXTURE_2D,i.TEXTURE_MAG_FILTER,s),i.texParameteri(i.TEXTURE_2D,i.TEXTURE_WRAP_S,i.CLAMP_TO_EDGE),i.texParameteri(i.TEXTURE_2D,i.TEXTURE_WRAP_T,i.CLAMP_TO_EDGE),i.texImage2D(i.TEXTURE_2D,0,i.RGBA,i.RGBA,i.UNSIGNED_BYTE,e),n={tex:a,width:o.w,height:o.h,filterLinear:t},this.textures.set(e,n)}return n}flushGLBatch(){let e=this.gl;if(!(!e||this.instanceCount===0)){for(let t=0;t<tr;t++)e.activeTexture(e.TEXTURE0+t),e.bindTexture(e.TEXTURE_2D,t<this.batchTextures.length?this.batchTextures[t]:this.whiteTex);e.bindBuffer(e.ARRAY_BUFFER,this.instanceVbo),e.bufferData(e.ARRAY_BUFFER,this.instanceData.byteLength,e.STREAM_DRAW),e.bufferSubData(e.ARRAY_BUFFER,0,this.instanceData,0,this.instanceCount*er),e.drawArraysInstanced(e.TRIANGLE_STRIP,0,4,this.instanceCount),this.instanceCount=0,this.batchTextures.length=0}}pushGLSolid(e,t,i,n,a,o,s){this.instanceCount>=Ss&&this.flushGLBatch();let l=this.instanceCount*er,c=this.instanceData;c[l]=e,c[l+1]=t,c[l+2]=i,c[l+3]=n,c[l+4]=a,c[l+5]=o,c[l+6]=-1,c[l+7]=0,c[l+8]=0,c[l+9]=0,c[l+10]=1,c[l+11]=1,c[l+12]=s[0],c[l+13]=s[1],c[l+14]=s[2],c[l+15]=s[3],this.instanceCount++}pushGLSprite(e,t,i,n,a,o,s,l){let c=this.getOrUploadTexture(s.source,this.currentLinearFilter);if(!c)return;let d=this.batchTextures.indexOf(c.tex);d<0&&(this.batchTextures.length>=tr&&this.flushGLBatch(),d=this.batchTextures.length,this.batchTextures.push(c.tex)),this.instanceCount>=Ss&&(this.flushGLBatch(),d=0,this.batchTextures.push(c.tex));let h=s.u0??s.sx/c.width,f=s.v0??s.sy/c.height,b=s.u1??(s.sx+s.sw)/c.width,x=s.v1??(s.sy+s.sh)/c.height;if(this.currentLinearFilter&&(s.sw<c.width||s.sh<c.height)){let v=Math.min(.5/c.width,(b-h)*.25),L=Math.min(.5/c.height,(x-f)*.25);h+=v,b-=v,f+=L,x-=L}let k=this.instanceCount*er,T=this.instanceData;T[k]=e,T[k+1]=t,T[k+2]=i,T[k+3]=n,T[k+4]=a,T[k+5]=o,T[k+6]=d,T[k+7]=0,T[k+8]=h,T[k+9]=f,T[k+10]=b,T[k+11]=x,T[k+12]=l[0],T[k+13]=l[1],T[k+14]=l[2],T[k+15]=l[3],this.instanceCount++}resolveSmoothedSprites(e,t,i,n,a){let o=hi(a.icon)?void 0:this._atlas.getIndex();if(!a.gagsConfig&&a.icon){let s=jl(e,t,i,n,o);if(s&&s.length>0){if(s.length===1){let l=s[0],c=this._atlas.hasSheetState(a.icon,l.state);if(c===!0)return[{sprite:this._atlas.getSprite({...a,state:l.state,dir:l.dir}),dx:l.dx??0,dy:l.dy??0}];if(c===!1){let d=Ep.exec(l.state);if(d){let h=Number(d[2]),f=h&15;if(f!==h){let b=`${d[1]}-${f}`;if(this._atlas.hasSheetState(a.icon,b)===!0)return[{sprite:this._atlas.getSprite({...a,state:b,dir:l.dir}),dx:l.dx??0,dy:l.dy??0}]}}}}else if(this._atlas.hasSheetState(a.icon,s[0].state)===!0)return s.map(c=>({sprite:this._atlas.getSprite({...a,state:c.state,dir:c.dir}),dx:c.dx??0,dy:c.dy??0}))}}return[{sprite:this._atlas.getSprite(a),dx:0,dy:0}]}getAreaLabelTexture(e){let t=this.areaLabels.get(e);if(t)return t;let i=this._canvas.ownerDocument;if(!i||typeof i.createElement!="function")return null;let n=i.createElement("canvas"),a=n.getContext("2d");if(!a)return null;let o=Rp(e);a.font="600 11px ui-monospace, SFMono-Regular, Menlo, monospace";let s=Math.ceil(a.measureText(o).width),l=Math.min(220,Math.max(36,s+14)),c=18;if(n.width=l,n.height=c,a.fillStyle="rgba(8, 16, 28, 0.78)",a.fillRect(0,0,l,c),a.strokeStyle=Hl(mn(e,.85)),a.lineWidth=1,a.strokeRect(.5,.5,l-1,c-1),a.font="600 11px ui-monospace, SFMono-Regular, Menlo, monospace",a.fillStyle="#eef6ff",a.textBaseline="middle",a.textAlign="center",a.fillText(o,l*.5,c*.5+.5,l-8),this.areaLabels.size>=256){let h=this.areaLabels.keys().next().value;this.deleteTextureForSource(this.areaLabels.get(h).canvas),this.areaLabels.delete(h)}let d={canvas:n,width:l,height:c};return this.areaLabels.set(e,d),d}render(e,t){if(this.disposed||this.contextLost)return;let i=e.consumeDirty?.(),{camera:n}=t;if(!(n.zoom>0))return;let a=this.sizeCanvas(),{cssW:o,cssH:s,backingW:l,backingH:c,dpr:d}=a,h=Math.max(1,n.zoom),f=h*d,b=f/32,x=o/h*.5,k=s/h*.5,T=Math.max(1,Math.floor(n.x-x)-2),v=Math.min(e.width,Math.ceil(n.x+x)+2),L=Math.max(1,Math.floor(n.y-k)-2),_=Math.min(e.height,Math.ceil(n.y+k)+2),y=JSON.stringify([e.revision,e.width,e.height,e.z,T,v,L,_,t.multiZPreview,n.zoom>=10,t.filter]);if(i==="all"||i?.size||this.sceneCache?.source!==e||this.sceneCache.key!==y){this._atlas.beginViewport?.(y);let A=this.buildDrawList(e,t,T,v,L,_);this.sceneCache={source:e,key:y,...A}}let{areaGrid:w,areaCentroids:E}=this.sceneCache,M=this.drawList,C={source:e,opts:t,minX:T,maxX:v,minY:L,maxY:_,tilePx:f,iconScale:b,dpr:d,backingW:l,backingH:c,areaGrid:w,areaCentroids:E};return this.backend==="webgl2"&&this.gl&&this.program&&this.vao?this.renderWebGL2(M,C):this.ctx2d&&this.renderCanvas2D(M,C),a}buildDrawList(e,t,i,n,a,o){let{filter:s,camera:l}=t,c=this._atlas.getIndex(),d=this.drawList,h=new Map;d.length=0;let f=(s.areaTint||s.areaLabels)&&s.visible.area,b=f?new Map:null,x=s.areaLabels&&s.visible.area&&l.zoom>=10?new Map:null,k=(M,C,A,$,z,O,j,ae)=>{for(let Q=0;Q<$.length;Q++){let J=$[Q],pe=fn(c,J.path),Ie=mi(J,pe);if(Ie==="area"){if(ae&&f&&mt(J,s,pe)){let ie=(A-1)*e.width+(C-1);if(b.set(ie,J.path),x&&!Ls(J.path)){let ee=x.get(J.path);ee||(ee={sx:0,sy:0,count:0},x.set(J.path,ee)),ee.sx+=C,ee.sy+=A,ee.count++}}continue}if(j&&Ie==="turf"&&Zl(J.path)||!mt(J,s,pe))continue;h.has(J)||h.set(J,this._atlas.resolveVisual(J));let he=h.get(J);if(he){if(he.color[3]<=.002)continue;let ie=this.resolveSmoothedSprites(M,C,A,J,he),ee=O?Ms(he.color,O):he.color,fe=!1;for(let F=0;F<ie.length;F++){let se=ie[F];se.sprite&&(fe=!0,d.push({zOffset:z,plane:he.plane,layer:he.layer,y:A,stackIndex:Q,x:C,widthPx:se.sprite.width,heightPx:se.sprite.height,pixelOffX:he.pixelX+se.dx,pixelOffY:he.pixelY+se.dy,sprite:se.sprite,matrix:he.matrix,color:ee}))}if(!fe){let F=Ts(Ie),se=Ur(Ie,J.path);d.push({zOffset:z,plane:he.plane,layer:he.layer,y:A,stackIndex:Q,x:C,widthPx:F.w,heightPx:F.h,pixelOffX:F.ox,pixelOffY:F.oy,color:O?Ms(se,O):se})}}else{let ie=Ts(Ie),ee=Ur(Ie,J.path);d.push({zOffset:z,plane:pe?.plane??0,layer:pe?.layer??Nl(Ie),y:A,stackIndex:Q,x:C,widthPx:ie.w,heightPx:ie.h,pixelOffX:ie.ox,pixelOffY:ie.oy,color:O?Ms(ee,O):ee})}}},T=!!(t.multiZPreview&&e.z>1&&typeof e.hasZLoaded=="function"),v=e.z-1,L=e.z-2,_=T&&e.hasZLoaded(v),y=T&&L>=1&&e.hasZLoaded(L),w=_?{width:e.width,height:e.height,z:v,revision:e.revision,getStack:(M,C)=>e.getStack(M,C,v)}:null,E=y?{width:e.width,height:e.height,z:L,revision:e.revision,getStack:(M,C)=>e.getStack(M,C,L)}:null;for(let M=a;M<=o;M++)for(let C=i;C<=n;C++){let A=e.getStack(C,M);if(!A||A.length===0)continue;let $=!1;if(_&&$l(A)){let z=e.getStack(C,M,v);if(z&&z.length>0){$=!0;let O=!1;if(y&&$l(z)){let j=e.getStack(C,M,L);j&&j.length>0&&(O=!0,k(E,C,M,j,-2,Bp,!1,!1))}k(w,C,M,z,-1,zp,O,!1)}}k(e,C,M,A,0,null,$,!0)}return d.sort((M,C)=>M.zOffset-C.zOffset||M.plane-C.plane||M.layer-C.layer||C.y-M.y||M.stackIndex-C.stackIndex),{areaGrid:b,areaCentroids:x}}renderWebGL2(e,t){let i=this.gl,{opts:n,tilePx:a,iconScale:o,backingW:s,backingH:l}=t,{camera:c}=n;i.viewport(0,0,s,l),n.neutral?i.clearColor(.063,.063,.063,1):n.lightTheme?i.clearColor(.84,.88,.93,1):i.clearColor(.03,.06,.11,1),i.clear(i.COLOR_BUFFER_BIT),i.useProgram(this.program),i.bindVertexArray(this.vao),i.uniform4f(this.uCamera,c.x,c.y,a,o),i.uniform2f(this.uViewport,s,l),this.currentLinearFilter=a<12,this.instanceCount=0,this.batchTextures.length=0;for(let d=0;d<e.length;d++){let h=e[d];if(h.sprite){let f=h.matrix?this.variant(h.sprite,h.matrix):h.sprite;this.pushGLSprite(h.x,h.y,h.widthPx,h.heightPx,h.pixelOffX,h.pixelOffY,f,h.color)}else this.pushGLSolid(h.x,h.y,h.widthPx,h.heightPx,h.pixelOffX,h.pixelOffY,h.color)}this.emitOverlays(t,{solid:(d,h,f,b,x,k,T)=>this.pushGLSolid(d,h,f,b,x,k,T),sprite:(d,h,f,b,x,k,T,v)=>this.pushGLSprite(d,h,f,b,x,k,T,v)}),this.flushGLBatch(),i.bindVertexArray(null)}variant(e,t){let i=this.spriteIds.get(e);i===void 0&&this.spriteIds.set(e,i=++this.nextSpriteId);let n=i+":"+t.join(","),a=this.variants.get(n);if(a)return a;let{sw:o,sh:s}=e,l=o*s,c=4*1024*1024;if(l<=0||l>c)return e;let d=this._canvas.ownerDocument?.createElement("canvas");if(!d)return e;d.width=o,d.height=s;let h=d.getContext("2d",{willReadFrequently:!0});if(!h)return e;h.drawImage(e.source,e.sx,e.sy,o,s,0,0,o,s);let f=h.getImageData(0,0,o,s);for(Do(f.data,t),h.putImageData(f,0,0);this.variants.size>=512||this.variantPixels+l>c;){let x=this.variants.keys().next().value,k=this.variants.get(x);this.deleteTextureForSource(k.source),this.variants.delete(x),this.variantPixels-=k.sw*k.sh}let b={source:d,sx:0,sy:0,sw:o,sh:s,width:e.width,height:e.height};return this.variants.set(n,b),this.variantPixels+=l,b}drawTintedCanvas2D(e,t,i,n,a,o,s){let[l,c,d,h]=i;if(h<=.002)return;if(l!==1||c!==1||d!==1){let b=this.lastTint;if(b?.sprite===t&&b.r===l&&b.g===c&&b.b===d)t=b.result;else{let x=this.variant(t,[l,0,0,0,0,c,0,0,0,0,d,0,0,0,0,1,0,0,0,0]);this.lastTint={sprite:t,r:l,g:c,b:d,result:x},t=x}}let f=e.globalAlpha;e.globalAlpha=h,e.drawImage(t.source,t.sx,t.sy,t.sw,t.sh,n,a,o,s),e.globalAlpha=f}renderCanvas2D(e,t){let i=this.ctx2d,{opts:n,tilePx:a,iconScale:o,backingW:s,backingH:l}=t,{camera:c}=n;i.save(),i.imageSmoothingEnabled=a<12,i.fillStyle=n.neutral?"#101010":n.lightTheme?"#d6e0ed":"#08101c",i.fillRect(0,0,s,l);let d=(f,b,x,k,T,v,L)=>{if(L[3]<=.002)return;let _=s*.5+(f-c.x-.5)*a,y=l*.5+(c.y-b+.5)*a,w=x*o,E=k*o,M=_+T*o,C=y-v*o-E;i.fillStyle=Hl(L),i.fillRect(M,C,w,E)},h=(f,b,x,k,T,v,L,_)=>{let y=s*.5+(f-c.x-.5)*a,w=l*.5+(c.y-b+.5)*a,E=x*o,M=k*o,C=y+T*o,A=w-v*o-M,$=Math.round(C),z=Math.round(A);this.drawTintedCanvas2D(i,L,_,$,z,Math.round(C+E)-$,Math.round(A+M)-z)};for(let f=0;f<e.length;f++){let b=e[f];if(b.sprite){let x=b.matrix?this.variant(b.sprite,b.matrix):b.sprite;h(b.x,b.y,b.widthPx,b.heightPx,b.pixelOffX,b.pixelOffY,x,b.color)}else d(b.x,b.y,b.widthPx,b.heightPx,b.pixelOffX,b.pixelOffY,b.color)}this.emitOverlays(t,{solid:d,sprite:h}),i.restore()}emitOverlays(e,t){let{source:i,opts:n,minX:a,maxX:o,minY:s,maxY:l,iconScale:c,dpr:d,areaGrid:h,areaCentroids:f}=e,{camera:b,filter:x}=n,k=d/Math.max(.01,c),T=1/Math.max(.01,c),v=(y,w,E,M,C,A)=>{let $=E*32,z=M*32,O=C;t.solid(y,w,$,O,0,0,A),t.solid(y,w,$,O,0,z-O,A),t.solid(y,w,O,z,0,0,A),t.solid(y,w,O,z,$-O,0,A)},L=(y,w,E,M)=>{let C=Math.min(12,8*k+E);for(let[A,$]of[[0,0],[1,0],[0,1],[1,1]])t.solid(y,w,C,E,A*(32-C),$*(32-E),M),t.solid(y,w,E,C,A*(32-E),$*(32-C),M)},_=(y,w,E,M,C,A,$)=>{let z=E*32,O=M*32,j=C,ae=A*2;for(let Q=0;Q<z;Q+=ae){let J=Math.min(A,z-Q);t.solid(y,w,J,j,Q,0,$),t.solid(y,w,J,j,Q,O-j,$)}for(let Q=0;Q<O;Q+=ae){let J=Math.min(A,O-Q);t.solid(y,w,j,J,0,Q,$),t.solid(y,w,j,J,z-j,Q,$)}};if(x.areaTint&&h&&h.size>0){let y=Math.max(1.5*k,1.5);for(let[w,E]of h){let M=w%i.width+1,C=Math.floor(w/i.width)+1,A=Ls(E);if(t.solid(M,C,32,32,0,0,mn(E,A?.08:.26)),!A){let $=mn(E,.85),z=C<i.height&&h.get(w+i.width)===E,O=C>1&&h.get(w-i.width)===E,j=M<i.width&&h.get(w+1)===E,ae=M>1&&h.get(w-1)===E;z||t.solid(M,C,32,y,0,32-y,$),O||t.solid(M,C,32,y,0,0,$),j||t.solid(M,C,y,32,32-y,0,$),ae||t.solid(M,C,y,32,0,0,$)}}}if(n.grid&&b.zoom>=8&&a<=o&&s<=l){let y=n.neutral?[0,0,0,.34]:n.lightTheme?[.12,.18,.28,.18]:[.62,.9,1,.16],w=T,E=(o-a+1)*32,M=(l-s+1)*32;for(let C=a;C<=o+1;C++)t.solid(C,s,w,M,0,0,y);for(let C=s;C<=l+1;C++)t.solid(a,C,E,w,0,0,y)}if(i.width>0&&i.height>0&&v(1,1,i.width,i.height,Math.max(1.5*k,1),n.neutral?[.45,.45,.45,1]:[.36,.74,.94,.56]),i.diffTiles&&i.diffTiles.size>0){let y=Math.max(1.5*k,1.5);for(let w of i.diffTiles){let E=w%i.width+1,M=Math.floor(w/i.width)+1;if(!(E<a||E>o||M<s||M>l)){if(n.neutral){n.marks?n.marks.has(w)||v(E,M,1,1,y/2,[1,1,1,.5]):v(E,M,1,1,y,[.94,.7,.29,.95]);continue}t.solid(E,M,32,32,0,0,[.14,.88,.78,.26]),v(E,M,1,1,y,[.32,.98,.88,.88])}}}if(n.marks)for(let y of n.marks){let w=y%i.width+1,E=Math.floor(y/i.width)+1;w<a||w>o||E<s||E>l||v(w,E,1,1,Math.max(1.5*k,1.5),[.94,.7,.29,.95])}if(i.searchHighlights&&i.searchHighlights.size>0){let y=Math.max(2*k,2);for(let w of i.searchHighlights){let E=w%i.width+1,M=Math.floor(w/i.width)+1;if(!(E<a||E>o||M<s||M>l)){if(n.neutral){v(E,M,1,1,y,[1,.45,.92,1]);continue}t.solid(E,M,32,32,0,0,[.96,.28,.86,.28]),v(E,M,1,1,y,[1,.84,.24,.96])}}}if(i.lintHighlights&&i.lintHighlights.size>0){let y=Math.max(1.5*k,1.5);for(let[w,E]of i.lintHighlights){let M=w%i.width+1,C=Math.floor(w/i.width)+1;if(M<a||M>o||C<s||C>l)continue;let A=Op(E);t.solid(M,C,32,32,0,0,[A[0],A[1],A[2],.2]),v(M,C,1,1,y,A),t.solid(M,C,9,9,22,22,[.04,.07,.12,.9]),t.solid(M,C,7,7,23,23,A)}}if(f&&f.size>0)for(let[y,w]of f){if(w.count===0)continue;let E=this.getAreaLabelTexture(y);if(!E)continue;let M=w.sx/w.count,C=w.sy/w.count,A=E.width*k,$=E.height*k,z={source:E.canvas,sx:0,sy:0,sw:E.width,sh:E.height,width:E.width,height:E.height,u0:0,v0:0,u1:1,v1:1};t.sprite(M,C,A,$,16-A*.5,16-$*.5,z,[1,1,1,.96])}if(n.ghost&&n.ghost.points.length>0&&this.emitGhostPreview(n.ghost,e,t,v),n.neutral&&n.selection&&n.selection.width>0&&n.selection.height>0){let y=n.selection;y.width*y.height>1&&t.solid(y.x,y.y,y.width*32,y.height*32,0,0,[.25,.51,1,.12]),v(y.x,y.y,y.width,y.height,4*k,[.04,.1,.22,1]),v(y.x,y.y,y.width,y.height,3*k,[.25,.51,1,1])}else if(n.selection&&n.selection.width>0&&n.selection.height>0){let y=n.selection;t.solid(y.x,y.y,y.width*32,y.height*32,0,0,[.34,.8,1,.14]);let w=Math.max(3*k,2.5),E=Math.max(1.5*k,1.5);v(y.x,y.y,y.width,y.height,w,[.03,.08,.14,.85]),_(y.x,y.y,y.width,y.height,E,Math.max(6*k,4),[.46,.94,1,.98])}if(n.hover){let y=n.hover;if(y.x>=a&&y.x<=o&&y.y>=s&&y.y<=l){let w=Vp(y.color);if(n.neutral)L(y.x,y.y,4*k,[0,0,0,.8]),L(y.x,y.y,2*k,y.color==="pick"||y.color==="delete"?w:[1,1,1,1]);else{let E=Math.max(3*k,2.5),M=Math.max(1.5*k,1.5);v(y.x,y.y,1,1,E,[.03,.08,.14,.85]),v(y.x,y.y,1,1,M,w);let C=Math.max(4*k,4);t.solid(y.x,y.y,C,C,-C*.25,-C*.25,w),t.solid(y.x,y.y,C,C,32-C*.75,-C*.25,w),t.solid(y.x,y.y,C,C,-C*.25,32-C*.75,w),t.solid(y.x,y.y,C,C,32-C*.75,32-C*.75,w)}}}i.player&&this.emitPlayerMarker(i.player,t)}emitGhostPreview(e,t,i,n){let{minX:a,maxX:o,minY:s,maxY:l,iconScale:c,dpr:d}=t,h=d/Math.max(.01,c),f=Math.max(1.5*h,1.5),b=e.valid?[.58,1,.72,.72]:[1,.44,.46,.72],x=e.valid?[.24,.94,.56,.2]:[.96,.24,.3,.26],k=e.valid?[.4,1,.66,.94]:[1,.44,.48,.96],T=(v,L,_)=>{if(v<a||v>o||L<s||L>l)return;let y=[];for(let w=0;w<_.length;w++){let E=_[w];if(E.kind==="area")continue;let M=this._atlas.resolveVisual(E);if(M){let z=this._atlas.getSprite(M);if(z){y.push({zOffset:0,plane:M.plane,layer:M.layer,y:L,stackIndex:w,x:v,widthPx:z.width,heightPx:z.height,pixelOffX:M.pixelX,pixelOffY:M.pixelY,sprite:z,matrix:M.matrix,color:[M.color[0]*b[0],M.color[1]*b[1],M.color[2]*b[2],M.color[3]*b[3]]});continue}}let C=mi(E),A=Ts(C),$=Ur(C,E.path);y.push({zOffset:0,plane:M?.plane??0,layer:M?.layer??Nl(C),y:L,stackIndex:w,x:v,widthPx:A.w,heightPx:A.h,pixelOffX:A.ox,pixelOffY:A.oy,color:[$[0]*b[0],$[1]*b[1],$[2]*b[2],.65]})}y.sort((w,E)=>w.plane-E.plane||w.layer-E.layer||w.stackIndex-E.stackIndex);for(let w=0;w<y.length;w++){let E=y[w];if(E.sprite){let M=E.matrix?this.variant(E.sprite,E.matrix):E.sprite;i.sprite(E.x,E.y,E.widthPx,E.heightPx,E.pixelOffX,E.pixelOffY,M,E.color)}else i.solid(E.x,E.y,E.widthPx,E.heightPx,E.pixelOffX,E.pixelOffY,E.color)}};if(e.block&&e.block.width>0&&e.block.height>0){let{width:v,height:L,tiles:_}=e.block;for(let y of e.points){for(let w=0;w<L;w++)for(let E=0;E<v;E++){let M=_[w*v+E],C=y.x+E,A=y.y+w;C<a||C>o||A<s||A>l||(M&&M.length>0&&T(C,A,M),i.solid(C,A,32,32,0,0,x))}n(y.x,y.y,v,L,f*1.4,k)}return}for(let v of e.points)if(!(v.x<a||v.x>o||v.y<s||v.y>l)){if(e.mode==="erase"){i.solid(v.x,v.y,32,32,0,0,[.95,.24,.34,.34]);for(let L=0;L<6;L++){let _=6+L*3.2;i.solid(v.x,v.y,4,4,_,_,[1,.78,.74,.92]),i.solid(v.x,v.y,4,4,28-_,_,[1,.78,.74,.92])}n(v.x,v.y,1,1,f,[1,.45,.52,.95]);continue}e.prefabs&&e.prefabs.length>0&&T(v.x,v.y,e.prefabs),i.solid(v.x,v.y,32,32,0,0,x),n(v.x,v.y,1,1,f,k)}}emitPlayerMarker(e,t){let{x:i,y:n,dir:a}=e;t.solid(i,n,18,18,7,7,[.03,.09,.16,.92]),t.solid(i,n,12,12,10,10,[.24,.95,.88,.98]),t.solid(i,n,6,6,13,13,[1,.9,.42,1]);let o=0,s=0;a&1&&(s+=1),a&2&&(s-=1),a&4&&(o+=1),a&8&&(o-=1),o===0&&s===0&&(s=-1),t.solid(i,n,8,8,12+o*10,12+s*10,[.03,.09,.16,.95]),t.solid(i,n,6,6,13+o*10,13+s*10,[1,.86,.3,1])}renderMinimap(e,t,i,n,a,o=!1){if(this.disposed||t.width<=0||t.height<=0)return;let s=e.getContext("2d");if(!s)return;let l=e.width||e.clientWidth||180,c=e.height||e.clientHeight||180;e.width!==l&&(e.width=l),e.height!==c&&(e.height=c);let d=!this.minimapCache||this.minimapCache.source!==t||this.minimapCache.width!==t.width||this.minimapCache.height!==t.height||this.minimapCache.z!==t.z||this.minimapCache.revision!==t.revision||this.minimapCache.neutral!==o,h=[l,c,n,a,i.x,i.y,i.zoom,t.player?.x,t.player?.y].join(":");if(!d&&this.lastMinimap?.target===e&&this.lastMinimap.key===h)return;if(this.lastMinimap={target:e,key:h},d){let C=e.ownerDocument??this._canvas.ownerDocument,A=this.minimapCache?.canvas;if(!A&&C&&typeof C.createElement=="function"&&(A=C.createElement("canvas")),A){A.width=t.width,A.height=t.height;let $=A.getContext("2d");if($&&typeof $.createImageData=="function"){let z=$.createImageData(t.width,t.height),O=z.data;for(let j=1;j<=t.height;j++){let Q=(t.height-j)*t.width;for(let J=1;J<=t.width;J++){let pe=Fl(t.getStack(J,j),o),Ie=(Q+(J-1))*4;O[Ie]=pe[0],O[Ie+1]=pe[1],O[Ie+2]=pe[2],O[Ie+3]=pe[3]}}$.putImageData(z,0,0),this.minimapCache={source:t,canvas:A,width:t.width,height:t.height,z:t.z,revision:t.revision,neutral:o}}}}s.save(),s.fillStyle=o?"#0e0e0e":"#050b14",s.fillRect(0,0,l,c);let f=Math.min(l/t.width,c/t.height),b=t.width*f,x=t.height*f,k=(l-b)*.5,T=(c-x)*.5;if(s.imageSmoothingEnabled=!1,this.minimapCache)s.drawImage(this.minimapCache.canvas,k,T,b,x);else for(let C=1;C<=t.height;C++){let A=t.height-C;for(let $=1;$<=t.width;$++){let z=Fl(t.getStack($,C),o);s.fillStyle=`rgb(${z[0]},${z[1]},${z[2]})`,s.fillRect(k+($-1)*f,T+A*f,Math.ceil(f),Math.ceil(f))}}if(s.strokeStyle=o?"transparent":"rgba(110, 199, 232, 0.35)",s.lineWidth=1,s.strokeRect(k+.5,T+.5,b-1,x-1),t.player){let C=k+(t.player.x-.5)*f,A=T+(t.height-t.player.y+.5)*f;s.fillStyle="#ffe066",s.fillRect(C-2,A-2,4,4)}let v=Math.max(1,i.zoom),L=Math.max(1,n/v),_=Math.max(1,a/v),y=k+(i.x-.5-L*.5)*f,w=T+(t.height-i.y+.5-_*.5)*f,E=L*f,M=_*f;s.fillStyle=o?"transparent":"rgba(92, 242, 255, 0.14)",s.fillRect(y,w,E,M),s.strokeStyle=o?"#5c94ff":"#5cf2ff",s.lineWidth=1.5,s.strokeRect(y,w,E,M),s.restore()}dispose(){if(this.disposed)return;this.disposed=!0,this.unsubscribeEvict&&(this.unsubscribeEvict(),this.unsubscribeEvict=void 0),this.onContextLostBound&&typeof this._canvas.removeEventListener=="function"&&this._canvas.removeEventListener("webglcontextlost",this.onContextLostBound),this.onContextRestoredBound&&typeof this._canvas.removeEventListener=="function"&&this._canvas.removeEventListener("webglcontextrestored",this.onContextRestoredBound);let e=this.gl;if(e&&!e.isContextLost()){for(let t of this.textures.values())e.deleteTexture(t.tex);this.whiteTex&&e.deleteTexture(this.whiteTex),this.quadVbo&&e.deleteBuffer(this.quadVbo),this.instanceVbo&&e.deleteBuffer(this.instanceVbo),this.vao&&e.deleteVertexArray(this.vao),this.program&&e.deleteProgram(this.program)}this.textures.clear(),this.batchTextures.length=0,this.drawList.length=0,this.areaLabels.clear(),this.minimapCache=null,this.lastMinimap=void 0,this.unwatch?.(),this.sceneCache=void 0,this.variants.clear(),this.lastTint=void 0,this.gl=null,this.ctx2d=null,this.program=null,this.vao=null,this.quadVbo=null,this.instanceVbo=null,this.whiteTex=null}};var $p=`station|曙光站|Dawn Station|曙光站|暁ステーション|새벽 기지|Станция «Заря»|Estación Aurora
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
dragPanelTip|拖动移动位置，双击复位|Drag to move, double-click to reset|拖曳移動位置，雙擊復位|ドラッグで移動、ダブルクリックで位置をリセット|드래그하여 이동, 더블클릭으로 위치 초기화|Перетащите для перемещения, двойной щелчок — сброс|Arrastra para mover, doble clic para restablecer`,Np=new Map($p.split(`
`).map(r=>{let[e,...t]=r.split("|");return[e,t]}));function g(r){let e=["zh-Hans","en","zh-Hant","ja","ko","ru","es"].indexOf(document.documentElement.lang),t=Np.get(r);return t?.[e]||t?.[e===2?0:1]||t?.[0]||P(r)}var Fp=30,Wl=8,Gl="dmrun.world2.favorites",Xl="dmrun.world2.recent",Ul=60,aa=["/turf","/obj","/mob","/area"];function gn(r,e,t,i){let n=r.width||24,a=r.getContext("2d");if(!a)return;if(a.clearRect(0,0,n,n),a.imageSmoothingEnabled=!1,e&&e.sw>0&&e.sh>0){let c=Math.min(n/e.sw,n/e.sh),d=Math.max(1,Math.round(e.sw*c)),h=Math.max(1,Math.round(e.sh*c)),f=Math.floor((n-d)/2),b=Math.floor((n-h)/2);try{a.drawImage(e.source,e.sx,e.sy,e.sw,e.sh,f,b,d,h);return}catch{}}let o=i?.kind??nt(t),s=o==="area"?Un(t,.55):o==="turf"?t.includes("wall")||t.includes("closed")?"#4a5c72":t.includes("space")?"#0b1424":"#2f4a5c":o==="mob"?"#7b4e8d":t.includes("cable")?"#d9822b":t.includes("pipe")||t.includes("atmospherics")?"#3694c9":t.includes("door")||t.includes("airlock")?"#4ca89b":"#3d5e7a";a.fillStyle=s,a.fillRect(2,2,n-4,n-4),a.strokeStyle="rgba(255,255,255,0.22)",a.lineWidth=1,a.strokeRect(2.5,2.5,n-5,n-5);let l=o==="turf"?"T":o==="obj"?"O":o==="mob"?"M":o==="area"?"A":"?";a.fillStyle="rgba(255,255,255,0.85)",a.font=`600 ${Math.max(9,Math.round(n*.45))}px ui-monospace, monospace`,a.textAlign="center",a.textBaseline="middle",a.fillText(l,n/2,n/2+.5)}function Yl(r){try{let e=localStorage.getItem(r);if(!e)return[];let t=JSON.parse(e);return Array.isArray(t)?t.filter(i=>typeof i=="string"):[]}catch{return[]}}function Kl(r,e){try{localStorage.setItem(r,JSON.stringify(Array.from(e)))}catch{}}var sa=class{constructor(e,t,i,n){this.atlas=e;this.callbacks=t;this.look=n;this.rowHeight=n?.rowHeight??Fp,this.searchInput=te("","search"),this.searchInput.className="wb-tree-search",this.searchInput.placeholder=g("treeSearchPlaceholder"),this.searchInput.setAttribute("aria-label",g("treeSearchPlaceholder")),this.searchInput.spellcheck=!1,this.countLabel=u("span","wb-tree-count mono","0"),this.pillsRow=u("div","wb-tree-pills"),this.buildPills(),this.spacer=u("div","wb-tree-spacer"),this.content=u("div","wb-tree-items"),this.spacer.append(this.content),this.viewport=u("div","wb-tree-viewport",this.spacer),this.viewport.setAttribute("role","tree");let a=u("div","wb-tree-search-wrap",this.searchInput,this.countLabel);this.root=u("div","wb-tree-panel",a,this.pillsRow,this.viewport),this.searchInput.addEventListener("input",()=>{clearTimeout(this.searchTimer),this.searchTimer=window.setTimeout(()=>{this.query=this.searchInput.value.trim().toLowerCase(),this.recomputeVisible(),this.viewport.scrollTop=0,this.renderVisible()},90)},{signal:i}),this.viewport.addEventListener("scroll",()=>{this.scrollRaf||(this.scrollRaf=requestAnimationFrame(()=>{this.scrollRaf=0,this.renderVisible()}))},{passive:!0,signal:i});let o=new ResizeObserver(()=>this.renderVisible());o.observe(this.viewport),this.unwatchAtlas=this.atlas.watch(()=>{this.thumbRaf||(this.thumbRaf=requestAnimationFrame(()=>{this.thumbRaf=0,this.refreshVisibleThumbs()}))}),i.addEventListener("abort",()=>{clearTimeout(this.searchTimer),cancelAnimationFrame(this.scrollRaf),cancelAnimationFrame(this.thumbRaf),o.disconnect(),this.unwatchAtlas()},{once:!0})}atlas;callbacks;look;root;searchInput;countLabel;pillsRow;viewport;spacer;content;index;fallbackPaths=new Set;nodeMap=new Map;rootNodes=[];expanded=new Set(aa);favorites=new Set(Yl(Gl));recent=Yl(Xl);category="all";query="";activePath="";rows=[];rowHeight;below=new WeakMap;scrollRaf=0;thumbRaf=0;searchTimer=0;unwatchAtlas;buildPills(){let e=[["all",g("catAll")],["turf","Turf"],["obj","Obj"],["mob","Mob"],["area","Area"],["favorites",g("catFavorites")],["recent",g("catRecent")]];this.pillsRow.replaceChildren(...e.map(([t,i])=>{let n=this.look&&(t==="favorites"||t==="recent")?this.look.mark(t):i,a=u("button","wb-pill",n);return n!==i&&(a.title=i),a.type="button",a.dataset.cat=t,a.setAttribute("aria-pressed",String(this.category===t)),a.onclick=()=>{this.category=t;for(let o of this.pillsRow.querySelectorAll("button"))o.setAttribute("aria-pressed",String(o.dataset.cat===t));this.recomputeVisible(),this.viewport.scrollTop=0,this.renderVisible()},a}))}setData(e,t){this.index=e,this.fallbackPaths=new Set(t),this.rebuildTree(),this.refreshLocale(),this.recomputeVisible(),this.renderVisible()}refreshLocale(){this.look&&(this.buildPills(),this.searchInput.placeholder=this.look.placeholder(this.index?.type_count??this.nodeMap.size),this.searchInput.setAttribute("aria-label",this.searchInput.placeholder))}find(e,t){let i=e.toLowerCase().split(/\s+/).filter(Boolean),n=i.at(-1)??"";return[...this.nodeMap.values()].filter(a=>i.every(o=>a.searchHaystack.includes(o))).map(a=>({node:a,rank:a.segment===n?0:a.segment.startsWith(n)?1:2})).sort((a,o)=>a.rank-o.rank||a.node.path.length-o.node.path.length).slice(0,t).map(({node:a})=>({path:a.path,name:a.meta?.name}))}recentPaths(){return this.recent.filter(e=>this.nodeMap.has(e))}isFavorite(e){return this.favorites.has(e)}toggleFavorite(e){this.favorites.has(e)?this.favorites.delete(e):this.favorites.add(e),Kl(Gl,this.favorites),this.category==="favorites"&&this.recomputeVisible(),this.renderVisible()}setActivePath(e,t=!1){if(this.activePath=e,t&&e){let i=this.recent.indexOf(e);i>=0&&this.recent.splice(i,1),this.recent.unshift(e),this.recent.length>Ul&&(this.recent.length=Ul),Kl(Xl,this.recent),this.category==="recent"&&this.recomputeVisible()}this.renderVisible()}revealPath(e){this.activePath=e;let t=this.nodeMap.get(e);if(!t)return;let i=t.parentPath;for(;i;)this.expanded.add(i),i=this.nodeMap.get(i)?.parentPath??null;let n=()=>this.rows.findIndex(o=>o.node.path===e),a=n();if(a<0){this.query="",this.searchInput.value="",this.category="all";for(let o of this.pillsRow.querySelectorAll("button"))o.setAttribute("aria-pressed",String(o.dataset.cat==="all"));this.recomputeVisible(),a=n()}else this.recomputeVisible(),a=n();if(a>=0){let o=Math.max(0,a*this.rowHeight-this.viewport.clientHeight/2+this.rowHeight/2);this.viewport.scrollTop=o}this.renderVisible()}rebuildTree(){this.nodeMap.clear();let e=new Set(aa);if(this.index?.types)for(let i of Object.keys(this.index.types))i.startsWith("/")&&e.add(i);for(let i of this.fallbackPaths)i.startsWith("/")&&e.add(i);let t=i=>{let n=this.nodeMap.get(i);if(n)return n;let a=this.index?.types[i],o=a?.kind??nt(i),s=i.lastIndexOf("/"),l=s>=0?i.slice(s+1):i,c=null;aa.includes(i)||(a?.parent&&a.parent.startsWith("/")&&a.parent!==i?c=a.parent:s>0&&(c=i.slice(0,s)));let d=(i+(a?.name?" "+a.name:"")+(a?.desc?" "+a.desc:"")).toLowerCase(),h={path:i,segment:l||i,kind:o,parentPath:c,meta:a,children:[],searchHaystack:d};return this.nodeMap.set(i,h),c&&t(c).children.push(h),h};for(let i of e)(i==="/turf"||i.startsWith("/turf/")||i==="/obj"||i.startsWith("/obj/")||i==="/mob"||i.startsWith("/mob/")||i==="/area"||i.startsWith("/area/"))&&t(i);for(let i of this.nodeMap.values())i.children.length>1&&i.children.sort((n,a)=>n.segment.localeCompare(a.segment));if(this.rootNodes=aa.map(i=>this.nodeMap.get(i)).filter(i=>!!i),this.nodeMap.size<120)for(let i of this.rootNodes){this.expanded.add(i.path);for(let n of i.children)this.expanded.add(n.path)}}recomputeVisible(){let e=[],t=this.query;if(this.category==="favorites"){let i=Array.from(this.favorites).map(n=>this.nodeMap.get(n)).filter(n=>!!n&&(!t||n.searchHaystack.includes(t))).sort((n,a)=>n.path.localeCompare(a.path));for(let n of i)e.push({node:n,depth:0,hasChildren:!1,expanded:!1,flatMode:!0})}else if(this.category==="recent")for(let i of this.recent){let n=this.nodeMap.get(i);n&&(t&&!n.searchHaystack.includes(t)||e.push({node:n,depth:0,hasChildren:!1,expanded:!1,flatMode:!0}))}else if(t){let i=t.split(/\s+/).filter(Boolean),n=[];for(let a of this.nodeMap.values()){if(this.category!=="all"&&a.kind!==this.category)continue;let o=!0;for(let c=0;c<i.length;c++)if(!a.searchHaystack.includes(i[c])){o=!1;break}if(!o)continue;let s=0,l=a.segment.toLowerCase();l===t?s+=100:l.startsWith(t)?s+=60:l.includes(t)&&(s+=30),a.meta?.name?.toLowerCase().includes(t)&&(s+=20),this.favorites.has(a.path)&&(s+=15),n.push({node:a,score:s})}n.sort((a,o)=>o.score-a.score||a.node.path.length-o.node.path.length||a.node.path.localeCompare(o.node.path));for(let a=0;a<n.length;a++)e.push({node:n[a].node,depth:0,hasChildren:!1,expanded:!1,flatMode:!0})}else{let i=this.category==="all"?this.rootNodes:this.rootNodes.filter(a=>a.kind===this.category),n=(a,o)=>{let s=a.children.length>0,l=this.expanded.has(a.path);if(e.push({node:a,depth:o,hasChildren:s,expanded:l,flatMode:!1}),s&&l)for(let c=0;c<a.children.length;c++)n(a.children[c],o+1)};for(let a of i)n(a,0)}this.rows=e,this.countLabel.textContent=String(e.length),this.spacer.style.height=`${e.length*this.rowHeight}px`}renderVisible(){let e=this.rows.length;if(e===0){this.content.style.transform="translateY(0px)",this.content.replaceChildren(u("div","wb-tree-empty muted",g("noMatchingTypes")));return}let t=this.viewport.clientHeight||420,i=this.viewport.scrollTop,n=Math.max(0,Math.floor(i/this.rowHeight)-Wl),a=Math.min(e,Math.ceil((i+t)/this.rowHeight)+Wl);this.content.style.transform=`translateY(${n*this.rowHeight}px)`;let o=document.createDocumentFragment();for(let s=n;s<a;s++){let l=this.rows[s],{node:c}=l,d=u("div","wb-tree-row");if(d.setAttribute("role","treeitem"),d.dataset.path=c.path,d.dataset.kind=c.kind,c.path===this.activePath&&d.classList.add("is-selected"),d.style.height=`${this.rowHeight}px`,d.style.paddingInlineStart=`${l.flatMode?6:l.depth*13+4}px`,d.title=c.meta?.name?`${c.meta.name}
${c.path}${c.meta.desc?`
`+c.meta.desc:""}`:c.path,d.draggable=!0,d.addEventListener("dragstart",v=>{v.dataTransfer?.setData("application/x-dmrun-prefab",JSON.stringify({path:c.path})),v.dataTransfer?.setData("text/plain",c.path)}),!l.flatMode){let v=u("button","wb-tree-twisty",l.hasChildren?this.look?this.look.mark(l.expanded?"open":"closed"):l.expanded?"▾":"▸":"");v.type="button",v.tabIndex=-1,l.hasChildren||(v.style.visibility="hidden"),v.onclick=L=>{L.stopPropagation(),this.expanded.has(c.path)?this.expanded.delete(c.path):this.expanded.add(c.path),this.recomputeVisible(),this.renderVisible()},d.append(v)}let h=u("canvas","wb-tree-thumb");h.width=24,h.height=24,h.dataset.thumbPath=c.path,this.drawThumb(h,c.path,c.meta);let f=u("div","wb-tree-label"),b=u("span","wb-tree-name",(l.flatMode,c.segment));if(f.append(b),l.flatMode){let v=u("span","wb-tree-sub mono",c.path);f.append(v)}else if(c.meta?.name&&c.meta.name.toLowerCase()!==c.segment.toLowerCase()){let v=u("span","wb-tree-sub",c.meta.name);f.append(v)}let x=this.favorites.has(c.path),k=u("button","wb-tree-act"+(x?" is-fav":""),this.look?.mark("star")??(x?"★":"☆"));k.type="button",k.tabIndex=-1,k.title=g("toggleFavorite"),k.onclick=v=>{v.stopPropagation(),this.toggleFavorite(c.path)};let T=u("button","wb-tree-act",this.look?.mark("pin")??"+");T.type="button",T.tabIndex=-1,T.title=g("pinHotbar"),T.onclick=v=>{v.stopPropagation(),this.callbacks.onPinToHotbar(c.path)},d.onclick=()=>{this.setActivePath(c.path,!0),this.callbacks.onSelect(c.path)},d.ondblclick=()=>{!l.flatMode&&l.hasChildren&&(this.expanded.has(c.path)?this.expanded.delete(c.path):this.expanded.add(c.path),this.recomputeVisible(),this.renderVisible())},d.append(h,f),this.look&&!l.flatMode&&l.hasChildren&&!l.expanded&&d.append(u("span","dk-count",this.countBelow(c))),d.append(k,T),o.append(d)}this.content.replaceChildren(o)}refreshVisibleThumbs(){let e=this.content.querySelectorAll("canvas[data-thumb-path]");for(let t of e){let i=t.dataset.thumbPath;i&&this.drawThumb(t,i,this.index?.types[i])}}drawThumb(e,t,i){let n=this.atlas.getTypeThumbnail(t);this.look?this.look.thumb(e,n):gn(e,n,t,i)}countBelow(e){let t=this.below.get(e);return t===void 0&&(t=e.children.reduce((i,n)=>i+1+this.countBelow(n),0),this.below.set(e,t)),t}};var Zp=[[9,"↖","NW (9)"],[1,"↑","N (1)"],[5,"↗","NE (5)"],[8,"←","W (8)"],null,[4,"→","E (4)"],[10,"↙","SW (10)"],[2,"↓","S (2)"],[6,"↘","SE (6)"]];function ql(r){let e=r.trim();return e.length>=2&&e.startsWith('"')&&e.endsWith('"')?e.slice(1,-1):e}function ir(r){let e=r.trim();return e==="null"?"null":e.startsWith('"')&&e.endsWith('"')?e:`"${e.replace(/\\/g,"\\\\").replace(/"/g,'\\"')}"`}function Ps(r){if(!r)return"#ffffff";let e=ql(r).trim();return/^#[0-9a-fA-F]{6}$/.test(e)?e.toLowerCase():/^#[0-9a-fA-F]{3}$/.test(e)?("#"+e[1]+e[1]+e[2]+e[2]+e[3]+e[3]).toLowerCase():/^#[0-9a-fA-F]{8}$/.test(e)?e.slice(0,7).toLowerCase():"#ffffff"}function oa(r,e){let t=[{name:"name",default:e?.name?ir(e.name):'""',declared_on:"/atom",val_type:"text"},{name:"desc",default:e?.desc?ir(e.desc):"null",declared_on:"/atom",val_type:"text"},{name:"icon",default:e?.icon?`'${e.icon}'`:"null",declared_on:"/atom",val_type:"resource"},{name:"icon_state",default:e?.icon_state?ir(e.icon_state):'""',declared_on:"/atom",val_type:"text"},{name:"dir",default:String(e?.dir??2),declared_on:"/atom",val_type:"dir"},{name:"color",default:e?.color?ir(e.color):"null",declared_on:"/atom",val_type:"color"},{name:"alpha",default:String(e?.alpha??255),declared_on:"/atom",val_type:"number"},{name:"layer",default:String(e?.layer??2),declared_on:"/atom",val_type:"number"},{name:"plane",default:String(e?.plane??0),declared_on:"/atom",val_type:"number"},{name:"pixel_x",default:String(e?.pixel_x??0),declared_on:"/atom",val_type:"number"},{name:"pixel_y",default:String(e?.pixel_y??0),declared_on:"/atom",val_type:"number"},{name:"density",default:e?.density?"1":"0",declared_on:"/atom",val_type:"bool"},{name:"opacity",default:e?.opacity?"1":"0",declared_on:"/atom",val_type:"bool"},{name:"invisibility",default:String(e?.invisibility??0),declared_on:"/atom",val_type:"number"}];return(r.includes("atmospherics")||e?.piping_layer!=null)&&t.push({name:"piping_layer",default:String(e?.piping_layer??2),declared_on:"/obj/machinery/atmospherics",val_type:"number"}),t}var vn=class{constructor(e,t,i){this.atlas=e;this.cb=t;this.signal=i;this.headerEl=u("div","wb-insp-head"),this.stackSection=u("div","wb-insp-stack"),this.varSection=u("div","wb-insp-vars"),this.root=u("div","wb-insp-panel",this.headerEl,this.stackSection,this.varSection),this.unwatchAtlas=this.atlas.watch(()=>{this.thumbRaf||(this.thumbRaf=requestAnimationFrame(()=>{this.thumbRaf=0,this.refreshThumbs()}))}),i.addEventListener("abort",()=>{cancelAnimationFrame(this.thumbRaf),this.unwatchAtlas()},{once:!0})}atlas;cb;signal;root;headerEl;stackSection;varSection;tile=null;selectedStackIdx=0;varFilter="";typeVarsCache=new Map;inflightVars=new Map;unwatchAtlas;thumbRaf=0;datalistSeq=0;clearTypeVarsCache(){this.typeVarsCache.clear(),this.inflightVars.clear()}setTile(e){let t=!this.tile||!e||this.tile.x!==e.x||this.tile.y!==e.y;this.tile=e?{x:e.x,y:e.y}:null,t&&(this.selectedStackIdx=0),this.render()}refresh(){this.render()}async ensureTypeVars(e){let t=this.typeVarsCache.get(e);if(t)return t;let i=this.inflightVars.get(e);if(i)return i;let n=this.cb.getIndex(),a=n?.types[e],o=(async()=>{if(!Z.demo)try{let l=await Z.request("atelier/project/types-vars",{method:"POST",body:{paths:[e],...n?.dme?{dme:n.dme}:{}},signal:this.signal}),c;if(l&&"vars"in l&&Array.isArray(l.vars)?c=l.vars:l&&"types"in l&&l.types&&l.types[e]?.vars&&(c=l.types[e].vars),c&&c.length>0)return this.typeVarsCache.set(e,c),c}catch{}let s=oa(e,a);return this.typeVarsCache.set(e,s),s})();this.inflightVars.set(e,o);try{return await o}finally{this.inflightVars.delete(e)}}getDefaultsMap(e){let t=this.typeVarsCache.get(e);if(!t)return;let i={};for(let n of t)i[n.name]=n.default;return i}render(){let e=this.cb.getDoc();if(!this.tile||!e.contains(this.tile.x,this.tile.y)){this.headerEl.replaceChildren(u("div","wb-insp-title",u("strong","",g("tileInspector"))),Oe(g("selectTileHint"))),this.stackSection.replaceChildren(),this.varSection.replaceChildren();return}let{x:t,y:i}=this.tile,n=e.getStack(t,i),a=n?.find(d=>d.kind==="area"),o=e.diffTiles.has(e.tileIndex(t,i)),s=a?u("span","wb-area-badge mono",a.path.split("/").slice(-2).join("/")):null;s&&a&&(s.title=a.path,s.style.borderColor=Un(a.path,.8),s.style.background=Un(a.path,.2));let l=u("button","wb-mini-btn",g("stamp"));l.type="button",l.title=g("stamp")+" (Shift+Alt+Click)",l.onclick=()=>this.cb.onCopyTileStamp(t,i);let c=u("button","wb-mini-btn",g("sanitizeTile"));if(c.type="button",c.title=g("sanitizeTileTip"),c.onclick=async()=>{if(!n)return;await Promise.all(n.map(h=>this.ensureTypeVars(h.path)));let d=e.sanitizeTile(t,i,h=>this.getDefaultsMap(h));d>0?(this.cb.onMutated(),N(g("sanitizedCount").replace("{n}",String(d)))):N(g("sanitizeNone"))},this.headerEl.replaceChildren(u("div","wb-insp-head-top",u("strong","",g("tileInspector")),Qt(`(${t}, ${i}, Z${e.z})`),o?u("span","wb-dirty-pill",g("editedBadge")):null),u("div","wb-insp-head-meta",s,l,c)),!n||n.length===0){this.stackSection.replaceChildren(Oe(g("hole"))),this.varSection.replaceChildren();return}this.selectedStackIdx>=n.length&&(this.selectedStackIdx=Math.max(0,n.length-1)),this.renderStackList(t,i,n),this.renderVarEditor(t,i,n,this.selectedStackIdx)}renderStackList(e,t,i){let n=this.cb.getDoc(),a=this.cb.getFilter(),o=this.cb.getIndex(),s=u("button","wb-mini-btn primary-ghost","+ "+g("addAtom"));s.type="button",s.title=g("addAtomTip"),s.onclick=()=>{let h=this.cb.getActiveBrush();if(n.addStackItem(e,t,h)){let f=n.getStack(e,t);if(f){let b=f.findIndex(x=>x.path===h.path);b>=0&&(this.selectedStackIdx=b)}this.cb.onMutated()}};let l=te("","text");l.className="wb-insp-add-input mono",l.placeholder="/obj/...",l.spellcheck=!1,l.onkeydown=h=>{if(h.key==="Enter"){let f=l.value.trim();f.startsWith("/")&&n.addStackItem(e,t,B(f))&&(l.value="",this.cb.onMutated())}};let c=u("div","wb-stack-list"),d=[];for(let h=i.length-1;h>=0;h--)i[h].kind!=="turf"&&i[h].kind!=="area"&&d.push(h);for(let h=0;h<i.length;h++)i[h].kind==="turf"&&d.push(h);for(let h=0;h<i.length;h++)i[h].kind==="area"&&d.push(h);for(let h of d){let f=i[h],b=o?.types[f.path],x=mt(f,a,b),k=We(f,a,b),T=h===this.selectedStackIdx,v=u("div","wb-stack-item"+(T?" is-selected":"")+(x?"":" is-hidden"));v.dataset.kind=f.kind;let L=u("canvas","wb-stack-thumb");L.width=24,L.height=24,L.dataset.stackIdx=String(h);let _=this.atlas.resolveVisual(f),y=_?this.atlas.getSprite(_):this.atlas.getTypeThumbnail(f.path);gn(L,y,f.path,b);let w=f.path.slice(f.path.lastIndexOf("/")+1)||f.path,E=f.vars.length,M=u("div","wb-stack-info",u("div","wb-stack-name",u("span","wb-kind-tag",f.kind.slice(0,1).toUpperCase()),u("span","",b?.name||w),E>0?u("span","wb-var-count mono",`${E}v`):null,x?null:u("span","wb-vis-tag",g("hiddenTag")),k?u("span","wb-vis-tag","🔒"):null),u("div","wb-stack-path mono",f.path));M.title=f.path;let C=u("div","wb-stack-acts"),A=u("button","wb-icon-mini","◎");A.type="button",A.title=g("pickAsBrush"),A.onclick=ae=>{ae.stopPropagation(),this.cb.onPickPrefab(f)};let $=u("button","wb-icon-mini","↑");$.type="button",$.title=g("moveUp"),$.disabled=h>=i.length-1||f.kind==="turf"||f.kind==="area",$.onclick=ae=>{ae.stopPropagation(),n.reorderStack(e,t,h,h+1)&&(this.selectedStackIdx=h+1,this.cb.onMutated())};let z=u("button","wb-icon-mini","↓");z.type="button",z.title=g("moveDown"),z.disabled=h<=0||f.kind==="turf"||f.kind==="area",z.onclick=ae=>{ae.stopPropagation(),n.reorderStack(e,t,h,h-1)&&(this.selectedStackIdx=h-1,this.cb.onMutated())};let O=u("button","wb-icon-mini","⧉");O.type="button",O.title=g("duplicateAtom"),O.disabled=f.kind==="turf"||f.kind==="area",O.onclick=ae=>{ae.stopPropagation(),n.duplicateStackItem(e,t,h)&&(this.selectedStackIdx=h+1,this.cb.onMutated())};let j=u("button","wb-icon-mini danger","×");j.type="button",j.title=g("remove"),j.disabled=f.kind==="turf"&&i.filter(ae=>ae.kind==="turf").length<=1||f.kind==="area"&&i.filter(ae=>ae.kind==="area").length<=1,j.onclick=ae=>{ae.stopPropagation(),n.deleteStackItem(e,t,h)&&(this.selectedStackIdx=Math.max(0,Math.min(this.selectedStackIdx,i.length-2)),this.cb.onMutated())},C.append(A,$,z,O,j),v.append(L,M,C),v.onclick=()=>{this.selectedStackIdx=h,this.render()},c.append(v)}this.stackSection.replaceChildren(u("div","wb-section-bar",u("h3","",`${g("tileStack")} (${i.length})`),s),c,u("div","wb-insp-quick-add",l))}renderVarEditor(e,t,i,n){let a=this.cb.getDoc(),o=i[n];if(!o){this.varSection.replaceChildren();return}let l=this.cb.getIndex()?.types[o.path],c=this.typeVarsCache.get(o.path);if(!c){let z=o.path;this.ensureTypeVars(z).then(()=>{if(this.signal.aborted)return;let O=this.tile?a.getStack(this.tile.x,this.tile.y):null;O?.[this.selectedStackIdx]?.path===z&&this.renderVarEditor(this.tile.x,this.tile.y,O,this.selectedStackIdx)})}let d=c??oa(o.path,l),h=new Map;for(let z of d)h.set(z.name,z);let f=new Map;for(let z of o.vars)f.set(z.key,z.value);let b=te(this.varFilter,"search");b.className="wb-var-filter",b.placeholder=g("filterVars"),b.oninput=()=>{this.varFilter=b.value,w()};let x=u("button","wb-mini-btn",g("sanitizePrefab"));x.type="button",x.disabled=o.vars.length===0,x.onclick=()=>{let z={};for(let j of d)z[j.name]=j.default;let O=a.sanitizePrefab(e,t,n,z);O>0?(this.cb.onMutated(),N(g("sanitizedCount").replace("{n}",String(O)))):N(g("sanitizeNone"))};let k=u("div","wb-var-rows"),T=(z,O)=>{a.mutateVar(e,t,n,z,O)&&this.cb.onMutated()},v=f.get("icon"),L=v?v.trim().replace(/^['"]|['"]$/g,""):l?.icon??void 0,_=L?this.atlas.getSheetStates(L):void 0,y=(z,O,j)=>{let ae=O!==void 0,Q=O??j?.default??"",J=u("div","wb-var-row"+(ae?" is-edited":"")),pe=u("button","wb-var-reset","↺");pe.type="button",pe.title=g("resetDefault"),pe.hidden=!ae,pe.onclick=()=>T(z,null);let Ie=u("div","wb-var-head",u("span","wb-var-name mono",z),j?u("span","wb-var-def mono",`= ${j.default}`):null,pe);j?.declared_on&&(Ie.title=`${z} (${j.val_type}) · ${j.declared_on}`);let he=u("div","wb-var-ctrl");if(z==="dir"||j?.val_type==="dir"){let ie=Number(Q.trim()),ee=u("div","wb-compass");for(let fe of Zp){if(!fe){ee.append(u("span","wb-compass-mid mono",Number.isFinite(ie)?String(ie):"·"));continue}let[F,se,ue]=fe,ke=u("button","wb-compass-btn"+(ie===F?" is-active":""),se);ke.type="button",ke.title=ue,ke.onclick=()=>T(z,String(F)),ee.append(ke)}he.append(ee)}else if(z==="color"||j?.val_type==="color"){let ie=te(Ps(Q),"color");ie.className="wb-color-swatch";let ee=te(Q,"text");ee.className="mono",ie.oninput=()=>{ee.value=`"${ie.value}"`},ie.onchange=()=>T(z,`"${ie.value}"`),ee.onchange=()=>{let fe=ee.value.trim();T(z,fe===""?null:fe)},he.append(u("div","wb-color-row",ie,ee))}else if(z==="piping_layer"){let ie=Number(Q.trim()),ee=u("div","wb-pipe-pills");for(let fe of[1,2,3,4,5]){let F=u("button","wb-pipe-pill"+(ie===fe?" is-active":""),`L${fe}`);F.type="button",F.onclick=()=>T(z,String(fe)),ee.append(F)}he.append(ee)}else if(z==="alpha"){let ie=Math.max(0,Math.min(255,Number(Q.trim())||255)),ee=te(String(ie),"range");ee.min="0",ee.max="255";let fe=te(String(ie),"number");fe.min="0",fe.max="255",fe.className="mono wb-alpha-num",ee.oninput=()=>{fe.value=ee.value},ee.onchange=()=>T(z,ee.value),fe.onchange=()=>{let F=Math.max(0,Math.min(255,Math.round(Number(fe.value)||0)));T(z,String(F))},he.append(u("div","wb-alpha-row",ee,fe))}else if(z==="icon_state"){let ie=`wb-icon-states-${++this.datalistSeq}`,ee=te(ql(Q),"text");if(ee.className="mono",ee.spellcheck=!1,_&&_.length>0){let fe=u("datalist");fe.id=ie;for(let F of _.slice(0,300))fe.append(new Option(F,F));ee.setAttribute("list",ie),he.append(fe)}ee.onchange=()=>{let fe=ee.value.trim();fe?T(z,ir(fe)):T(z,'""')},he.append(ee)}else if(j?.val_type==="bool"){let ie=Q.trim()==="1"||Q.trim().toLowerCase()==="true",ee=u("button","wb-pipe-pill"+(ie?"":" is-active"),"0 (FALSE)"),fe=u("button","wb-pipe-pill"+(ie?" is-active":""),"1 (TRUE)");ee.type=fe.type="button",ee.onclick=()=>T(z,"0"),fe.onclick=()=>T(z,"1"),he.append(u("div","wb-pipe-pills",ee,fe))}else{let ie=te(Q,"text");ie.className="mono",ie.spellcheck=!1,ie.onchange=()=>{let ee=ie.value.trim();T(z,ee===""?null:ee)},he.append(ie)}return J.append(Ie,he),J},w=()=>{let z=this.varFilter.trim().toLowerCase(),O=document.createDocumentFragment(),ae=Array.from(f.keys()).filter(J=>!z||J.toLowerCase().includes(z));if(ae.length>0){O.append(u("div","wb-var-group-title",`${g("editedVars")} (${ae.length})`));for(let J of ae)O.append(y(J,f.get(J),h.get(J)))}let Q=d.filter(J=>!f.has(J.name)&&(!z||J.name.toLowerCase().includes(z)||J.default.toLowerCase().includes(z)));if(Q.length>0){O.append(u("div","wb-var-group-title",`${g("inheritedVars")} (${Q.length})`));let J=Q.slice(0,120);for(let pe of J)O.append(y(pe.name,void 0,pe));Q.length>J.length&&O.append(Oe(g("moreVarsHint").replace("{n}",String(Q.length-J.length))))}!ae.length&&!Q.length&&O.append(Oe(g("noMatchingVars"))),k.replaceChildren(O)};w();let E=te("","text");E.placeholder=g("varKey"),E.className="mono",E.spellcheck=!1;let M=te("","text");M.placeholder=g("varValue"),M.className="mono",M.spellcheck=!1;let C=u("button","wb-mini-btn","+");C.type="button",C.title=g("addCustomVar");let A=()=>{let z=E.value.trim(),O=M.value.trim();if(!/^[A-Za-z_]\w*$/.test(z)){N(g("invalidVarName"),!0);return}T(z,O||"null"),E.value="",M.value=""};C.onclick=A,M.onkeydown=z=>{z.key==="Enter"&&A()};let $=u("div","wb-var-target mono",o.path);$.title=o.path,this.varSection.replaceChildren(u("div","wb-section-bar",u("h3","",g("varEditor")),x),$,b,k,u("div","wb-var-add-row",E,M,C))}refreshThumbs(){if(!this.tile)return;let t=this.cb.getDoc().getStack(this.tile.x,this.tile.y);if(!t)return;let i=this.cb.getIndex(),n=this.stackSection.querySelectorAll("canvas[data-stack-idx]");for(let a of n){let o=Number(a.dataset.stackIdx),s=t[o];if(!s)continue;let l=this.atlas.resolveVisual(s),c=l?this.atlas.getSprite(l):this.atlas.getTypeThumbnail(s.path);gn(a,c,s.path,i?.types[s.path])}}};var Jl="button, input, select, textarea, a, [role='button'], [data-no-drag]",Ye=6;function Wp(r){try{let e=localStorage.getItem(r);if(!e)return null;let t=JSON.parse(e);return!t||typeof t!="object"?null:t}catch{return null}}function la(){let r=un.services.svg,e=r("svg",{viewBox:"0 0 10 14",width:"10",height:"14",fill:"currentColor","aria-hidden":"true"},r("circle",{cx:"3",cy:"3",r:"1.15"}),r("circle",{cx:"7",cy:"3",r:"1.15"}),r("circle",{cx:"3",cy:"7",r:"1.15"}),r("circle",{cx:"7",cy:"7",r:"1.15"}),r("circle",{cx:"3",cy:"11",r:"1.15"}),r("circle",{cx:"7",cy:"11",r:"1.15"}));return u("span","wb-drag-grip",e)}function _s(r,e,t,i,n,a){e.classList.add("wb-drag-handle");let o=!1,s=0,l=0,c=Wp(i),d=!1,h=!1,f=-1,b=0,x=0,k=0,T=0,v=(A,$)=>{let z=t.clientWidth,O=t.clientHeight,j=r.offsetWidth,ae=r.offsetHeight;if(z<=0||O<=0||j<=0||ae<=0)return!1;let Q=Math.max(Ye,z-j-Ye),J=Math.max(Ye,O-ae-Ye);return s=Math.max(Ye,Math.min(Q,Math.round(A))),l=Math.max(Ye,Math.min(J,Math.round($))),r.style.left=`${s}px`,r.style.top=`${l}px`,r.style.right="auto",r.style.bottom="auto",r.style.transform="none",r.classList.add("is-custom-pos"),o=!0,!0},L=()=>{let A=t.clientWidth,$=t.clientHeight,z=r.offsetWidth,O=r.offsetHeight,j=Math.max(Ye,A-z-Ye),ae=Math.max(Ye,$-O-Ye),Q=j>Ye?(s-Ye)/(j-Ye):0,J=ae>Ye?(l-Ye)/(ae-Ye):0,pe={leftRatio:Number(Math.max(0,Math.min(1,Q)).toFixed(4)),topRatio:Number(Math.max(0,Math.min(1,J)).toFixed(4)),x:s,y:l};try{localStorage.setItem(i,JSON.stringify(pe))}catch{}},_=()=>{if(!c)return;let A=t.clientWidth,$=t.clientHeight,z=r.offsetWidth,O=r.offsetHeight;if(A<=0||$<=0||z<=0||O<=0)return;let j=Math.max(Ye,A-z-Ye),ae=Math.max(Ye,$-O-Ye),Q=null,J=null;if(typeof c.leftRatio=="number"&&Number.isFinite(c.leftRatio)){let pe=Math.max(0,Math.min(1,c.leftRatio));Q=Ye+pe*Math.max(0,j-Ye)}else typeof c.x=="number"&&Number.isFinite(c.x)&&(Q=c.x);if(typeof c.topRatio=="number"&&Number.isFinite(c.topRatio)){let pe=Math.max(0,Math.min(1,c.topRatio));J=Ye+pe*Math.max(0,ae-Ye)}else typeof c.y=="number"&&Number.isFinite(c.y)&&(J=c.y);if(Q===null||J===null){c=null;return}v(Q,J)&&(c=null)},y=()=>{if(c){_();return}o&&v(s,l)},w=()=>{o=!1,c=null,r.style.left="",r.style.top="",r.style.right="",r.style.bottom="",r.style.transform="",r.classList.remove("is-custom-pos","is-dragging"),e.classList.remove("is-dragging");try{localStorage.removeItem(i)}catch{}a?.()};e.addEventListener("pointerdown",A=>{if(A.button!==0||A.target?.closest(Jl))return;let z=t.getBoundingClientRect(),O=r.getBoundingClientRect();if(!(z.width<=0||z.height<=0)){d=!0,h=!1,f=A.pointerId,b=A.clientX,x=A.clientY,k=O.left-z.left,T=O.top-z.top;try{e.setPointerCapture(A.pointerId)}catch{}e.classList.add("is-dragging"),r.classList.add("is-dragging"),A.preventDefault()}},{signal:n}),e.addEventListener("pointermove",A=>{if(!d||A.pointerId!==f)return;let $=A.clientX-b,z=A.clientY-x;!h&&Math.hypot($,z)<2||(h=!0,c=null,v(k+$,T+z))},{signal:n});let E=A=>{if(!d||A.pointerId!==f)return;let $=h;if(d=!1,h=!1,f=-1,e.classList.remove("is-dragging"),r.classList.remove("is-dragging"),e.hasPointerCapture?.(A.pointerId))try{e.releasePointerCapture(A.pointerId)}catch{}$&&L()};e.addEventListener("pointerup",E,{signal:n}),e.addEventListener("pointercancel",E,{signal:n}),e.addEventListener("dblclick",A=>{A.target?.closest(Jl)||(A.preventDefault(),w())},{signal:n});let M=new ResizeObserver(()=>y());M.observe(t),M.observe(r),window.addEventListener("resize",y,{signal:n});let C=requestAnimationFrame(()=>y());return n.addEventListener("abort",()=>{cancelAnimationFrame(C),M.disconnect()},{once:!0}),{reset:w,clamp:y}}var Ql="dmrun.world2.hotbar.v1",tn=9,ec={1:"↑",2:"↓",4:"→",8:"←",5:"↗",6:"↘",9:"↖",10:"↙"},Gp=[{id:"common",nameKey:"hbCommon",items:[{label:"Floor",candidates:["/turf/open/floor/iron","/turf/open/floor/plasteel","/turf/simulated/floor/plasteel"],fallbackPattern:/\/turf\/.*floor/},{label:"Plating",candidates:["/turf/open/floor/plating","/turf/simulated/floor/plating"],fallbackPattern:/\/turf\/.*plating/},{label:"Wall",candidates:["/turf/closed/wall","/turf/simulated/wall"],fallbackPattern:/\/turf\/.*wall$/},{label:"R-Wall",candidates:["/turf/closed/wall/r_wall","/turf/simulated/wall/r_wall"],fallbackPattern:/\/turf\/.*r_wall/},{label:"Space",candidates:["/turf/open/space","/turf/space"],fallbackPattern:/\/turf\/.*space/},{label:"Airlock",candidates:["/obj/machinery/door/airlock","/obj/machinery/door/airlock/public"],fallbackPattern:/\/obj\/machinery\/door\/airlock/},{label:"Light",candidates:["/obj/machinery/light","/obj/machinery/light/small"],fallbackPattern:/\/obj\/machinery\/light/},{label:"Table",candidates:["/obj/structure/table","/obj/structure/table/reinforced"],fallbackPattern:/\/obj\/structure\/table/},{label:"Chair",candidates:["/obj/structure/chair","/obj/structure/chair/office"],fallbackPattern:/\/obj\/structure\/chair/}]},{id:"structure",nameKey:"hbStructure",items:[{label:"Wall",candidates:["/turf/closed/wall","/turf/simulated/wall"],fallbackPattern:/\/turf\/.*wall$/},{label:"R-Wall",candidates:["/turf/closed/wall/r_wall","/turf/simulated/wall/r_wall"],fallbackPattern:/\/turf\/.*r_wall/},{label:"Window",candidates:["/obj/structure/window/reinforced/fulltile","/obj/structure/window/fulltile","/obj/structure/window"],fallbackPattern:/\/obj\/structure\/window/},{label:"Grille",candidates:["/obj/structure/grille"],fallbackPattern:/\/obj\/structure\/grille/},{label:"Airlock",candidates:["/obj/machinery/door/airlock"],fallbackPattern:/\/obj\/machinery\/door\/airlock$/},{label:"GlassDoor",candidates:["/obj/machinery/door/airlock/public/glass","/obj/machinery/door/airlock/glass"],fallbackPattern:/\/obj\/machinery\/door\/airlock.*glass/},{label:"Firelock",candidates:["/obj/machinery/door/firedoor"],fallbackPattern:/\/obj\/machinery\/door\/firedoor/},{label:"ExtLock",candidates:["/obj/machinery/door/airlock/external"],fallbackPattern:/\/obj\/machinery\/door\/airlock\/external/},{label:"Lattice",candidates:["/obj/structure/lattice","/obj/structure/lattice/catwalk"],fallbackPattern:/\/obj\/structure\/lattice/}]},{id:"atmos",nameKey:"hbAtmos",items:[{label:"Supply",candidates:["/obj/machinery/atmospherics/pipe/smart/manifold4w/supply/hidden/layer4","/obj/machinery/atmospherics/pipe/simple/supply/hidden"],fallbackPattern:/\/obj\/machinery\/atmospherics\/pipe.*supply/},{label:"Scrub",candidates:["/obj/machinery/atmospherics/pipe/smart/manifold4w/scrubbers/hidden/layer2","/obj/machinery/atmospherics/pipe/simple/scrubbers/hidden"],fallbackPattern:/\/obj\/machinery\/atmospherics\/pipe.*scrub/},{label:"Pipe",candidates:["/obj/machinery/atmospherics/pipe/smart/manifold4w/general/visible","/obj/machinery/atmospherics/pipe/simple/general/visible"],fallbackPattern:/\/obj\/machinery\/atmospherics\/pipe/},{label:"Vent",candidates:["/obj/machinery/atmospherics/components/unary/vent_pump/on/layer4","/obj/machinery/atmospherics/unary/vent_pump/on"],fallbackPattern:/vent_pump/},{label:"Scrubber",candidates:["/obj/machinery/atmospherics/components/unary/vent_scrubber/on/layer2","/obj/machinery/atmospherics/unary/vent_scrubber/on"],fallbackPattern:/vent_scrubber/},{label:"AirAlarm",candidates:["/obj/machinery/airalarm/directional/north","/obj/machinery/airalarm"],fallbackPattern:/airalarm/},{label:"Disposal",candidates:["/obj/structure/disposalpipe/segment"],fallbackPattern:/\/obj\/structure\/disposalpipe\/segment/},{label:"Trunk",candidates:["/obj/structure/disposalpipe/trunk"],fallbackPattern:/\/obj\/structure\/disposalpipe\/trunk/},{label:"Bin",candidates:["/obj/machinery/disposal/bin","/obj/machinery/disposal"],fallbackPattern:/\/obj\/machinery\/disposal/}]},{id:"power",nameKey:"hbPower",items:[{label:"Cable",candidates:["/obj/structure/cable","/obj/structure/cable/yellow"],fallbackPattern:/\/obj\/structure\/cable/},{label:"APC",candidates:["/obj/machinery/power/apc/auto_name/directional/north","/obj/machinery/power/apc"],fallbackPattern:/\/obj\/machinery\/power\/apc/},{label:"Terminal",candidates:["/obj/machinery/power/terminal"],fallbackPattern:/\/obj\/machinery\/power\/terminal/},{label:"SMES",candidates:["/obj/machinery/power/smes/engineering","/obj/machinery/power/smes"],fallbackPattern:/\/obj\/machinery\/power\/smes/},{label:"Light",candidates:["/obj/machinery/light"],fallbackPattern:/\/obj\/machinery\/light/},{label:"FireAlarm",candidates:["/obj/machinery/firealarm/directional/north","/obj/machinery/firealarm"],fallbackPattern:/firealarm/},{label:"Console",candidates:["/obj/machinery/computer/communications","/obj/machinery/computer"],fallbackPattern:/\/obj\/machinery\/computer/},{label:"Closet",candidates:["/obj/structure/closet","/obj/structure/closet/crate"],fallbackPattern:/\/obj\/structure\/closet/},{label:"Area",candidates:["/area/station/hallway/primary","/area/station/maintenance/department","/area/space"],fallbackPattern:/\/area\/station/}]}];function tc(r){let e=r.slice(r.lastIndexOf("/")+1)||r;return e.length>10?e.slice(0,9)+"…":e}function Xp(r,e,t){for(let i of r)if(e.has(i))return i;if(t&&e.size>0){for(let i of e)if(t.test(i))return i}return r[0]}var ca=class{constructor(e,t,i,n){this.atlas=e;this.cb=t;this.look=n;this.pageTabsEl=u("div","wb-hb-pages"),this.slotsEl=u("div","wb-hb-slots");let a=u("button","wb-hb-nav","‹");a.type="button",a.title=g("prevPage")+" ([)",a.onclick=()=>this.stepPage(-1);let o=u("button","wb-hb-nav","›");o.type="button",o.title=g("nextPage")+" (])",o.onclick=()=>this.stepPage(1);let s=u("button","wb-hb-store",g("storeSlot"));s.type="button",s.title=g("storeSlotTip"),s.onclick=()=>this.storeCurrentBrush();let l=u("button","wb-hb-nav","+");l.type="button",l.title=g("newHotbarPage"),l.onclick=()=>this.addCustomPage();let c=la();c.title=g("dragPanelTip");let d=u("div","wb-hb-head",c,a,this.pageTabsEl,o,l,s);d.title=g("dragPanelTip"),this.headEl=d,this.root=u("div","wb-hotbar",d,this.slotsEl),this.loadPages(),this.render(),this.unwatchAtlas=this.atlas.watch(()=>{this.thumbRaf||(this.thumbRaf=requestAnimationFrame(()=>{this.thumbRaf=0,this.refreshThumbs()}))}),i.addEventListener("abort",()=>{cancelAnimationFrame(this.thumbRaf),this.unwatchAtlas()},{once:!0})}atlas;cb;look;root;headEl;pageTabsEl;slotsEl;pages=[];activePageIdx=0;activeSlotIdx=-1;draggingSlotIdx=null;unwatchAtlas;thumbRaf=0;userCustomized=!1;buildDefaultPages(e){return Gp.map(t=>({id:t.id,name:g(t.nameKey),builtin:!0,slots:t.items.slice(0,tn).map(i=>{let n=Xp(i.candidates,e,i.fallbackPattern);return{kind:"prefab",prefab:B(n),label:i.label}})}))}loadPages(){try{let e=localStorage.getItem(Ql);if(e){let t=JSON.parse(e);if(Array.isArray(t)&&t.length>0){this.pages=t.map(i=>({id:String(i.id||Math.random()),name:String(i.name||"Page"),builtin:!!i.builtin,slots:Array.from({length:tn},(n,a)=>i.slots?.[a]??null)})),this.userCustomized=!0;return}}}catch{}this.pages=this.buildDefaultPages(new Set)}savePages(){this.userCustomized=!0;try{localStorage.setItem(Ql,JSON.stringify(this.pages))}catch{}}syncAvailablePaths(e){this.userCustomized||e.size===0||(this.pages=this.buildDefaultPages(e),this.render())}stepPage(e){this.pages.length!==0&&(this.activePageIdx=(this.activePageIdx+e+this.pages.length)%this.pages.length,this.activeSlotIdx=-1,this.render())}selectSlot(e){let t=this.pages[this.activePageIdx];if(!t||e<0||e>=tn)return;let i=t.slots[e];if(!i){t.slots[e]=this.cloneSlot(this.cb.captureCurrent()),this.activeSlotIdx=e,this.savePages(),this.render(),N(g("slotSaved").replace("{n}",String(e+1)));return}this.activeSlotIdx=e,this.cb.onActivateSlot(this.cloneSlot(i)),this.render()}pinPath(e){let t=this.pages[this.activePageIdx];if(!t)return;let i={kind:"prefab",prefab:B(e),label:tc(e)},n=t.slots.findIndex(o=>o===null),a=n>=0?n:this.activeSlotIdx>=0?this.activeSlotIdx:tn-1;t.slots[a]=i,this.activeSlotIdx=a,this.savePages(),this.render(),N(g("slotSaved").replace("{n}",String(a+1)))}storeCurrentBrush(){let e=this.pages[this.activePageIdx];if(!e)return;let t=this.cloneSlot(this.cb.captureCurrent()),i=e.slots.findIndex(a=>a===null),n=i>=0?i:this.activeSlotIdx>=0?this.activeSlotIdx:0;e.slots[n]=t,this.activeSlotIdx=n,this.savePages(),this.render(),N(g("slotSaved").replace("{n}",String(n+1)))}pageList(){return this.pages.map((e,t)=>({name:e.name,active:t===this.activePageIdx,builtin:!!e.builtin}))}showPage(e){this.activePageIdx=e,this.activeSlotIdx=-1,this.render()}removePage(e){this.pages.length<=1||(this.pages.splice(e,1),this.activePageIdx=Math.max(0,Math.min(this.activePageIdx,this.pages.length-1)),this.savePages(),this.render())}addCustomPage(){let e=this.pages.length+1,t={id:`custom-${Date.now()}`,name:`${g("customPage")} ${e}`,builtin:!1,slots:new Array(tn).fill(null)};this.pages.push(t),this.activePageIdx=this.pages.length-1,this.activeSlotIdx=-1,this.savePages(),this.render()}cloneSlot(e){return e.kind==="prefab"?{kind:"prefab",prefab:le(e.prefab),label:e.label}:{kind:"stamp",stack:Lt(e.stack)??[],label:e.label}}render(){this.pageTabsEl.replaceChildren(...this.pages.map((n,a)=>{let o=u("button","wb-hb-tab"+(a===this.activePageIdx?" is-active":""),n.name);return o.type="button",o.onclick=()=>this.showPage(a),n.builtin||(o.oncontextmenu=s=>{s.preventDefault(),this.removePage(a)},o.title=g("rightClickRemovePage")),o}));let e=this.pages[this.activePageIdx],t=this.cb.getIndex(),i=document.createDocumentFragment();for(let n=0;n<tn;n++){let a=e?.slots[n]??null,o=u("button","wb-hb-slot"+(n===this.activeSlotIdx?" is-active":"")+(a?"":" is-empty"));o.type="button",o.dataset.slot=String(n),o.draggable=!!a;let s=u("span","wb-hb-key mono",String(n+1));if(a){let l=u("canvas","wb-hb-thumb");l.width=28,l.height=28,l.dataset.hbSlot=String(n),this.paintSlotThumb(l,a,t);let c=u("span","wb-hb-label",a.label),d=null;if(a.kind==="prefab"){let h=ot(a.prefab,"dir");h&&ec[h]&&(d=u("span","wb-hb-dir",ec[h])),o.title=`${a.prefab.path} (${g("rightClickClear")})`}else d=u("span","wb-hb-dir","⧉"),o.title=`${a.label} · ${a.stack.length} atoms (${g("rightClickClear")})`;o.append(s),d&&o.append(d),o.append(l,c)}else o.title=g("emptySlotTip"),o.append(s,u("span","wb-hb-plus","+"));o.onclick=()=>this.selectSlot(n),o.oncontextmenu=l=>{l.preventDefault(),e&&e.slots[n]&&(e.slots[n]=null,this.activeSlotIdx===n&&(this.activeSlotIdx=-1),this.savePages(),this.render())},a&&(o.ondragstart=l=>{this.draggingSlotIdx=n,o.classList.add("is-dragging"),l.dataTransfer&&(l.dataTransfer.effectAllowed="copyMove",l.dataTransfer.setData("application/x-dmrun-hotbar-slot",String(n)),a.kind==="prefab"&&(l.dataTransfer.setData("application/x-dmrun-prefab",JSON.stringify({path:a.prefab.path})),l.dataTransfer.setData("text/plain",a.prefab.path)))},o.ondragend=()=>{this.draggingSlotIdx=null,o.classList.remove("is-dragging");for(let l of this.slotsEl.querySelectorAll(".is-drop"))l.classList.remove("is-drop")}),o.ondragover=l=>{if(l.preventDefault(),l.dataTransfer){let c=this.draggingSlotIdx!==null||Array.from(l.dataTransfer.types??[]).includes("application/x-dmrun-hotbar-slot");l.dataTransfer.dropEffect=c?"move":"copy"}this.draggingSlotIdx!==n&&o.classList.add("is-drop")},o.ondragleave=()=>o.classList.remove("is-drop"),o.ondrop=l=>{if(l.preventDefault(),o.classList.remove("is-drop"),!e)return;let c=l.dataTransfer?.getData("application/x-dmrun-hotbar-slot");if(c!==void 0&&c!==""||this.draggingSlotIdx!==null){let f=c!==void 0&&c!==""?Number(c):this.draggingSlotIdx;if(this.draggingSlotIdx=null,Number.isInteger(f)&&f>=0&&f<tn&&f!==n){let b=e.slots[f];e.slots[f]=e.slots[n],e.slots[n]=b,this.activeSlotIdx===f?this.activeSlotIdx=n:this.activeSlotIdx===n&&(this.activeSlotIdx=f),this.savePages(),this.render()}return}let h=l.dataTransfer?.getData("application/x-dmrun-prefab");if(h)try{let f=JSON.parse(h);f.path&&f.path.startsWith("/")&&(e.slots[n]={kind:"prefab",prefab:B(f.path),label:tc(f.path)},this.activeSlotIdx=n,this.savePages(),this.render())}catch{}},i.append(o)}this.slotsEl.replaceChildren(i)}paintSlotThumb(e,t,i){let n=t.kind==="prefab"?t.prefab:t.stack.find(s=>s.kind==="obj"||s.kind==="mob")??t.stack.find(s=>s.kind==="turf")??t.stack[0];if(!n)return;let a=this.atlas.resolveVisual(n),o=a?this.atlas.getSprite(a):this.atlas.getTypeThumbnail(n.path);this.look?this.look.thumb(e,o):gn(e,o,n.path,i?.types[n.path])}refreshThumbs(){let e=this.pages[this.activePageIdx];if(!e)return;let t=this.cb.getIndex(),i=this.slotsEl.querySelectorAll("canvas[data-hb-slot]");for(let n of i){let a=Number(n.dataset.hbSlot),o=e.slots[a];o&&this.paintSlotThumb(n,o,t)}}};var da=100;function Up(r,e,t){return e?t==="exact"?r===e:t==="subtype"?r===e||r.startsWith(e+"/"):r.toLowerCase().includes(e.toLowerCase()):!0}function Yp(r,e,t){if(!e&&!t)return!0;let i=e.toLowerCase(),n=t.toLowerCase();for(let a of r.vars){let o=!i||a.key.toLowerCase()===i,s=!n||a.value.toLowerCase().includes(n);if(o&&s)return!0}return!1}function Kp(r,e,t=5e4){let i=e.pathQuery.trim(),n=e.varKey.trim(),a=e.varValue.trim();if(!i&&!n&&!a)return{hits:[],truncated:!1};let o=e.allLoadedZ?r.getLoadedZLevels():[r.z],s=[],l=!1;for(let c of o)for(let d=1;d<=r.height;d++)for(let h=1;h<=r.width;h++){let f=r.getStack(h,d,c);if(f)for(let b=0;b<f.length;b++){let x=f[b];if(Up(x.path,i,e.matchMode)&&Yp(x,n,a)){if(s.length>=t)return l=!0,{hits:s,truncated:l};s.push({x:h,y:d,z:c,stackIdx:b,prefab:x})}}}return{hits:s,truncated:l}}var ua=class{constructor(e,t){this.cb=e;this.pathInput=te("","search"),this.pathInput.className="mono",this.pathInput.placeholder="/obj/machinery/door/airlock",this.pathInput.spellcheck=!1,this.modeSelect=Bt([["contains",g("matchContains")],["subtype",g("matchSubtype")],["exact",g("matchExact")]],"contains"),this.varKeyInput=te("","text"),this.varKeyInput.className="mono",this.varKeyInput.placeholder=g("varKeyOptional"),this.varKeyInput.spellcheck=!1,this.varValInput=te("","text"),this.varValInput.className="mono",this.varValInput.placeholder=g("varValOptional"),this.varValInput.spellcheck=!1,this.allZCheck=te("","checkbox");let i=u("label","check wb-srch-check",this.allZCheck,g("searchAllZ")),n=u("button","primary wb-mini-btn",g("searchRun"));n.type="button",n.onclick=()=>this.runSearch();let a=u("button","wb-mini-btn",g("clearHighlight"));a.type="button",a.onclick=()=>this.clearHighlights();let o=u("button","wb-icon-mini","×");o.type="button",o.title="Esc",o.onclick=()=>this.close(),this.replaceModeSelect=Bt([["path",g("replacePath")],["set_var",g("replaceSetVar")],["del_var",g("replaceDelVar")],["delete",g("replaceDeleteAtom")]],"path"),this.replaceValA=te("","text"),this.replaceValA.className="mono",this.replaceValA.placeholder="/obj/...",this.replaceValA.spellcheck=!1,this.replaceValB=te("","text"),this.replaceValB.className="mono",this.replaceValB.placeholder=g("varValue"),this.replaceValB.spellcheck=!1,this.replaceValB.hidden=!0,this.replaceModeSelect.onchange=()=>this.updateReplaceInputs();let s=u("button","wb-mini-btn danger",g("batchReplaceBtn"));s.type="button",s.onclick=()=>this.runBatchReplace(),this.summaryEl=u("div","wb-srch-summary muted",g("searchReady")),this.resultsEl=u("div","wb-srch-results"),this.pagerEl=u("div","wb-srch-pager");let l=f=>{f.key==="Enter"?(f.preventDefault(),this.runSearch()):f.key==="Escape"&&(f.preventDefault(),this.close())};for(let f of[this.pathInput,this.varKeyInput,this.varValInput])f.addEventListener("keydown",l,{signal:t});let c=u("div","wb-srch-head",u("strong","",g("globalSearchTitle")),o),d=u("div","wb-srch-form",u("div","wb-srch-row",this.pathInput,this.modeSelect),u("div","wb-srch-row",this.varKeyInput,this.varValInput),u("div","wb-srch-row wb-srch-actions",i,a,n)),h=u("details","wb-srch-replace",u("summary","",g("batchReplaceTitle")),u("div","wb-srch-replace-body",this.replaceModeSelect,this.replaceValA,this.replaceValB,s));this.root=u("section","wb-search-modal",c,d,h,this.summaryEl,this.resultsEl,this.pagerEl),this.root.hidden=!0}cb;root;pathInput;modeSelect;varKeyInput;varValInput;allZCheck;replaceModeSelect;replaceValA;replaceValB;summaryEl;resultsEl;pagerEl;hits=[];truncated=!1;page=0;activeHitIdx=-1;get isOpen(){return!this.root.hidden}get hitCount(){return this.hits.length}find(e,t){this.pathInput.value=e,this.modeSelect.value=t,this.modeSelect.dispatchEvent(new Event("change")),this.varKeyInput.value=this.varValInput.value="",this.open(),this.runSearch()}step(e){if(!this.hits.length)return;this.activeHitIdx=this.activeHitIdx<0&&e<0?this.hits.length-1:(this.activeHitIdx+e+this.hits.length)%this.hits.length,this.page=Math.floor(this.activeHitIdx/da);let t=this.hits[this.activeHitIdx];this.cb.onJumpTo(t.x,t.y,t.z),this.renderResults(),this.resultsEl.querySelector(".is-active")?.scrollIntoView({block:"nearest"})}open(e){this.root.hidden=!1,this.cb.onVisibility?.(!0),e&&!this.pathInput.value&&(this.pathInput.value=e),this.pathInput.focus(),this.pathInput.select()}close(){this.root.hidden=!0,this.cb.onVisibility?.(!1)}toggle(e){this.isOpen?this.close():this.open(e)}updateReplaceInputs(){let e=this.replaceModeSelect.value;e==="path"?(this.replaceValA.hidden=!1,this.replaceValA.placeholder="/turf/... or /obj/...",this.replaceValB.hidden=!0):e==="set_var"?(this.replaceValA.hidden=!1,this.replaceValA.placeholder=g("varKey"),this.replaceValB.hidden=!1,this.replaceValB.placeholder=g("varValue")):e==="del_var"?(this.replaceValA.hidden=!1,this.replaceValA.placeholder=g("varKey"),this.replaceValB.hidden=!0):(this.replaceValA.hidden=!0,this.replaceValB.hidden=!0)}clearHighlights(){this.cb.getDoc().searchHighlights.clear(),this.hits=[],this.page=0,this.activeHitIdx=-1,this.summaryEl.textContent=g("searchReady"),this.resultsEl.replaceChildren(),this.pagerEl.replaceChildren(),this.cb.onHighlightsChanged()}memo(){return this.hits.length?{hits:this.hits,truncated:this.truncated,page:this.page,active:this.activeHitIdx}:void 0}recall({hits:e,truncated:t,page:i,active:n}){this.hits=e,this.truncated=t,this.page=i,this.activeHitIdx=n,this.syncHighlightsForActiveZ(),this.renderResults()}syncHighlightsForActiveZ(){let e=this.cb.getDoc();e.searchHighlights.clear();for(let t of this.hits)t.z===e.z&&e.searchHighlights.add(e.tileIndex(t.x,t.y));this.cb.onHighlightsChanged()}runSearch(){let e=this.cb.getDoc(),t={pathQuery:this.pathInput.value,matchMode:this.modeSelect.value,varKey:this.varKeyInput.value,varValue:this.varValInput.value,allLoadedZ:this.allZCheck.checked},{hits:i,truncated:n}=Kp(e,t);this.hits=i,this.truncated=n,this.page=0,this.activeHitIdx=-1,this.syncHighlightsForActiveZ(),this.renderResults()}renderResults(){let e=this.hits.length;if(e===0){this.summaryEl.textContent=g("searchNoHits"),this.resultsEl.replaceChildren(Oe(g("searchNoHits"))),this.pagerEl.replaceChildren();return}let t=Math.ceil(e/da);this.page=Math.max(0,Math.min(this.page,t-1));let i=this.page*da,n=Math.min(e,i+da);this.summaryEl.textContent=g("searchHitCount").replace("{n}",String(e))+(this.truncated?" (50,000+)":"");let a=document.createDocumentFragment();for(let o=i;o<n;o++){let s=this.hits[o],l=s.prefab.vars.length?s.prefab.vars.slice(0,3).map(d=>`${d.key}=${d.value}`).join("; ")+(s.prefab.vars.length>3?" …":""):"",c=u("button","wb-srch-hit"+(o===this.activeHitIdx?" is-active":""),Qt(`(${s.x},${s.y},Z${s.z})`),u("span","wb-srch-hit-path mono",s.prefab.path),l?u("span","wb-srch-hit-vars mono",l):null);c.type="button",c.title=s.prefab.path+(l?`
${l}`:""),c.onclick=()=>{this.activeHitIdx=o,this.cb.onJumpTo(s.x,s.y,s.z),this.renderResults()},a.append(c)}if(this.resultsEl.replaceChildren(a),t>1){let o=u("button","wb-mini-btn","‹");o.type="button",o.disabled=this.page<=0,o.onclick=()=>{this.page--,this.renderResults()};let s=u("button","wb-mini-btn","›");s.type="button",s.disabled=this.page>=t-1,s.onclick=()=>{this.page++,this.renderResults()},this.pagerEl.replaceChildren(o,Qt(`${this.page+1} / ${t}`),s)}else this.pagerEl.replaceChildren()}runBatchReplace(){if(this.hits.length===0){N(g("searchNoHits"),!0);return}let e=this.replaceModeSelect.value,t=this.replaceValA.value.trim(),i=this.replaceValB.value.trim();if(e==="path"&&!/^\/[A-Za-z_][\w/]*$/.test(t)){N(g("invalidReplacePath"),!0);return}if((e==="set_var"||e==="del_var")&&!/^[A-Za-z_]\w*$/.test(t)){N(g("invalidVarName"),!0);return}let n=this.cb.getDoc(),a=new Map;for(let s of this.hits){let l=`${s.z}:${s.x}:${s.y}`,c=a.get(l);c||(c=[],a.set(l,c)),c.push(s)}let o=0;n.beginBatch("batch_replace");for(let s of a.values()){let{x:l,y:c,z:d}=s[0],h=n.getStack(l,c,d);if(!h)continue;let f=h.map(x=>({kind:x.kind,path:x.path,vars:x.vars.map(k=>({key:k.key,value:k.value}))}));s.sort((x,k)=>k.stackIdx-x.stackIdx);let b=!1;for(let x of s){let k=x.stackIdx;if(k<0||k>=f.length)continue;let T=f[k];if(e==="path")f[k]={kind:nt(t),path:t,vars:T.vars},b=!0,o++;else if(e==="set_var")f[k]=qe(T,t,i||"null"),b=!0,o++;else if(e==="del_var")T.vars.some(v=>v.key===t)&&(f[k]=qe(T,t,null),b=!0,o++);else if(e==="delete"){if(T.kind==="turf"||T.kind==="area")continue;f.splice(k,1),b=!0,o++}}b&&n.setTileStack(l,c,f,d)}n.commitBatch(),o>0?(this.cb.onMutated(),this.runSearch(),N(g("batchReplacedCount").replace("{n}",String(o)))):N(g("sanitizeNone"))}};var xe=1,ce=2,me=4,we=8,sc=[{dir:xe,opp:ce,dx:0,dy:1},{dir:ce,opp:xe,dx:0,dy:-1},{dir:me,opp:we,dx:1,dy:0},{dir:we,opp:me,dx:-1,dy:0}],oc=/^\/obj\/structure\/cable(?:\/|$)/,qp=/^\/obj\/machinery\/atmospherics\/(?:pipe|components|unary|binary|trinary)(?:\/|$)/,Jp=/^\/obj\/machinery\/atmospherics\/pipe\/(?:smart|simple|manifold|manifold4w)(?:\/|$)/,Qp=/^\/obj\/machinery\/atmospherics\/pipe\/smart(?:\/|$)/,eh=/^\/obj\/structure\/disposalpipe(?:\/|$)/,th=/^\/obj\/structure\/disposalpipe\/(?:segment|junction)(?:\/|$)/,yn=/\/layer_?([1-5])$/i;function yi(r,e){return`${r},${e}`}function lc(r){if(!r)return"";let e=r.trim();return e.length>=2&&(e.startsWith('"')&&e.endsWith('"')||e.startsWith("'")&&e.endsWith("'"))?e.slice(1,-1).replace(/\\(["'\\])/g,"$1"):e}function Es(r){let e=r.trim();return e==="null"?"null":e.length>=2&&e.startsWith('"')&&e.endsWith('"')?e:`"${e.replace(/\\/g,"\\\\").replace(/"/g,'\\"')}"`}function ih(r){switch(r){case xe:return ce;case ce:return xe;case me:return we;case we:return me;default:return 0}}function Cs(r){let e=[];return r&xe&&e.push(xe),r&ce&&e.push(ce),r&me&&e.push(me),r&we&&e.push(we),e}function nh(r,e){return r<=e?`${r}-${e}`:`${e}-${r}`}function zs(r,e,t,i,n){let a=[{x:r,y:e}],o=t-r,s=i-e,l=n??Math.abs(o)>=Math.abs(s),c=r,d=e,h=()=>{let b=o>0?1:-1;for(;c!==t;)c+=b,a.push({x:c,y:d})},f=()=>{let b=s>0?1:-1;for(;d!==i;)d+=b,a.push({x:c,y:d})};return l?(h(),f()):(f(),h()),a}function cc(r,e,t){if(r.length===0)return[{x:e,y:t}];let i=r.slice(),n=i[i.length-1];if(n.x===e&&n.y===t)return i;if(i.length>=2){let o=i[i.length-2];if(o.x===e&&o.y===t)return i.pop(),i}let a=zs(n.x,n.y,e,t);for(let o=1;o<a.length;o++){let s=a[o];if(i.length>=2){let l=i[i.length-2];if(l.x===s.x&&l.y===s.y){i.pop();continue}}i.push(s)}return i}function As(r){switch(r&15){case 0:return["0-2"];case xe:return["0-1"];case ce:return["0-2"];case me:return["0-4"];case we:return["0-8"];case xe|ce:return["1-2"];case me|we:return["4-8"];case xe|me:return["1-4"];case xe|we:return["1-8"];case ce|me:return["2-4"];case ce|we:return["2-8"];case xe|ce|me:return["1-2","2-4"];case xe|ce|we:return["1-2","2-8"];case xe|me|we:return["4-8","1-4"];case ce|me|we:return["4-8","2-4"];case 15:return["1-2","4-8"];default:return["0-2"]}}function rh(r,e){let t=lc(Jr(r,"icon_state"))||(e?.types[r.path]?.icon_state??""),i=/^([01248])-([01248])$/.exec(t.trim());if(i){let o=Number(i[1]),s=Number(i[2]),l=Math.min(o,s),c=Math.max(o,s);if(c>0)return{d1:l,d2:c,state:`${l}-${c}`,prefab:r}}let n=ot(r,"d1"),a=ot(r,"d2");if(n!==void 0&&a!==void 0){let o=Math.min(n,a),s=Math.max(n,a);if(s>0)return{d1:o,d2:s,state:`${o}-${s}`,prefab:r}}return null}function ic(r){return lc(r).trim().toLowerCase()}function ah(r){return oc.test(r)}function dc(r,e){if(!ah(r.path))return!1;let t=ic(Jr(r,"color")),i=ic(e.color);if(r.path===e.basePath)return!(t&&i&&t!==i);let n=r.path==="/obj/structure/cable",a=e.basePath==="/obj/structure/cable";return n||a?!(t&&i&&t!==i):!1}function Is(r,e){let t=[{key:"icon_state",value:Es(e)}];return r.color&&r.color.trim()&&t.push({key:"color",value:Es(r.color.trim())}),B(r.basePath,t)}function nc(r,e,t,i){let n=[],a=[],o=[],s=new Set;for(let d of r){if(!dc(d,t)){n.push(le(d));continue}let h=rh(d,i);if(!h){n.push(le(d));continue}h.d1>0&&h.d2>0?s.has(h.state)||(s.add(h.state),a.push(h)):h.d1===0&&h.d2>0&&o.push(h)}let l=0;for(let d of o)l|=d.d2;let c=[];if(a.length===0){let d=(e|l)&15,h=As(d);for(let f of h)c.push(Is(t,f))}else{let d=0,h=new Map,f=(v,L)=>{h.has(v)||h.set(v,new Set),h.has(L)||h.set(L,new Set),h.get(v).add(L),h.get(L).add(v)};for(let v of a)c.push(le(v.prefab)),d|=v.d1|v.d2,f(v.d1,v.d2);let b=(v,L)=>{let _=nh(v,L);s.has(_)||(s.add(_),c.push(Is(t,_)),d|=v|L,f(v,L))},x=(e|l)&~d&15,k=Cs(x);if(k.length===1){let v=k[0],L=ih(v),_=0;d&L?_=L:(v===me||v===we)&&d&ce?_=ce:(v===xe||v===ce)&&d&me?_=me:_=Cs(d)[0]??0,_>0?b(v,_):b(0,v)}else if(k.length===2)b(k[0],k[1]);else if(k.length>=3)for(let v of As(x)){let[L,_]=v.split("-").map(Number);b(L,_)}let T=Cs(e&d);if(T.length>=2){let v=_=>{let y=new Set([_]),w=[_];for(;w.length;){let E=w.shift();for(let M of h.get(E)??[])y.has(M)||(y.add(M),w.push(M))}return y},L=v(T[0]);for(let _=1;_<T.length;_++)L.has(T[_])||(b(T[0],T[_]),L=v(T[0]))}}return Bs(n,c)}function uc(r,e){let t=e?.types[r.path],i=Xn(r,t);return i!==void 0&&i>=1&&i<=5?i:2}function Ds(r){return Qp.test(r)}function sh(r){return qp.test(r)}function oh(r){return Jp.test(r)}function lh(r){switch(r&15){case 0:case xe:case ce:case xe|ce:return{shape:"simple",dir:ce};case me:case we:case me|we:return{shape:"simple",dir:me};case xe|me:return{shape:"simple",dir:5};case ce|me:return{shape:"simple",dir:6};case xe|we:return{shape:"simple",dir:9};case ce|we:return{shape:"simple",dir:10};case ce|me|we:return{shape:"manifold",dir:xe};case xe|me|we:return{shape:"manifold",dir:ce};case xe|ce|we:return{shape:"manifold",dir:me};case xe|ce|me:return{shape:"manifold",dir:we};case 15:return{shape:"manifold4w",dir:ce};default:return{shape:"simple",dir:ce}}}function ch(r,e,t,i,n,a,o){let s=r.path,l=ot(r,"dir")??e?.types[s]?.dir??ce;if(!Ds(s)&&/\/manifold4w(?:\/|$)/.test(s))return 15;if(!Ds(s)&&/\/manifold(?:\/|$)/.test(s))return l===xe||l===ce||l===me||l===we?15&~l:15&~ce;if(l===5||l===6||l===9||l===10)return l;let c=l===me||l===we,d=c?me:xe,h=c?we:ce;if(t&&i!==void 0&&n!==void 0&&a){let f=c?[i+1,n]:[i,n+1],b=c?[i-1,n]:[i,n-1],x=!o?.has(yi(f[0],f[1]))&&t.contains(f[0],f[1])&&Rs(t.getStack(f[0],f[1]),a,e),k=!o?.has(yi(b[0],b[1]))&&t.contains(b[0],b[1])&&Rs(t.getStack(b[0],b[1]),a,e);if(x&&!k)return d;if(k&&!x)return h}return d|h}function dh(r,e,t){let i;if(/\/(?:simple|manifold4w|manifold)(?:\/|$)/.test(r)?i=r.replace(/\/(?:simple|manifold4w|manifold)(?=\/|$)/,`/${e}`):i=`${r.replace(/\/+$/,"")}/${e}`,!t||t.types[i])return i;let n=i.replace(yn,"");if(t.types[n])return n;let a=`/obj/machinery/atmospherics/pipe/${e}`;return t.types[a]?a:i}function uh(r,e,t){let i=yn.exec(r);if(i){let n=r.slice(0,i.index),a=`${n}/layer${e}`;if(t?.types[a])return{path:a,pathEncodesLayer:!0};if(Number(i[1])===e)return{path:r,pathEncodesLayer:!0};if(!t||t.types[n])return{path:n,pathEncodesLayer:!1}}else if(t&&e!==2){let n=`${r}/layer${e}`;if(t.types[n])return{path:n,pathEncodesLayer:!0}}return{path:r,pathEncodesLayer:!1}}function pc(r,e,t,i){let n=i?.path??e.basePath,{shape:a,dir:o}=lh(r),s=Ds(n),l,c=!1;if(s){let f=uh(n,e.pipingLayer,t);l=f.path,c=f.pathEncodesLayer}else{let f=n,b=yn.exec(f);b&&Number(b[1])!==e.pipingLayer&&(f=f.slice(0,b.index)),l=dh(f,a,t)}let d=i?{kind:nt(l),path:l,vars:i.vars.map(f=>({key:f.key,value:f.value}))}:B(l);d=qe(d,"dir",String(o));let h=t?.types[l]?.piping_layer;return e.pipingLayer!==2?d=qe(d,"piping_layer",String(e.pipingLayer)):c||typeof h=="number"&&h!==2?d=qe(d,"piping_layer","2"):d=qe(d,"piping_layer",null),e.color&&e.color.trim()&&!i&&(d=qe(d,"pipe_color",Es(e.color.trim()))),d}function rc(r,e,t,i,n,a,o,s,l){let c=[],d,h=0;for(let x of r)oh(x.path)&&uc(x,n)===t.pipingLayer?(h|=ch(x,n,a,o,s,t,l),d||(d=x)):c.push(le(x));if(i&&!d)return r.map(le);let f=(e|h)&15,b=pc(f,t,n,i?d:void 0);return Bs(c,[b])}function ph(r){return eh.test(r)}function hh(r){return th.test(r)}function fh(r,e){let t=r.replace(/\/(?:segment|junction|broken)(?:\/.*)?$/,"")||"/obj/structure/disposalpipe",i=r.includes("/segment")?r:e?.types[`${t}/segment`]?`${t}/segment`:"/obj/structure/disposalpipe/segment",n=e?.types[`${t}/junction`]?`${t}/junction`:"/obj/structure/disposalpipe/junction";return{segment:i,junction:n}}function mh(r,e){let t=r.path,i=ot(r,"dir")??e?.types[t]?.dir??ce;if(/\/junction(?:\/|$)/.test(t))switch(i){case xe:return xe|ce|me;case ce:return xe|ce|we;case me:return me|we|ce;case we:return me|we|xe;default:return xe|ce|me}return i===5||i===6||i===9||i===10?i:i===me||i===we?me|we:xe|ce}function hc(r,e,t){let{segment:i,junction:n}=fh(e.basePath,t);switch(r&15){case 0:case xe:case ce:case xe|ce:return[B(i,[{key:"dir",value:String(ce)}])];case me:case we:case me|we:return[B(i,[{key:"dir",value:String(me)}])];case xe|me:return[B(i,[{key:"dir",value:"5"}])];case ce|me:return[B(i,[{key:"dir",value:"6"}])];case xe|we:return[B(i,[{key:"dir",value:"9"}])];case ce|we:return[B(i,[{key:"dir",value:"10"}])];case xe|ce|me:return[B(n,[{key:"dir",value:String(xe)}])];case xe|ce|we:return[B(n,[{key:"dir",value:String(ce)}])];case me|we|ce:return[B(n,[{key:"dir",value:String(me)}])];case me|we|xe:return[B(n,[{key:"dir",value:String(we)}])];case 15:return[B(i,[{key:"dir",value:String(ce)}]),B(i,[{key:"dir",value:String(me)}])];default:return[B(i,[{key:"dir",value:String(ce)}])]}}function ac(r,e,t,i,n){let a=[],o=!1,s=0;for(let d of r)hh(d.path)?(o=!0,s|=mh(d,n)):a.push(le(d));if(i&&!o)return r.map(le);let l=(e|s)&15,c=hc(l,t,n);return Bs(a,c)}function Bs(r,e){let t=r.slice(),i=t.findIndex(n=>n.kind==="turf"||n.kind==="area");return i>=0?t.splice(i,0,...e):t.push(...e),t}function Rs(r,e,t){return r?e.kind==="cable"?r.some(i=>dc(i,e)):e.kind==="pipe"?r.some(i=>sh(i.path)&&uc(i,t)===e.pipingLayer):r.some(i=>ph(i.path)):!1}function fc(r){let e=[],t=new Map,i=new Map;for(let n of r){let a=Math.round(n.x),o=Math.round(n.y),s=yi(a,o);if(!t.has(s)){let l={x:a,y:o};t.set(s,l),e.push(l),i.set(s,0)}}for(let n of e){let a=yi(n.x,n.y),o=i.get(a)??0;for(let s of sc)t.has(yi(n.x+s.dx,n.y+s.dy))&&(o|=s.dir);i.set(a,o)}return{ordered:e,byKey:t,masks:i}}function pa(r,e){let t=r.startsWith(e)?r.slice(e.length).replace(/^\/+/,""):r;return t?t.replace(/\//g," · "):r.split("/").at(-1)||r}function ha(r){let e=[{kind:"cable",basePath:"/obj/structure/cable",pipingLayer:2,label:"Default Cable"},{kind:"cable",basePath:"/obj/structure/cable/yellow",pipingLayer:2,color:"#ffd447",label:"Yellow"},{kind:"cable",basePath:"/obj/structure/cable/red",pipingLayer:2,color:"#ff4d4d",label:"Red (HV)"},{kind:"cable",basePath:"/obj/structure/cable/blue",pipingLayer:2,color:"#4da6ff",label:"Blue"},{kind:"cable",basePath:"/obj/structure/cable/green",pipingLayer:2,color:"#4dff88",label:"Green"}],t=[{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/smart/manifold4w/supply/hidden",pipingLayer:4,color:"#0099ff",label:"Smart Supply (hidden)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/smart/manifold4w/scrubbers/hidden",pipingLayer:2,color:"#ff3333",label:"Smart Scrubbers (hidden)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/smart/manifold4w/general/visible",pipingLayer:3,label:"Smart General (visible)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/simple/supply/hidden",pipingLayer:2,label:"Classic Supply (hidden)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/simple/scrubbers/hidden",pipingLayer:2,label:"Classic Scrubbers (hidden)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/simple/general/visible",pipingLayer:2,label:"Classic General (visible)"}],i=[{kind:"disposal",basePath:"/obj/structure/disposalpipe/segment",pipingLayer:2,label:"Disposal Segment"}];if(!r?.types)return{cable:e,pipe:t,disposal:i};let n=Object.keys(r.types),a=[],o=new Set,s=["/obj/structure/cable","/obj/structure/cable/yellow","/obj/structure/cable/red","/obj/structure/cable/blue","/obj/structure/cable/green","/obj/structure/cable/orange","/obj/structure/cable/cyan","/obj/structure/cable/white"],l=M=>{if(o.has(M)||!r.types[M])return;o.add(M);let C=r.types[M];a.push({kind:"cable",basePath:M,pipingLayer:2,color:C?.color??void 0,label:M==="/obj/structure/cable"?"cable (default)":pa(M,"/obj/structure/cable")})};for(let M of s)l(M);for(let M of n){if(a.length>=12)break;if(!oc.test(M))continue;let C=M.slice(20);!C||C.split("/").length>3||/\/(?:debug|abstract|broken|multiz|coil)/i.test(C)||l(M)}let c=[],d=new Set,h="/obj/machinery/atmospherics/pipe/smart/manifold4w",f=[`${h}/supply/hidden`,`${h}/scrubbers/hidden`,`${h}/general/hidden`,`${h}/general/visible`,`${h}/supply/visible`,`${h}/scrubbers/visible`,`${h}/cyan/hidden`,`${h}/orange/hidden`,`${h}/yellow/hidden`,`${h}/green/hidden`,`${h}/purple/hidden`,`${h}/dark/hidden`],b=M=>{let C=M.replace(yn,""),A=r.types[C]?C:M;if(d.has(A))return;d.add(A);let $=r.types[A],z=$?.piping_layer,O=yn.exec(A),j=typeof z=="number"&&z>=1&&z<=5?z:O?Number(O[1]):A.includes("/supply")?4:A.includes("/scrubbers")?2:3;c.push({kind:"pipe",basePath:A,pipingLayer:j,color:$?.color??void 0,label:`Smart · ${pa(A,h)}`})};for(let M of f)r.types[M]&&b(M);for(let M of n){if(c.length>=14)break;(M===h||M.startsWith(`${h}/`))&&b(M)}let x=[],k=new Set,T="/obj/machinery/atmospherics/pipe/simple",v=[`${T}/supply/hidden`,`${T}/scrubbers/hidden`,`${T}/hidden/supply`,`${T}/hidden/scrubbers`,`${T}/general/hidden`,`${T}/general/visible`,`${T}/visible`,`${T}/hidden`,T],L=M=>{let C=M.replace(yn,""),A=r.types[C]?C:M;if(k.has(A)||!r.types[A])return;k.add(A);let $=r.types[A],z=$?.piping_layer,O=typeof z=="number"&&z>=1&&z<=5?z:2;x.push({kind:"pipe",basePath:A,pipingLayer:O,color:$?.color??void 0,label:`Classic · ${pa(A,T)}`})};for(let M of v)L(M);for(let M of n){if(x.length>=10)break;if(M===T||M.startsWith(`${T}/`)){if(/\/(?:insulated|heat_exchanging|abstract|broken)/i.test(M))continue;L(M)}}let _=[...c,...x],y=[],w=new Set,E=["/obj/structure/disposalpipe/segment",...n.filter(M=>/^\/obj\/structure\/disposalpipe\/segment(?:\/|$)/.test(M))];for(let M of E)if(!(w.has(M)||!r.types[M])&&(w.add(M),y.push({kind:"disposal",basePath:M,pipingLayer:2,label:pa(M,"/obj/structure/disposalpipe")}),y.length>=6))break;return{cable:a.length?a:e,pipe:_.length?_:t,disposal:y.length?y:i}}function mc(r,e,t,i){let n=e.filter(f=>r.contains(Math.round(f.x),Math.round(f.y)));if(n.length===0)return 0;let{ordered:a,byKey:o,masks:s}=fc(n),l=new Map;for(let f of a){let b=yi(f.x,f.y),x=s.get(b)??0;for(let k of sc){let T=f.x+k.dx,v=f.y+k.dy;if(!r.contains(T,v))continue;let L=yi(T,v);if(o.has(L))continue;let _=r.getStack(T,v);if(Rs(_,t,i)){x|=k.dir;let y=l.get(L);y?y.addMask|=k.opp:l.set(L,{x:T,y:v,addMask:k.opp})}}s.set(b,x)}let c=new Set(o.keys()),d=[];for(let f of a){let b=r.getStack(f.x,f.y);if(!b)continue;let x=s.get(yi(f.x,f.y))??0,k;t.kind==="cable"?k=nc(b,x,t,i):t.kind==="pipe"?k=rc(b,x,t,!1,i,r,f.x,f.y,c):k=ac(b,x,t,!1,i),d.push({x:f.x,y:f.y,nextStack:k})}for(let f of l.values()){let b=r.getStack(f.x,f.y);if(!b)continue;let x;t.kind==="cable"?x=nc(b,f.addMask,t,i):t.kind==="pipe"?x=rc(b,f.addMask,t,!0,i,r,f.x,f.y,c):x=ac(b,f.addMask,t,!0,i),d.push({x:f.x,y:f.y,nextStack:x})}let h=0;r.beginBatch(`smart_${t.kind}`);try{for(let f of d)r.setTileStack(f.x,f.y,f.nextStack)&&h++}finally{r.commitBatch()}return h}function bh(r,e,t){if(!r.length)return[];let{ordered:i,masks:n}=fc(r),a=[];for(let o of i){let s=n.get(yi(o.x,o.y))??0,l;e.kind==="cable"?l=As(s).map(c=>Is(e,c)):e.kind==="pipe"?l=[pc(s,e,t)]:l=hc(s,e,t),a.push({x:o.x,y:o.y,prefabs:l})}return a}function Vs(r,e,t){let i=bh(r,e,t),n=[];for(let a of i)for(let o of a.prefabs)n.push(o);return n}function wi(){if(window.parent===window)return!1;try{return new URLSearchParams(window.location.search).get("embed")==="1"}catch{return!1}}function fa(r){let e=r.trim().toLowerCase();return e==="127.0.0.1"||e==="localhost"||e==="[::1]"||e==="::1"}function wn(){return typeof document<"u"&&document.querySelector?.('meta[name="dmrun-studio-remote"]')?.getAttribute("content")?.trim()==="1"?!0:typeof window>"u"||!window.location?.hostname?!1:!fa(window.location.hostname)}function xi(r){if(!r||!wn())return!1;try{let e=typeof window<"u"&&window.location?.origin?window.location.origin:void 0,t=e?new URL(r,e):new URL(r);return fa(t.hostname)}catch{return!1}}function ji(r){if(!r)return"";try{let e=typeof window<"u"&&window.location?.origin?window.location.origin:void 0,t=e?new URL(r,e):new URL(r);if(fa(t.hostname)){if(wn())return"";t.searchParams.set("autoconnect","1"),t.searchParams.set("player","Mapper")}return t.href}catch{return r}}function nr(r){if(!r||!r.trim())return"";try{let e=typeof window<"u"&&window.location?.origin?window.location.origin:void 0,t=e?new URL(r.trim(),e):new URL(r.trim());if(t.protocol==="http:"||t.protocol==="https:")return t.href}catch{}return""}function Os(r,e,t=wn()){let i=[nr(r.public_url),nr(e?.public_url),nr(r.http_url),nr(r.target_url),nr(r.url)].filter(Boolean);if(i.length===0)return"";if(t){let n=i.find(a=>{try{return!fa(new URL(a).hostname)}catch{return!1}});if(n)return n}return i[0]}function rr(r){if(r==null)return"null";if(typeof r=="string")return r;if(typeof r=="number"||typeof r=="boolean")return String(r);try{return JSON.stringify(r)}catch{return String(r)}}function bc(r){if(!r||typeof r!="object")return null;let e=r,t=typeof e.path=="string"?e.path:typeof e.type=="string"?e.type:typeof e.type_path=="string"?e.type_path:"";if(!t)return null;let i=[];if(Array.isArray(e.vars)){for(let n of e.vars)if(n&&typeof n=="object"){let a=n,o=typeof a.key=="string"?a.key:typeof a.name=="string"?a.name:"";o&&i.push({key:o,value:rr(a.value)})}}else if(e.vars&&typeof e.vars=="object")for(let[n,a]of Object.entries(e.vars))i.push({key:n,value:rr(a)});return{kind:typeof e.kind=="string"&&e.kind?e.kind:nt(t),path:t,vars:i}}function gc(r){let e=[];if(Array.isArray(r))e=r;else if(r&&typeof r=="object"){let i=r,n=i.atoms??i.objects??i.items??i.contents;if(Array.isArray(n))e=n;else{let a=[];Array.isArray(i.movables)&&a.push(...i.movables),i.turf&&typeof i.turf=="object"&&a.push(i.turf),i.area&&typeof i.area=="object"&&a.push(i.area),e=a}}if(!Array.isArray(e))return[];let t=[];for(let i of e){if(!i||typeof i!="object")continue;let n=i,a=n.id??n.obj_id??n.ref;if(a==null)continue;let o=String(n.path??n.type??n.type_path??"/datum");t.push({id:typeof a=="number"||typeof a=="string"?a:String(a),path:o,name:typeof n.name=="string"?n.name:void 0,icon_state:typeof n.icon_state=="string"?n.icon_state:void 0,dir:typeof n.dir=="number"?n.dir:void 0,kind:typeof n.kind=="string"?n.kind:nt(o)})}return t}function vc(r){let e=r&&typeof r=="object"?r:{},t=String(e.id??e.obj_id??""),i=String(e.path??e.type??e.type_path??""),n=typeof e.name=="string"?e.name:"",a=typeof e.kind=="string"&&e.kind?e.kind:nt(i),o=new Map,s=(c,d)=>{if(!(!c||typeof c!="object")){if(Array.isArray(c)){for(let h of c){if(!h||typeof h!="object")continue;let f=h,b=typeof f.name=="string"?f.name:typeof f.key=="string"?f.key:"";if(!b)continue;let x=rr(f.value),k=f.default!==void 0?rr(f.default):void 0,T=typeof f.is_own=="boolean"?f.is_own:typeof f.modified=="boolean"?f.modified:typeof f.overridden=="boolean"?f.overridden:d,v=o.get(b);o.set(b,{name:b,value:x,defaultValue:k??v?.defaultValue??(T?void 0:x),isOwn:T||!!v?.isOwn})}return}for(let[h,f]of Object.entries(c)){let b=rr(f),x=o.get(h);d?o.set(h,{name:h,value:b,defaultValue:x?.defaultValue,isOwn:!0}):x?x.defaultValue=b:o.set(h,{name:h,value:b,defaultValue:b,isOwn:!1})}}};s(e.default_vars??e.defaults,!1),s(e.vars,!1),s(e.own_vars??e.overrides??e.modified_vars,!0);let l=Array.from(o.values()).sort((c,d)=>c.isOwn!==d.isOwn?c.isOwn?-1:1:c.name.localeCompare(d.name));return{id:t,path:i,name:n,kind:a,vars:l}}var gh={error:"error",cancel:"cancel",demo:"liveDemoUnavailable",started:"liveStartedToast",startFailed:"liveStartError",attached:"liveAttachedToast",addressMissing:"liveAttachUrlHint",stopped:"liveStoppedToast",checkpointSaved:"liveCheckpointSaved",rewound:"liveRewound",noCheckpoint:"liveNoCheckpoint",nothingToPush:"liveNothingToPush",pushed:"livePushedToast",spawned:"liveVvSpawned",deleted:"liveVvDeleted"},vh={startTimeout:["Live start request timed out after {n}s — check Studio logs or workspace .dme and retry.","Live start request timed out after {n}s — check Studio logs or workspace .dme and retry."],attachTimeout:["Live attach request timed out after {n}s.","Live attach request timed out after {n}s."],exited:["Live VM exited (code {code})","Live VM exited (code {code})"],resumedBeforeDetach:["断开挂载前已自动恢复在线服务器运行","Automatically resumed attached live server before detaching"],leavePaused:["当前挂载的在线服务器仍处于暂停状态，关闭页面不会自动恢复运行！","The attached live server is still PAUSED; closing this tab will NOT resume it!"],remoteLoopback:["无法在远程浏览器中打开回环地址 {url}","Cannot open loopback address {url} from a remote browser"],remoteLoopbackHelp:["当前 Studio 部署在远程服务器，但该实机没有配置公开访问地址（public_url）。请在「服主台 → 实例设置」中填写该服务器的公开 URL（如 https://spacestation14cn.com/play/），或通过「连接服主台实例」重新附加。","Studio is hosted remotely, but this live target has no public_url configured. Set public_url in Operator → Instance Settings (e.g. https://your-domain/play/) and re-attach via the Operator instance button."],varSet:["VV {name} = {value}","VV {name} = {value}"],pickPlayer:["请先在「角色工具」中明确选择目标玩家，避免误操作影响其他在线玩家。","Select a target player in Actor Tools first so other online players are not affected."],manyPlayers:["当前有多个在线玩家，请先在「角色工具」中指定目标玩家后再操作。","Multiple players are online — choose an explicit target player in Actor Tools first."],pickToLocate:["请先选择要定位的玩家。","Select a player to locate first."],notOnTile:["{who} 当前不在地图格上（可能在容器或大厅中）。","{who} is not currently on a map tile."],outsideSnapshot:["{who} 当前位于 ({x}, {y}, Z{z})，不在当前拉取快照范围内（{x1}..{x2}, {y1}..{y2}, Z{liveZ}）。","{who} is at ({x}, {y}, Z{z}), outside this snapshot ({x1}..{x2}, {y1}..{y2}, Z{liveZ})."],located:["已定位到 {who} ({x}, {y}, Z{z})","Located {who} at ({x}, {y}, Z{z})"],waitingForClient:["已打开实时画面，正在等待客户端自动连入…","Opened Live View — waiting for client to auto-connect…"],noClientYet:["实时客户端尚未连入，请等待画面连接后再点击一次「{action}」",'No live client connected yet — click "{action}" again once Live View connects.'],human:["操控角色","Control Character"],ghost:["自由视角","Free Ghost"],teleport:["传送到此格","Teleport Here"],possess:["附身控制","Possess"],humanDone:["已切换操控角色 {path} @ ({x}, {y}, Z{z}) — 可直接使用 WASD 移动","Controlling {path} @ ({x}, {y}, Z{z}) — use WASD to move"],ghostDone:["已切换自由观察视角 @ ({x}, {y}, Z{z})","Free Ghost camera active @ ({x}, {y}, Z{z})"],teleportDone:["已传送到 ({x}, {y}, Z{z})","Teleported to ({x}, {y}, Z{z})"],possessDone:["已附身控制 #{id} ({path})","Possessing #{id} ({path})"],nativeNoAddress:["当前远程实机仅绑定回环地址，未配置 public_url。请在服主台设置公开地址后再打开原生窗口。","Remote instance has no public_url configured — set public_url in Operator first."],nativeOpened:["已打开原生客户端窗口（{name}）","Opened native client window ({name})"],noMapReported:["当前实机未上报源码 .dmm 路径，可直接用「↓ 从实机拉回」拉取整层快照。","Live server did not report a source .dmm file path; use Pull from Live to capture a snapshot."],station:["主站 Z{z}","Station Z{z}"],server:["在线服务器","Live Server"],pullTitle:["从实机世界拉回地图","Pull Map from Live Server"],pullFromMap:["当前实机地图：{name}（{w}×{h}，共 {n} 个 Z 层）","Live Map: {name} ({w}×{h}, {n} Z-levels)"],pullFromServer:["当前实机：{name}（{w}×{h}，共 {n} 个 Z 层）","Live Server: {name} ({w}×{h}, {n} Z-levels)"],pullPreviewHint:["点击预览中的色块可直接选中对应遗迹或区域","Click any box on the Z-level preview to select an area/ruin"],pullByArea:["按遗迹 / 区域拉回（适合拉瓦兰、太空遗迹）","By Ruin / Area (Lavaland & Space Ruins)"],pullLevel:["整层快照 ({w}×{h})","Full Z-Level Snapshot ({w}×{h})"],pullPlayer:["以在线玩家为中心拉回","Around Online Player"],pullView:["当前选区 / 视口 ({x1}..{x2}, {y1}..{y2})","Current Selection / Viewport ({x1}..{x2}, {y1}..{y2})"],pullKeepAll:["调试模式：原样拉回（保留生物、物品、血迹用于复现问题）","Debug: Full Live State (keep mobs, items, blood)"],pullStrip:["制图模式：过滤运行期噪点（排除生物、血迹、子弹、特效）","Mapping: Clean Runtime Noise (strip mobs, blood, effects)"],pullToSnapshot:["打开为独立虚拟快照（仅导出，绝不覆盖原图）","Open as Virtual Snapshot (Export-Only, safe)"],pullToMap:["合并到当前画布对应坐标（便于看修改差异）","Apply onto Current Canvas (same coords, shows diff)"],pullFilterAreas:["筛选遗迹或区域名、路径…","Filter ruin or area name / path…"],pullPadNone:["边距 0 格","Padding 0"],pullPad:["边距 +{n} 格","Padding +{n}"],pullPlayerLabel:["选择在线玩家","Online Player"],pullSizeLabel:["拉取尺寸","Region Size"],pullStart:["开始拉回","Pull from Live"],pullNoPlayers:["暂无在线玩家","No online players"],pullScanning:["正在扫描 Z 层区域分布…","Scanning Z-level areas…"],pullNoAreas:["该层无命名区域（可拉整层）","No named areas (pull full Z)"],pullRuinMark:["[遗迹] ","[遗迹] "],pullScanningList:["正在扫描该 Z 层的所有遗迹与区域…","Scanning areas & ruins on this Z-level…"],pullUseLevel:["改用「整层快照」拉回","Switch to Full Z-Level"],pullUsePlayer:["改用「以玩家为中心」","Switch to Around Player"],pullNoMatch:["未找到匹配的区域。","No matching areas found."],pullNoAreasList:["该 Z 层没有检测到特殊遗迹/命名区域，可切换「整层快照」直接拉满整层。","No named areas/ruins found on this Z-level; switch to Full Z-Level Snapshot."],pullRuin:["遗迹","RUIN"],pullTiles:["{n}格","{n}格"],pullOldServer:["当前运行中的游戏服务端尚未重启加载 /admin/map/areas 接口（本局结束或重启后会自动列出所有 Z 层名称与拉瓦兰/太空遗迹）。现在可点击下方按钮直接使用「整层快照」或「以玩家为中心」拉回：","Running game server binary does not expose /admin/map/areas yet (restart/next round enables Z-level names & ruin listing). Use Full Z-Level or Around Player below:"],pullPickFirst:["请先选择要拉回的目标区域或在线玩家。","Select a target area or online player first."],pullSummary:["拉取坐标：X {x1}..{x2}, Y {y1}..{y2}, Z={z} ({w}×{h}，分 {n} 块无卡顿拉取)","Target: X {x1}..{x2}, Y {y1}..{y2}, Z={z} ({w}×{h}, {n} chunk{s})"],pullLevelLabel:["目标实机 Z 层","Target Live Z-Level"],pullScopeLabel:["拉回方式","Pull Scope"],pullFilterLabel:["实体过滤","Capture Filter"],pullTargetLabel:["打开方式","Destination"],pullStarting:["准备拉取…","Starting capture…"],pullProgress:["正在拉回区块 {done} / {total} ({pct}%)…","Capturing chunk {done} / {total} ({pct}%)…"],pulledSnapshot:["已将实机 Z{z} ({w}×{h}，{n} 格) 打开为只读导出快照","Opened live Z{z} ({w}×{h}, {n} tiles) as export-only snapshot"],pulledTiles:["已拉回 {n} 格到当前画布 (X {x1}..{x2}, Y {y1}..{y2}, Z{z})","Pulled {n} tiles into canvas (X {x1}..{x2}, Y {y1}..{y2}, Z{z})"]};function yc(r,e={}){let t=vh[r];return yh(t?be(...t):g(gh[r]),e)}function be(r,e){return document.documentElement.lang?.toLowerCase().startsWith("zh")?r:e}function yh(r,e){return r.replace(/\{(\w+)\}/g,(t,i)=>i in e?String(e[i]):t)}var ma=class{constructor(e,t){this.signal=e;this.text=t;this.tabLink=ar(u("a","wb-icon-mini","↗")),this.frame.name="dmrun-live-preview",this.frame.setAttribute("allow","fullscreen; pointer-lock"),this.notice.hidden=!0}signal;text;notice=u("div","wb-live-split-notice");frame=u("iframe","wb-live-iframe");address=u("span","wb-live-split-url mono","");tabLink;loadedUrl="";show(e){if(!e)return;this.address.textContent=e;let t=xi(e);if(this.notice.hidden=!t,this.frame.hidden=this.tabLink.hidden=t,t){this.tabLink.removeAttribute("href"),this.clear(),this.notice.replaceChildren(u("strong","",this.text("remoteLoopback",{url:e})),u("p","muted",this.text("remoteLoopbackHelp")));return}let i=ji(e);this.tabLink.href=i,this.loadedUrl!==i&&(this.loadedUrl=i,this.frame.src=i)}clear(){this.loadedUrl="",this.frame.src="about:blank"}get joinsAs(){try{return new URL(this.loadedUrl).searchParams.get("player")??""}catch{return""}}reload(e){if(!this.loadedUrl)return;let t=this.loadedUrl;this.frame.src="about:blank",requestAnimationFrame(()=>{!this.signal.aborted&&e()&&(this.frame.src=t)})}focus(e){e()&&requestAnimationFrame(()=>{if(!(this.signal.aborted||!e()))try{this.frame.focus(),this.frame.contentWindow?.focus()}catch{}})}};function ar(r){return r.target="_blank",r.rel="noopener noreferrer",r.onclick=e=>{if(!wi()||(e.preventDefault(),!r.href))return;let t=window.location.origin&&window.location.origin!=="null"?window.location.origin:"*";window.parent.postMessage({type:"dmrun:open-external-url",url:r.href},t)},r}function wc(r,e){let t=r.getContext("2d");if(!t)return;let{space:i,area:n,hovered:a,z:o,level:s,rect:l}=e,c=r.width,d=r.height,h=Math.max(1,i.maxX),f=Math.max(1,i.maxY),b=v=>(v-1)/h*c,x=v=>(f-v)/f*d,k=(v,L,_,y)=>{t.beginPath(),t.moveTo(v,L),t.lineTo(_,y),t.stroke()};t.fillStyle="#0b111b",t.fillRect(0,0,c,d),t.strokeStyle="rgba(148, 163, 184, 0.1)",t.lineWidth=1;for(let v=32;v<h;v+=32)k(Math.round(b(v))+.5,0,Math.round(b(v))+.5,d);for(let v=32;v<f;v+=32)k(0,Math.round(x(v))+.5,c,Math.round(x(v))+.5);let T=e.areas.filter(v=>!v.is_default_space);for(let v of T){let L=b(v.min_x),_=x(v.max_y),y=Math.max(2,(v.max_x-v.min_x+1)/h*c),w=Math.max(2,(v.max_y-v.min_y+1)/f*d);[t.fillStyle,t.strokeStyle,t.lineWidth]=wh(v,n,a),t.fillRect(L,_,y,w),t.strokeRect(L+.5,_+.5,Math.max(1,y-1),Math.max(1,w-1))}for(let v of e.clients)v.z!==o||typeof v.x!="number"||typeof v.y!="number"||(t.fillStyle="#22c55e",t.beginPath(),t.arc(b(v.x+.5),x(v.y-.5),3.5,0,Math.PI*2),t.fill(),t.strokeStyle="#052e16",t.lineWidth=1,t.stroke());if(l&&l.z===o){let v=Math.max(3,l.width/h*c),L=Math.max(3,l.height/f*d);t.save(),t.strokeStyle="#38bdf8",t.lineWidth=2,t.setLineDash([4,3]),t.strokeRect(b(l.x)+1,x(l.y+l.height-1)+1,Math.max(2,v-2),Math.max(2,L-2)),t.restore()}t.fillStyle="rgba(226, 232, 240, 0.75)",t.font="10px ui-monospace, SFMono-Regular, monospace",t.fillText(`Z${o}${s!==void 0&&s!==`Z${o}`?` · ${s}`:""}`,6,13),!(!e.note||!e.loading&&T.length)&&(e.loading&&(t.fillStyle="rgba(15, 23, 42, 0.72)",t.fillRect(0,d/2-14,c,28)),t.fillStyle=e.loading?"#cbd5e1":"rgba(148, 163, 184, 0.75)",t.textAlign="center",t.fillText(e.note,c/2,d/2+4),t.textAlign="start")}function wh(r,e,t){return e?.area_id===r.area_id?["rgba(56, 189, 248, 0.42)","#7dd3fc",1.5]:t?.area_id===r.area_id?r.is_ruin?["rgba(251, 191, 36, 0.45)","#fde68a",1.25]:["rgba(56, 189, 248, 0.34)","#bae6fd",1.25]:r.is_ruin?["rgba(245, 158, 11, 0.28)","rgba(251, 191, 36, 0.72)",1]:["rgba(45, 212, 191, 0.2)","rgba(45, 212, 191, 0.55)",1]}function js(r,e,t,{maxX:i,maxY:n}){let a=r.getBoundingClientRect();if(!a.width||!a.height)return null;let o=1+(e.clientX-a.left)/a.width*i,s=n-(e.clientY-a.top)/a.height*n,l=null;for(let c of t)c.is_default_space||o<c.min_x-2||o>c.max_x+2||s<c.min_y-2||s>c.max_y+2||(!l||c.width*c.height<l.width*l.height)&&(l=c);return l}function xc(r,e,t){return e.isLiveSnapshot?t?"same":"unknown":r.length?e.path&&r.some(i=>xh(i,e.path))?"same":"other":"unknown"}function xh(r,e){let[t,i]=[r,e].map(n=>"/"+n.trim().replace(/\\/g,"/").replace(/^(?:\.?\/)+/,"").toLowerCase());return t===i||t.split("/").length>2&&i.endsWith(t)||i.split("/").length>2&&t.endsWith(i)}function kc(r,e,t,i,n){let a=e.isLiveSnapshot?Math.max(1,e.liveOriginX||1):1,o=e.isLiveSnapshot?Math.max(1,e.liveOriginY||1):1,s=r.maxX>0?r.maxX:1024,l=r.maxY>0?r.maxY:1024,c=r.maxZ>0?r.maxZ:256;return{x:Math.max(1,Math.min(s,Math.round(t)+a-1)),y:Math.max(1,Math.min(l,Math.round(i)+o-1)),z:Math.max(1,Math.min(c,ba(r,e,n)))}}function ba({stationZ:r},e,t){return e.isLiveSnapshot&&typeof e.liveZ=="number"&&e.liveZ>=1?e.liveZ:r.length>0?r[Math.max(0,Math.min(r.length-1,Math.round(t)-1))]:t}function Sc(r,e,t,i){let n=r.stationZ.indexOf(t);return n>=0?n+1:t===ba(r,e,i)?i:t}function Mc(r,e,t){return e.length>0?e:Array.from({length:Math.max(1,r.maxZ)},(i,n)=>{let a=n+1,o=r.stationZ.includes(a);return{z:a,name:o?t(a):`Z${a}`,traits:o?["Station"]:[],is_station:o}})}var kh=1500,Sh=3e3,Tc=25e3,Mh=1e4,Th=5e3,Lh=250,ki=64,va=class{constructor(e,t){this.cb=e;this.signal=t;this.frame=new ma(t,(n,a)=>this.view.text(n,a)),t.addEventListener("abort",()=>{this.stopPolling(),this.stopBootTimer(),this.startAbort?.abort(),this.startAbort=null},{once:!0}),window.addEventListener("beforeunload",n=>{!this.attached||!this.paused||(n.preventDefault(),n.returnValue=this.view.text("leavePaused"))},{signal:t}),window.addEventListener("dmrun-studio-attach-instance",n=>{let{instanceId:a}=n.detail??{};typeof a=="string"&&a.trim()&&this.requestInstance(a.trim())},{signal:t});let i=document.documentElement.dataset.pendingLiveInstance?.trim()||Ph();i&&(delete document.documentElement.dataset.pendingLiveInstance,queueMicrotask(()=>{t.aborted||this.requestInstance(i)}))}cb;signal;frame;view;phase="idle";mode="";paused=!0;pauseKnown=!1;tick=0;url="";error="";logs=[];busy=!1;stopping=!1;gameOpen=!1;instanceId="";instanceName="";instances=[];wantedInstance="";address="http://127.0.0.1:8380";space={maxX:255,maxY:255,maxZ:1,stationZ:[]};currentMap=null;levels=[];snapshots=[];snapshot="";nextSnapshot=1;clients=[];player="";playersOpen=!1;tile=null;atoms=[];objectId=null;object=null;tileLoading=!1;objectLoading=!1;tileError="";missing=new Set;missed=0;sessionId="";startedMap="";wasReady=!1;pulledMaps=new WeakSet;following;tileSeq=0;inspectedDoc;inspectedRelation;inspectedLive;asked=!1;pendingInstance="";clientsInFlight=!1;clientsAskedAt=0;pollTimer=0;pollInFlight=!1;bootTimer=0;bootStartedAt=0;elapsed=0;startAbort=null;operation=0;get active(){return this.phase==="booting"||this.phase==="ready"}get ready(){return this.phase==="ready"}get lost(){return this.phase==="booting"&&this.wasReady}get attached(){return this.phase==="ready"&&this.mode==="attached"}get gameShown(){return this.gameOpen&&this.phase==="ready"&&!!this.url}get mapFiles(){return this.currentMap?.map_files?.filter(e=>!!e?.trim())??[]}relation(e=this.cb.getDoc()){let t=this.mapFiles;return xc(t.length||!this.startedMap?t:[this.startedMap],e,this.pulledMaps.has(e))}adopted(e){this.pulledMaps.add(e)}get ownPlayer(){if(!this.gameShown||!this.frame.joinsAs)return;let e=this.frame.joinsAs.toLowerCase();return this.clients.find(({ckey:t})=>t===e)}get zLevels(){return Mc(this.space,this.levels,e=>this.view.text("station",{z:e}))}get bootSeconds(){let e=this.bootStartedAt>0?Math.max(this.elapsed,Date.now()-this.bootStartedAt):this.elapsed;return Math.max(0,Math.floor(e/1e3))}get selectedClient(){return this.clients.find(({ckey:e})=>e===this.player)??null}get canControl(){return!this.busy&&!!this.url&&(!!this.player||this.mode==="managed"&&this.clients.length<=1)}look(){this.asked&&this.phase!=="idle"||Z.demo||(this.asked=!0,this.fetchStatus(!0))}requestInstance(e){let t=e.trim();if(!(!t||this.signal.aborted)&&(document.documentElement.dataset.pendingLiveInstance===t&&delete document.documentElement.dataset.pendingLiveInstance,this.wantedInstance=t,this.view.open(),!Z.demo)){if(this.phase==="ready"&&this.instanceId===t){this.pendingInstance="";return}if(!this.asked){this.pendingInstance=t,this.asked=!0,this.fetchStatus(!0);return}if(this.pollInFlight){this.pendingInstance=t;return}this.pendingInstance="",this.attachInstance(t)}}startManaged(){let e=this.cb.getDoc(),t=this.cb.getIndex()?.dme;return this.begin({...t?{dme:t}:{},...e.path?{map_path:e.path}:{},start_paused:!0},{state:"booting"},"started","startTimeout")}async attachInstance(e){if(this.busy||this.stopping||this.refusesDemo())return;let t=(e??this.wantedInstance??this.instances[0]?.id??"").trim();if(!t)return N(this.view.text("addressMissing"),!0);await this.begin({instance_id:t},{state:"ready"},"attached","attachTimeout")}async attachAddress(e,t){if(this.busy||this.stopping||this.refusesDemo())return;let i=e.trim(),n=t.trim();if(!i)return N(this.view.text("addressMissing"),!0);await this.begin({target_url:i,...n?{admin_token:n}:{}},{state:"ready",http_url:i},"attached","attachTimeout")}refusesDemo(){return Z.demo&&N(this.view.text("demo"),!0),!!Z.demo}async begin(e,t,i,n){if(this.busy||this.stopping||this.refusesDemo()||this.active&&!await this.view.ask({do:"replace"})||this.busy||this.stopping||this.signal.aborted)return;let a=++this.operation;this.forget();let o=this.timedSignal(Tc);this.startAbort=o.controller,this.busy=!0,this.error="",this.logs=[],this.bootStartedAt=Date.now(),this.elapsed=0,this.phase="booting",this.view.begins?.(),this.startBootTimer(),this.view.drawControls(),this.cb.onStateChanged();try{let s=await Z.request("atelier/live/start",{method:"POST",body:e,signal:o.controller.signal});if(this.signal.aborted||a!==this.operation)return;this.applyStatus(s??t),this.active&&(this.startPolling(),N(this.view.text(i)))}catch(s){if(this.signal.aborted||a!==this.operation)return;this.phase="error",this.error=o.isTimedOut()?this.view.text(n,{n:Math.round(Tc/1e3)}):s.message||this.view.text("startFailed"),this.stopPolling(),this.stopBootTimer(),N(this.error,!0)}finally{o.cleanup(),this.startAbort===o.controller&&(this.startAbort=null),a===this.operation&&(this.busy=!1,this.view.drawControls(),this.view.drawObjects(),this.cb.onStateChanged())}}dismissError(){this.phase="idle",this.error="",this.view.drawControls(),this.cb.onStateChanged()}async stop(){if(this.stopping||!await this.view.ask({do:"end"})||this.stopping)return;this.operation++,this.stopping=!0,this.stopPolling(),this.stopBootTimer(),this.startAbort?.abort(),this.startAbort=null,this.busy=!0,this.view.drawControls();let e=this.timedSignal(Mh),{signal:t}=e.controller,i=!1;try{if(!Z.demo){if(this.attached&&this.paused)try{await Z.request("atelier/live/resume",{method:"POST",body:{},signal:t}),this.paused=!1,N(this.view.text("resumedBeforeDetach"))}catch{}await Z.request("atelier/live/stop",{method:"POST",body:{},signal:t})}i=!0}catch(n){e.isTimedOut()||this.fail(n)}finally{e.cleanup(),this.stopping=this.busy=!1,this.reset(),this.view.drawControls(),this.view.drawObjects(),this.cb.onStateChanged(),this.view.ended(i)}}reset(){this.phase="idle",this.paused=!0,this.tick=0,this.bootStartedAt=0,this.elapsed=0,this.url="",this.frame.clear(),this.logs=[],this.space.stationZ=[],this.currentMap=null,this.levels=[],this.error="",this.closeGame(),this.forgetTile(),this.forget()}forgetTile(){this.atoms=[],this.objectId=null,this.object=null}forget(){this.wasReady=this.pauseKnown=!1,this.startedMap="",this.missed=0,this.missing.clear(),this.pulledMaps=new WeakSet,this.tileSeq++,this.inspectedDoc=this.inspectedRelation=this.inspectedLive=void 0}showGame(e){this.gameOpen=e&&this.phase==="ready"&&!!this.url,this.view.drawGame(),this.gameOpen&&this.frame.show(this.url),this.view.drawControls(),this.cb.onStateChanged()}closeGame(){this.gameOpen&&(this.gameOpen=!1,this.view.drawGame())}async fetchStatus(e=!1){if(this.pollInFlight||this.signal.aborted||Z.demo)return;let t=this.operation;this.pollInFlight=!0;try{let i=await Z.request("atelier/live/status",{signal:this.signal});if(this.signal.aborted||t!==this.operation)return;this.missed=0,this.applyStatus(i??{})}catch(i){if(this.signal.aborted||t!==this.operation||(this.missed++,this.view.drawConnection?.(),e))return;let{status:n}=i;(n===404||n===501)&&this.stopPolling()}finally{this.pollInFlight=!1}}applyStatus(e){let t=(e.state??e.status??"").toLowerCase(),i={phase:this.phase,key:this.drawnKey(),relation:this.relation()},n=t==="idle"||e.active===!1;Array.isArray(e.studio_instances)&&this.takeInstances(e.studio_instances),e.mode==="attached"||e.mode==="managed"?this.mode=e.mode:n&&(this.mode=""),typeof e.instance_id=="string"?this.instanceId=e.instance_id:n&&(this.instanceId=""),typeof e.instance_name=="string"?this.instanceName=e.instance_name:n&&(this.instanceName=""),typeof e.session_id=="string"&&(this.sessionId=e.session_id),typeof e.map_path=="string"&&e.mode==="managed"&&(this.startedMap=e.map_path);let a=e.boot_logs??e.logs;if(Array.isArray(a)&&(this.logs=a.slice(-200)),t==="exited"){let{exit_code:c}=e;this.end("error",e.error||(c!=null?this.view.text("exited",{code:c}):this.view.text("startFailed")))}else t==="error"||t==="failed"||e.error?this.end("error",e.error||this.view.text("startFailed")):t==="starting"||t==="booting"||t==="compiling"?(this.phase="booting",this.error="",typeof e.elapsed_ms=="number"&&Number.isFinite(e.elapsed_ms)&&e.elapsed_ms>=0?(this.elapsed=e.elapsed_ms,this.bootStartedAt=Date.now()-e.elapsed_ms):this.bootStartedAt||(this.bootStartedAt=Date.now()),this.startPolling(),this.startBootTimer()):t==="ready"||t==="paused"||t==="running"||e.active===!0?(this.phase="ready",this.wasReady=!0,this.error="",this.stopBootTimer(),this.bootStartedAt=0,this.elapsed=0,this.startPolling()):this.end("idle","");typeof e.paused=="boolean"?this.paused=e.paused:t==="paused"?this.paused=!0:(t==="running"||e.running===!0)&&(this.paused=!1),(typeof e.paused=="boolean"||t==="paused"||t==="running")&&(this.pauseKnown=!0),this.takeTick(e);let o=this.instances.find(({id:c,base_url:d})=>this.instanceId&&c===this.instanceId||e.http_url&&d&&Cc(d)===Cc(e.http_url)),s=Os(e,o);s?this.url=s:this.phase==="idle"&&(this.url="",this.frame.clear());let l=e.snapshots??e.checkpoints;if(Array.isArray(l)&&(this.snapshots=l,l.length>0&&!l.includes(this.snapshot)&&(this.snapshot=l[l.length-1])),this.takeWorld(e),this.gameOpen&&this.phase==="ready"&&this.url&&this.frame.show(this.url),(this.phase==="idle"||this.phase==="error")&&(this.clients=[],this.player="",this.playersOpen=!1),i.phase!=="ready"&&this.phase==="ready"){let c=this.cb.getSelectedTile();c&&this.inspectTile(c.x,c.y),this.refreshClients(!0)}else if(this.phase==="ready"&&i.relation!==this.relation()){let c=this.cb.getSelectedTile()??this.tile;c&&this.inspectTile(c.x,c.y)}this.view.drawControls(i.phase!==this.phase||i.key!==this.drawnKey()),(i.phase!==this.phase||i.relation!==this.relation())&&(this.view.drawObjects(),i.phase!==this.phase&&this.cb.onStateChanged()),this.attachPending()}drawnKey(){return[this.url,this.currentMap?.name??"",this.relation(),this.levels.length,this.space.maxZ,...this.instances.map(({id:e,name:t})=>`${e}:${t}`)].join("|")}takeInstances(e){this.instances=e.filter(t=>!!t?.id),this.instances.length&&(this.instances.some(({id:t})=>t===this.wantedInstance)||(this.wantedInstance=this.instances[0].id),this.address==="http://127.0.0.1:8380"&&(this.address=this.instances[0].base_url||this.address))}takeTick(e){let t=e.tick??e.ticks??e.tick_count;typeof t=="number"&&Number.isFinite(t)&&(this.tick=t)}takeWorld(e){let{space:t}=this,i=this.phase==="idle";Array.isArray(e.station_z_levels)?t.stationZ=e.station_z_levels.map(Number).filter(n=>Number.isFinite(n)&&n>=1):i&&(t.stationZ=[]),t.maxX=ga(e.maxx??e.world_maxx)??t.maxX,t.maxY=ga(e.maxy??e.world_maxy)??t.maxY,t.maxZ=ga(e.maxz??e.world_maxz)??t.maxZ,e.current_map&&typeof e.current_map=="object"?this.currentMap=e.current_map:i&&(this.currentMap=null),Array.isArray(e.z_levels)&&e.z_levels.length>0?this.levels=e.z_levels.filter(n=>n&&ga(n.z)).map(n=>({z:Math.floor(n.z),name:String(n.name||`Z${n.z}`),traits:Array.isArray(n.traits)?n.traits.map(String):[],is_station:!!n.is_station})):i&&(this.levels=[])}end(e,t){this.phase=e,this.wasReady=!1,this.error=t,this.stopPolling(),this.stopBootTimer(),this.bootStartedAt=0,this.elapsed=0,this.closeGame()}attachPending(){if(!this.pendingInstance||Z.demo||this.signal.aborted)return;let e=this.pendingInstance;this.pendingInstance="",!(this.phase==="ready"&&this.instanceId===e)&&(this.wantedInstance=e,this.attachInstance(e))}startPolling(){this.pollTimer||this.signal.aborted||(this.pollTimer=window.setInterval(()=>{if(this.signal.aborted||!this.active)return this.stopPolling();this.fetchStatus(!1),this.phase==="ready"&&Date.now()-this.clientsAskedAt>=Sh&&this.refreshClients(!1)},kh))}stopPolling(){clearInterval(this.pollTimer),this.pollTimer=0}startBootTimer(){this.bootTimer||this.signal.aborted||(this.bootTimer=window.setInterval(()=>{if(this.signal.aborted||this.phase!=="booting")return this.stopBootTimer();this.view.drawBoot()},1e3))}stopBootTimer(){clearInterval(this.bootTimer),this.bootTimer=0}timedSignal(e){let t=new AbortController,i=!1,n=()=>t.abort();this.signal.aborted?t.abort():this.signal.addEventListener("abort",n,{once:!0});let a=window.setTimeout(()=>{i=!0,t.abort()},e);return{controller:t,isTimedOut:()=>i,cleanup:()=>{clearTimeout(a),this.signal.removeEventListener("abort",n)}}}async togglePause(){let e=!this.paused;e&&!await this.mayPause({do:"pause"})||await this.post(e?"pause":"resume")&&(this.paused=e,this.view.drawControls())}async step(e){!await this.mayPause({do:"step",ticks:e})||!await this.post("step",{ticks:e})||(this.paused=!0,await this.fetchStatus(!0),this.inspectAgain())}async mayPause(e){return!this.attached||this.paused||this.view.ask(e)}async saveCheckpoint(e){let t=e.trim()||`pre-test-${this.nextSnapshot++}`;return await this.post("snapshot/save",{name:t},this.view.text("checkpointSaved",{name:t}))?(this.snapshots.includes(t)||(this.snapshots=[...this.snapshots,t]),this.snapshot=t,!0):!1}async rewind(e=this.snapshot||this.snapshots[this.snapshots.length-1]){if(!e)return N(this.view.text("noCheckpoint"),!0);await this.view.ask({do:"rewind",name:e})&&await this.post("snapshot/restore",{name:e},this.view.text("rewound",{name:e}))&&(this.paused=!0,this.view.rewound?.(e),await this.fetchStatus(!0),this.inspectAgain())}async push(){let e=this.editsToPush();if(e.length===0)return N(this.view.text("nothingToPush"));await this.send(e)}async send(e,t=!1){let i=e.map(a=>({...a,...this.toLive(a.x,a.y,a.z),...a.repeat&&{repeat:a.repeat.map(([o,s,l])=>{let c=this.toLive(o,s,l);return[c.x,c.y,c.z]})}})),n=await this.post("patch",{edits:i},t?void 0:this.view.text("pushed",{n:i.length}));return n&&this.inspectAgain(),n}editsToPush(){let e=this.cb.getDoc(),t=e.buildDiffEdits(!1);if(t.length>0)return t;let i=this.cb.getSelectedTile(),n=this.cb.getSelectionRect()??(i&&{...i,width:1,height:1});if(!n)return[];for(let a=0;a<Math.min(ki,n.height);a++)for(let o=0;o<Math.min(ki,n.width);o++){let s=n.x+o,l=n.y+a,c=e.getStack(s,l);c&&t.push({x:s,y:l,z:e.z,stack:c.map(le)})}return t}async post(e,t={},i){if(this.busy||this.signal.aborted)return!1;this.busy=!0,this.view.drawControls();try{let n=await Z.request("atelier/live/"+e,{method:"POST",body:t,signal:this.signal});return this.signal.aborted?!1:(n&&typeof n=="object"&&(typeof n.paused=="boolean"&&(this.paused=n.paused),this.takeTick(n),Array.isArray(n.snapshots)&&(this.snapshots=n.snapshots)),i&&N(i),!0)}catch(n){return this.fail(n),!1}finally{this.busy=!1,this.view.drawControls()}}async openServerMap(){let[e]=this.mapFiles;if(!e||!this.cb.onOpenWorkspaceMap)return N(this.view.text("noMapReported"),!0);try{await this.cb.onOpenWorkspaceMap(e)}catch(t){this.fail(t)}}async areas(e){let t=await Z.request("atelier/live/areas",{query:{z:e},signal:this.signal});return Array.isArray(t?.areas)?t.areas:[]}async capture(e){let t=Math.max(1,this.space.maxX),i=Math.max(1,this.space.maxY),n=Math.max(1,Math.min(t,Math.round(e.x))),a=Math.max(1,Math.min(i,Math.round(e.y))),o=Math.max(1,Math.min(t-n+1,Math.round(e.width))),s=Math.max(1,Math.min(i-a+1,Math.round(e.height))),l=new Array(o*s).fill(null),c=[];for(let h=0;h<s;h+=ki)for(let f=0;f<o;f+=ki)c.push({x:n+f,y:a+h,width:Math.min(ki,o-f),height:Math.min(ki,s-h)});let d=0;for(let[h,f]of c.entries()){if(this.signal.aborted||e.signal.aborted)throw new Error(this.view.text("cancel"));e.onProgress(h,c.length);let b=await Z.request("atelier/live/capture",{method:"POST",body:{x:f.x,y:f.y,z:e.z,width:f.width,height:f.height,...e.stripRuntimeNoise&&{strip_runtime_noise:!0}},signal:e.signal}),x=Array.isArray(b?.tiles)?b.tiles:Array.isArray(b?.edits)?b.edits:[];for(let k of x){if(!k||Array.isArray(k)||typeof k!="object"||!("stack"in k))continue;let{x:T,y:v,stack:L}=k,_=Math.round(Number(T))-n,y=Math.round(Number(v))-a;if(!(_>=0&&_<o&&y>=0&&y<s))continue;let w=(Array.isArray(L)?L:[]).map(bc).filter(E=>E!==null);w.length&&(l[y*o+_]=w,d++)}e.onProgress(h+1,c.length)}return{tiles:l,captured:d}}toLive(e,t,i){return kc(this.space,this.cb.getDoc(),e,t,i)}toLiveZ(e){return ba(this.space,this.cb.getDoc(),e)}toMapZ(e,t){return Sc(this.space,this.cb.getDoc(),e,t)}async refreshClients(e=!1){if(!(this.phase!=="ready"||Z.demo||this.signal.aborted||this.clientsInFlight&&!e)){this.clientsInFlight=!0,this.clientsAskedAt=Date.now();try{let t=await Z.request("atelier/live/clients",{signal:this.signal});if(this.signal.aborted||this.phase!=="ready")return;let i=Pc(this.clients);this.clients=Array.isArray(t?.clients)?t.clients:[],this.selectedClient||(this.player=this.mode==="managed"&&this.clients.length===1?this.clients[0].ckey:""),this.view.drawPlayers(i!==Pc(this.clients)),this.missing.delete("players")}catch(t){this.noteMissing("players",t)}finally{this.clientsInFlight=!1}}}noteMissing(e,t){let{status:i}=t;return i!==404&&i!==405&&i!==501?!1:(this.missing.add(e),this.view.drawConnection?.(),!0)}locate(){let e=this.selectedClient;if(!e)return N(this.view.text("pickToLocate"),!0);let t=e.key||e.ckey,{x:i,y:n,z:a}=e;if(typeof i!="number"||typeof n!="number"||typeof a!="number")return N(this.view.text("notOnTile",{who:t}),!0);let o=this.cb.getDoc(),s=o.isLiveSnapshot?Math.max(1,o.liveOriginX||1):1,l=o.isLiveSnapshot?Math.max(1,o.liveOriginY||1):1;if(o.isLiveSnapshot){let b=s+o.width-1,x=l+o.height-1,k=o.liveZ??1;if(a!==k||i<s||i>b||n<l||n>x)return N(this.view.text("outsideSnapshot",{who:t,x:i,y:n,z:a,x1:s,x2:b,y1:l,y2:x,liveZ:k}),!0)}let c=o.zLevels.length>0?Math.max(...o.zLevels):1,d=o.isLiveSnapshot?1:Math.max(1,Math.min(c,this.toMapZ(a,o.z))),h=Math.max(1,Math.min(o.width,Math.round(i)-s+1)),f=Math.max(1,Math.min(o.height,Math.round(n)-l+1));this.cb.onJumpToTile?.(h,f,d),this.inspectTile(h,f,d),N(this.view.text("located",{who:t,x:i,y:n,z:a}))}control(e){let t=this.controlTarget(),i=!this.cb.getDoc().isLiveSnapshot&&this.space.stationZ.length===0;return this.invoke({action:e,...t,...i?{relative_z:!0}:{},resume:e!=="teleport"},this.view.text(e),n=>this.view.text(`${e}Done`,{path:n.mob_path||"/mob",x:n.x??t.x,y:n.y??t.y,z:n.z??t.z}))}async follow(e,t,i){if(this.following){this.following.wanted={x:e,y:t,z:i};return}let n=this.ownPlayer;if(!n||this.busy||this.signal.aborted||this.relation()==="other")return;let a=this.following={};try{let o=!this.cb.getDoc().isLiveSnapshot&&this.space.stationZ.length===0;await Z.request("atelier/live/control",{method:"POST",signal:this.signal,body:{action:"teleport",ckey:n.ckey,...this.toLive(e,t,i),...o?{relative_z:!0}:{},resume:!1}})}catch{}finally{this.following=void 0}a.wanted&&await this.follow(a.wanted.x,a.wanted.y,a.wanted.z)}controlTarget(){let e=this.cb.getDoc(),{x:t,y:i,z:n}=this.targetTile();return this.toLive(Math.max(1,Math.min(e.width,Math.round(t))),Math.max(1,Math.min(e.height,Math.round(i))),n||e.z)}targetTile(){if(this.cb.getControlTargetTile)return this.cb.getControlTargetTile();let{z:e}=this.cb.getDoc(),t=this.cb.getSelectedTile();if(t&&(this.cb.isSelectedTileExplicit?.()??!0))return{...t,z:e};let i=this.cb.getViewportCaptureBounds();return{x:i.x+Math.max(0,i.width-1)/2,y:i.y+Math.max(0,i.height-1)/2,z:i.z}}async possess(e){let t=Number(e);Number.isFinite(t)&&await this.invoke({action:"possess",mob_id:t,resume:!0},this.view.text("possess"),i=>this.view.text("possessDone",{id:i.mob_id??t,path:i.mob_path||"/mob"}))}async invoke(e,t,i){if(this.busy||this.signal.aborted||this.phase!=="ready")return;let n=this.player||(this.mode==="managed"&&this.clients.length<=1?this.clients[0]?.ckey??"":void 0);if(n===void 0)return this.askForPlayer("pickPlayer");let a=n?{...e,ckey:n}:e,o=async()=>{let s=await Z.request("atelier/live/control",{method:"POST",body:a,signal:this.signal})??{};this.signal.aborted||(typeof s.paused=="boolean"&&(this.paused=s.paused),N(i(s)),this.frame.focus(()=>this.gameOpen),this.inspectAgain(),this.refreshClients(!0))};this.frame.loadedUrl&&!this.gameOpen&&this.url&&this.showGame(!0),this.busy=!0,this.view.drawControls(),this.view.drawObjects();try{await o()}catch(s){if(this.signal.aborted)return;Lc(s,400,"target_client_required")?this.askForPlayer("manyPlayers"):Lc(s,409,"no_connected_client")&&this.mode==="managed"?await this.controlOnceConnected(o,t):this.fail(s)}finally{this.busy=!1,this.view.drawControls(),this.view.drawObjects()}}askForPlayer(e){this.playersOpen=!0,this.refreshClients(!0),this.view.askForPlayer(),N(this.view.text(e),!0)}async controlOnceConnected(e,t){let i=wi()&&!!this.url;i?this.openNativeWindow():(this.url&&!this.gameOpen&&this.showGame(!0),N(this.view.text("waitingForClient")));let n=await this.clientConnected(i?12e3:Th);if(!this.signal.aborted){if(!n)return N(this.view.text("noClientYet",{action:t}),!0);try{await e()}catch(a){this.fail(a)}}}async clientConnected(e){let t=Date.now()+e;for(;!this.signal.aborted&&Date.now()<t;){try{let i=await Z.request("atelier/live/clients",{signal:this.signal});if(Array.isArray(i?.clients)&&i.clients.length>0)return!0}catch{}await new Promise(i=>{let n=window.setTimeout(i,Lh);this.signal.addEventListener("abort",()=>{clearTimeout(n),i()},{once:!0})})}return!1}openNativeWindow(){if(!this.url||!wi())return;if(xi(this.url))return N(this.view.text("nativeNoAddress"),!0);let e=wn();window.parent.postMessage({type:"dmrun:open-native-game",url:this.url,title:this.instanceName||"DMRun Live Mapping",...e?{}:{playerName:"Mapper"}},window.location.origin),N(this.view.text("nativeOpened",{name:e?this.instanceName||this.url:"Mapper"}))}documentChanged(){let e=this.cb.getSelectedTile()??this.tile;e?this.selectTile(e):this.view.drawObjects()}selectTile(e){if(!e)return;let t=this.cb.getDoc(),{z:i}=t,n=this.relation(t),a=this.toLive(e.x,e.y,i),o=this.tile?.x!==e.x||this.tile.y!==e.y||this.tile.z!==i||this.inspectedDoc!==t||this.inspectedRelation!==n||this.inspectedLive?.x!==a.x||this.inspectedLive?.y!==a.y||this.inspectedLive?.z!==a.z;this.tile={x:e.x,y:e.y,z:i},o&&(this.phase==="ready"?this.inspectTile(e.x,e.y,i):this.view.drawObjects())}inspectAgain(){this.tile&&this.inspectTile(this.tile.x,this.tile.y,this.tile.z)}async inspectTile(e,t,i=this.cb.getDoc().z){let n=this.cb.getDoc(),a=this.relation(n),o=this.toLive(e,t,i),s=++this.tileSeq;if(this.tile={x:e,y:t,z:i},this.phase!=="ready")return this.view.drawObjects();if(this.inspectedDoc=n,this.inspectedRelation=a,this.inspectedLive=o,this.view.onlyItsMap&&a==="other")return this.forgetTile(),this.tileLoading=!1,this.tileError="",this.view.drawObjects();this.tileLoading=!0,this.tileError="",this.view.drawObjects();try{let l=await Z.request("atelier/live/vv/tile",{query:{...o},signal:this.signal});if(this.signal.aborted||s!==this.tileSeq||this.cb.getDoc()!==n||this.relation(n)!==a||this.tile?.x!==e||this.tile.y!==t||this.tile.z!==i)return;this.missing.delete("objects"),this.atoms=gc(l);let d=this.objectId&&this.atoms.some(({id:h})=>String(h)===this.objectId)?this.objectId:this.atoms.length?String(this.atoms[0].id):null;this.objectId=d,d?this.inspectObject(d):this.object=null}catch(l){if(this.signal.aborted||s!==this.tileSeq)return;this.noteMissing("objects",l),this.tileError=l.message||this.view.text("error"),this.forgetTile()}finally{s===this.tileSeq&&(this.tileLoading=!1,this.view.drawObjects())}}async inspectObject(e){let t=this.objectId=String(e);if(this.phase==="ready"){this.objectLoading=!0,this.view.drawObjects();try{let i=await Z.request("atelier/live/vv/obj",{query:{id:t},signal:this.signal});if(this.signal.aborted||this.objectId!==t)return;this.object=vc(i)}catch(i){this.fail(i)}finally{this.objectLoading=!1,this.view.drawObjects()}}}async setVariable(e,t,i){let n=t.trim();if(n)try{if(await Z.request("atelier/live/vv/set",{method:"POST",body:{id:_c(e),var:n,value:i},signal:this.signal}),this.signal.aborted)return;N(this.view.text("varSet",{name:n,value:i})),await this.inspectObject(e)}catch(a){this.fail(a)}}async spawnBrush(){if(!this.tile)return;let{path:e,vars:t}=this.cb.getActiveBrush(),{x:i,y:n,z:a}=this.tile;try{if(await Z.request("atelier/live/vv/spawn",{method:"POST",body:{path:e,...this.toLive(i,n,a),...t.length?{vars:t}:{}},signal:this.signal}),this.signal.aborted)return;N(this.view.text("spawned",{path:e})),await this.inspectTile(this.tile.x,this.tile.y,this.tile.z)}catch(o){this.fail(o)}}async deleteObject(e){if(await this.view.ask({do:"delete",id:String(e)}))try{if(await Z.request("atelier/live/vv/delete",{method:"POST",body:{id:_c(e)},signal:this.signal}),this.signal.aborted)return;this.objectId===String(e)&&(this.objectId=null,this.object=null),N(this.view.text("deleted",{id:e})),this.tile&&await this.inspectTile(this.tile.x,this.tile.y,this.tile.z)}catch(t){this.fail(t)}}fail(e){this.signal.aborted||N(e.message||this.view.text("error"),!0)}};function Ph(){try{return new URLSearchParams(window.location.search).get("instance")?.trim()||""}catch{return""}}function Lc(r,e,t){return!r||typeof r!="object"?!1:r.status===e&&(r instanceof Error?r.message:String(r)).includes(t)}function Pc(r){return r.map(e=>`${e.ckey}:${e.mob_id??""}:${e.x??""},${e.y??""},${e.z??""}`).join("|")}function ga(r){return typeof r=="number"&&Number.isFinite(r)&&r>=1?Math.floor(r):void 0}function _c(r){return typeof r=="string"&&/^\d+$/.test(r)?Number(r):r}var Cc=r=>r.replace(/\/+$/,"").toLowerCase();function ya(r,e="ruin_area"){if(r.busy||r.signal.aborted||r.phase!=="ready")return;r.refreshClients(!1);let{space:t}=r,i=r.cb.getDoc(),n=r.zLevels,a=(Y,re)=>r.view.text(Y,re),o=_h(r),s={x1:o.x,x2:o.x+o.width-1,y1:o.y,y2:o.y+o.height-1},l=r.toLiveZ(i.z),c=n.some(Y=>Y.z===l)?l:n[0]?.z??1,d=e,h="virtual",f=!1,b=64,x=2,k=null,T=null,v=[],L=!1,_="",y="",w=null,E={w:t.maxX,h:t.maxY,n:t.maxZ},M=u("div","wb-pull-banner",u("span","wb-pull-banner-title",r.currentMap?.name?a("pullFromMap",{name:r.currentMap.name,...E}):a("pullFromServer",{name:r.instanceName||r.instanceId||"Live",...E})),...r.currentMap?.map_path?[u("span","mono muted wb-pull-banner-path",r.currentMap.map_path)]:[]),C=u("canvas","wb-pull-preview-canvas");C.width=C.height=256;let A=u("div","wb-pull-preview-caption mono muted",a("pullPreviewHint")),$=Bt(n.map(Y=>[String(Y.z),`Z${Y.z} · ${Y.name}${Y.traits?.length?` [${Y.traits.slice(0,3).join(", ")}]`:""}`]),String(c));$.className="mono";let z=Bt([["ruin_area",a("pullByArea")],["full_z",a("pullLevel",E)],["around_player",a("pullPlayer")],["viewport",a("pullView",s)]],d),O=Bt([["debug",a("pullKeepAll")],["mapping",a("pullStrip")]],"debug");O.onchange=()=>f=O.value==="mapping";let j=Bt([["virtual",a("pullToSnapshot")],["current",a("pullToMap")]],h);j.onchange=()=>{h=j.value==="current"?"current":"virtual",Ke()};let ae=te("","search");ae.placeholder=a("pullFilterAreas");let Q=Bt([["0",a("pullPadNone")],["2",a("pullPad",{n:2})],["4",a("pullPad",{n:4})]],"2");Q.onchange=()=>{x=Number(Q.value)||0,Ke()};let J=sr("","↻"),pe=u("div","wb-pull-area-list"),Ie=u("div","wb-pull-section",yt(ae,Q,J),pe),he=u("select","mono"),ie=Bt([["32","32×32"],["64","64×64"],["96","96×96"]],"64");ie.onchange=()=>{b=Number(ie.value)||64,Ke()},he.onchange=()=>{jt(),Ke()};let ee=u("div","wb-pull-section",yt(tt(a("pullPlayerLabel"),he),tt(a("pullSizeLabel"),ie))),fe=u("div","wb-pull-summary mono"),F=u("div","wb-pull-progress-fill"),se=u("span","mono"),ue=u("div","wb-pull-progress",u("div","wb-pull-progress-track",F),se);ue.hidden=!0;let ke=sr("primary",a("pullStart")),Re=sr("",a("cancel"));gt(),$.onchange=()=>{c=Number($.value)||1,rt()},z.onchange=()=>{ze(z.value),!v.length&&!L&&!_&&rt()},ae.oninput=()=>{y=ae.value,Ee()},J.onclick=()=>{rt()},C.onmousemove=Y=>{let re=js(C,Y,v,t);re?.area_id!==T?.area_id&&(T=re,Le()),C.style.cursor=re?"pointer":"default",A.textContent=re?`${re.is_ruin?a("pullRuinMark"):""}${re.name} (${re.min_x}..${re.max_x}, ${re.min_y}..${re.max_y})`:a("pullPreviewHint")},C.onmouseleave=()=>{T&&(T=null,Le())},C.onclick=Y=>{let re=js(C,Y,v,t);re&&(k=re,d!=="ruin_area"&&ze("ruin_area"),Ee(),Ke())};let Te=zt(a("pullTitle"),u("div","wb-pull-modal stack",M,yt(tt(a("pullLevelLabel"),$),tt(a("pullScopeLabel"),z)),u("div","wb-pull-body",u("div","wb-pull-controls stack",Ie,ee),u("div","wb-pull-preview-wrap",C,A)),yt(tt(a("pullFilterLabel"),O),tt(a("pullTargetLabel"),j)),fe,ue,yt(Re,ke)));Te.classList.add("wb-dialog","wb-pull-dialog"),Re.onclick=()=>{w?.abort(),Te.close()},Te.addEventListener("close",()=>w?.abort()),ke.onclick=pt,ze(d),rt();function ze(Y){d=z.value=Y,Ie.hidden=d!=="ruin_area",ee.hidden=d!=="around_player",$.disabled=d==="around_player",(d==="full_z"||d==="ruin_area")&&(h=j.value="virtual"),d==="around_player"&&(gt(),jt()),Ke()}function gt(){let Y=he.value||r.player;if(he.replaceChildren(),!r.clients.length){he.add(new Option(a("pullNoPlayers"),""));return}for(let re of r.clients){let $e=Ac(re)?` (${re.x}, ${re.y}, Z${re.z})`:"";he.add(new Option(`${re.key||re.ckey}${re.mob_name?` · ${re.mob_name}`:""}${$e}`,re.ckey))}he.value=r.clients.some(({ckey:re})=>re===Y)?Y:r.clients[0].ckey}function jt(){let Y=W()?.z;typeof Y!="number"||Y<1||(c=Y,$.value=String(c))}function W(){return r.clients.find(({ckey:Y})=>Y===he.value)}function _t(){return Ch(t,d,{z:c,level:n.find(Y=>Y.z===c)?.name??`Z${c}`,view:o,area:k,pad:x,player:W(),playerSize:b})}function Ke(){let Y=_t();if(!Y){fe.textContent=a("pullPickFirst"),ke.disabled=!0,Le();return}let re=Eh(Y,i),$e=j.querySelector('option[value="current"]');$e&&($e.disabled=!re),!re&&h==="current"&&(h=j.value="virtual");let vt=Math.ceil(Y.width/ki)*Math.ceil(Y.height/ki);fe.textContent=a("pullSummary",{...Ec(Y),z:Y.z,w:Y.width,h:Y.height,n:vt,s:vt>1?"s":""}),ke.disabled=!!w,Le()}function Le(){wc(C,{space:t,areas:v,area:k,hovered:T,clients:r.clients,z:c,level:n.find(Y=>Y.z===c)?.name,rect:_t(),note:L?a("pullScanning"):_?"":a("pullNoAreas"),loading:L})}function Ee(){if(L)return pe.replaceChildren(Oe(a("pullScanningList")));if(_){let $e=(vt,ve)=>{let Ge=sr("wb-mini-btn",a(vt));return Ge.onclick=()=>ze(ve),Ge};return pe.replaceChildren(u("div","wb-pull-area-err muted",_),yt($e("pullUseLevel","full_z"),$e("pullUsePlayer","around_player")))}let Y=y.trim().toLowerCase(),re=v.filter(({name:$e,path:vt,is_default_space:ve})=>Y?$e.toLowerCase().includes(Y)||vt.toLowerCase().includes(Y):!ve);if(!re.length)return pe.replaceChildren(Oe(a(Y?"pullNoMatch":"pullNoAreasList")));pe.replaceChildren(...re.slice(0,160).map(U))}function U(Y){let re=sr(`wb-pull-area-item ${k?.area_id===Y.area_id?"is-selected":""}`,u("div","wb-pull-area-top",Y.is_ruin?u("span","wb-pull-ruin-tag",a("pullRuin")):null,u("strong","",Y.name),u("span","wb-pull-area-dim mono",`${Y.width}×${Y.height} · ${a("pullTiles",{n:Y.tile_count})}`)),u("div","wb-pull-area-sub mono muted",`${Y.path}  (${Y.min_x}..${Y.max_x}, ${Y.min_y}..${Y.max_y})`));return re.onclick=()=>{k=Y,Ee(),Ke()},re}async function rt(){L=!0,_="",v=[],k=null,Ee(),Ke();try{if(v=await r.areas(c),r.signal.aborted)return;k=v.find(Y=>!Y.is_default_space)??v[0]??null}catch(Y){if(r.signal.aborted)return;let{status:re,message:$e}=Y;_=re===404||re===405||/POST required/i.test($e??"")?a("pullOldServer"):$e||a("error")}finally{L=!1,Ee(),Ke()}}async function pt(){let Y=_t();if(!Y||w)return;let re=w=new AbortController;r.busy=!0,ke.disabled=!0,ue.hidden=!1,F.style.width="0%",se.textContent=a("pullStarting"),r.view.drawControls();try{let{tiles:$e,captured:vt}=await r.capture({...Y,stripRuntimeNoise:f,signal:re.signal,onProgress(ve,Ge){let ht=Ge>0?Math.round(ve/Ge*100):100;F.style.width=`${ht}%`,se.textContent=a("pullProgress",{done:ve,total:Ge,pct:ht})}});if(r.signal.aborted||re.signal.aborted)return;if(h==="virtual"&&r.cb.onAdoptVirtualDoc){let ve=Ah(Y,$e,n.find(Ge=>Ge.z===Y.z)?.name);r.adopted(ve),await r.cb.onAdoptVirtualDoc(ve),N(a("pulledSnapshot",{z:Y.z,w:Y.width,h:Y.height,n:vt}))}else{let ve=r.toMapZ(Y.z,i.z),Ge=Ih(i,Y,$e,ve);r.view.pulled?.(i,{...Y,z:ve}),Ge>0&&r.cb.onDocMutated(),N(a("pulledTiles",{n:Ge,...Ec(Y),z:Y.z}))}Te.close()}catch($e){re.signal.aborted||r.fail($e)}finally{r.busy=!1,w=null,ue.hidden=!0,ke.disabled=!1,r.view.drawControls()}}}function _h(r){let e=r.cb.getViewportCaptureBounds(),{x:t,y:i}=r.toLive(e.x,e.y,e.z||r.cb.getDoc().z);return{x:t,y:i,width:Math.max(1,Math.min(r.space.maxX-t+1,Math.round(e.width))),height:Math.max(1,Math.min(r.space.maxY-i+1,Math.round(e.height)))}}function Ch({maxX:r,maxY:e},t,{z:i,level:n,view:a,area:o,pad:s,player:l,playerSize:c}){if(t==="full_z")return{x:1,y:1,z:i,width:r,height:e,label:`Live-Z${i}-${n}`};if(t==="ruin_area"){if(!o)return null;let d=Math.max(1,o.min_x-s),h=Math.max(1,o.min_y-s),f=Math.min(r,o.max_x+s),b=Math.min(e,o.max_y+s);return{x:d,y:h,z:i,width:Math.max(1,f-d+1),height:Math.max(1,b-h+1),label:`Live-Z${i}-${o.name}`}}if(t==="around_player"){if(!l||!Ac(l))return null;let d=Math.floor(c/2),h=Math.max(1,Math.min(r-c+1,Math.round(l.x)-d)),f=Math.max(1,Math.min(e-c+1,Math.round(l.y)-d));return{x:h,y:f,z:l.z,width:Math.max(1,Math.min(c,r-h+1)),height:Math.max(1,Math.min(c,e-f+1)),label:`Live-Z${l.z}-${l.key||l.ckey}`}}return{...a,z:i,label:`Live-Z${i}-Region`}}function Ac(r){return typeof r.x=="number"&&typeof r.y=="number"&&typeof r.z=="number"}function Eh(r,e){return!e.isLiveSnapshot&&r.x+r.width-1<=e.width&&r.y+r.height-1<=e.height}function Ah(r,e,t){return dt.createLiveSnapshot({width:r.width,height:r.height,liveZ:r.z,liveOriginX:r.x,liveOriginY:r.y,title:`${r.label} (${r.x},${r.y} Z${r.z})`,zLabel:t===void 0?`Live Z${r.z}`:`Z${r.z} · ${t}`,tiles:e})}function Ih(r,e,t,i){let n=0;r.beginBatch("live_capture");try{if(!r.hasZLoaded(i))return 0;for(let[a,o]of t.entries())o&&r.setTileStack(e.x+a%e.width,e.y+Math.floor(a/e.width),o,i)&&n++}finally{r.commitBatch()}return n}function Ec({x:r,y:e,width:t,height:i}){return{x1:r,x2:r+t-1,y1:e,y2:e+i-1}}function sr(r,...e){let t=u("button",r,...e);return t.type="button",t}var wa=class{constructor(e,t){this.live=e;this.signal=t;e.view=this,this.barEl=u("div","wb-live-bar"),this.barEl.hidden=!0;let{frame:i}=e;i.tabLink.title=g("liveOpenTab"),i.frame.setAttribute("title",g("liveWebGpuView"));let n=u("button","wb-icon-mini","↻");n.type="button",n.title=g("liveReloadView"),n.onclick=()=>i.reload(()=>e.gameOpen);let a=u("button","wb-icon-mini","×");a.type="button",a.title=g("liveSplitClose"),a.onclick=()=>e.showGame(!1);let o=u("div","wb-live-split-head",u("span","wb-live-split-title",g("liveWebGpuView")),i.address,u("div","wb-live-split-acts",n,i.tabLink,a));this.splitPaneEl=u("section","wb-live-split",o,i.notice,i.frame),this.splitPaneEl.hidden=!0,this.splitResizerEl=u("div","wb2-resizer wb-live-split-resizer"),this.splitResizerEl.hidden=!0,this.wireSplitResizer(),this.vvPanelEl=u("div","wb-vv-panel",this.headEl,this.atomsEl,this.varsEl),this.drawControls(),this.drawObjects()}live;signal;barEl;splitPaneEl;splitResizerEl;vvPanelEl;text=yc;barOpen=!1;logsExpanded=!1;attachToken="";checkpointName="";varFilter="";renderedPhase=null;statusPillEl=null;pushBtnEl=null;bootPillEl=null;bootTailEl=null;bootLogsEl=null;headEl=u("div","wb-insp-head wb-vv-head");atomsEl=u("div","wb-vv-atoms-sec");varsEl=u("div","wb-vv-vars-sec");get isOpen(){return this.barOpen}toggleBar(){this.barOpen=!this.barOpen,this.barEl.hidden=!this.barOpen,this.barOpen&&this.live.look(),this.drawControls(),this.live.cb.onStateChanged()}openBar(){this.barOpen||this.toggleBar()}open(){this.barOpen||(this.barOpen=!0,this.barEl.hidden=!1,this.drawControls(),this.live.cb.onStateChanged())}refreshLocale(){this.drawControls(),this.drawObjects()}documentChanged(){this.live.documentChanged(),this.barOpen&&this.live.ready&&this.drawControls()}drawBoot(){this.bootPillEl&&(this.bootPillEl.textContent=this.bootText())}bootText(){return`${g("liveBooting")} (${this.live.bootSeconds}s)`}drawGame(){this.splitPaneEl.hidden=this.splitResizerEl.hidden=!this.live.gameOpen}drawPlayers(e){!e&&!this.live.playersOpen||(this.drawControls(!1),this.drawObjects())}askForPlayer(){this.drawControls()}ended(){N(this.text("stopped"))}launch(){return this.logsExpanded=!0,this.live.startManaged()}async saveCheckpoint(){await this.live.saveCheckpoint(this.checkpointName)&&(this.checkpointName="",this.drawControls())}ask(e){if(e.do!=="pause"&&e.do!=="step")return Promise.resolve(!0);let{live:t}=this,i=t.instanceName||t.instanceId||t.url||be("在线服务器","Live Server"),n=t.clients.length,a=e.do==="step"?be(`单步推进 (+${e.ticks} tick 并进入暂停)`,`Step (+${e.ticks} tick & pause)`):be("暂停世界仿真","Pause world simulation");return new Promise(o=>{let s=!1,l=x=>{s||(s=!0,o(x))},c=u("button","wb-live-btn",be("取消","Cancel"));c.type="button";let d=u("button","wb-live-btn danger",be("确认暂停该服务器","Confirm Pause Server"));d.type="button";let h=u("p","",be(`即将对当前挂载的在线服务器「${i}」执行「${a}」。暂停后整个世界的 tick 会立即冻结，所有在线玩家（当前已知 ${n} 人）会停止响应，新玩家也无法进服，直到您手动点击「继续」恢复！`,`You are about to run "${a}" on attached live server "${i}". Pausing immediately freezes all world ticks (${n} connected clients) and blocks new player logins until you click Resume!`)),f=Oe(be("如果只是想推送地图修改、查看变量或拉取区块，无需暂停服务器，直接操作即可。","Tip: Pushing map patches, inspecting variables (VV), or pulling tiles does NOT require pausing the server.")),b=zt(be("⚠ 确认暂停在线服务器？","⚠ Pause Attached Live Server?"),u("div","stack",h,f,yt(c,d)));b.classList.add("wb-dialog"),c.onclick=()=>{l(!1),b.close()},d.onclick=()=>{l(!0),b.close()},b.addEventListener("close",()=>l(!1),{once:!0})})}drawControls(e=!0){let{live:t}=this;if(!e&&this.renderedPhase===t.phase){let F=document.activeElement,se=F!==null&&this.barEl.contains(F)&&(F instanceof HTMLInputElement||F instanceof HTMLSelectElement);if(t.phase==="ready"&&se&&this.statusPillEl){let ue=(t.paused?g("livePausedStatus"):g("liveRunningStatus")).replace("{tick}",String(t.tick));if(this.statusPillEl.textContent=ue,this.statusPillEl.className=`wb-live-pill ${t.paused?"is-paused":"is-running"} mono`,this.pushBtnEl){let ke=t.cb.getDoc().totalChangedTiles,Re=ke>0?`${g("livePushMap")} (${ke})`:g("livePushMap");this.pushBtnEl.textContent="↑ "+Re}return}if(t.phase==="booting"&&this.bootTailEl){this.bootPillEl&&(this.bootPillEl.textContent=this.bootText()),this.bootTailEl.textContent=t.logs[t.logs.length-1]??"",this.bootLogsEl&&(this.bootLogsEl.textContent=t.logs.length?t.logs.join(`
`):g("liveBootingWait"),this.bootLogsEl.scrollTop=this.bootLogsEl.scrollHeight);return}}if(this.renderedPhase=t.phase,this.statusPillEl=null,this.pushBtnEl=null,this.bootPillEl=null,this.bootTailEl=null,this.bootLogsEl=null,this.barEl.dataset.phase=t.phase,t.phase==="idle"){let F=t.instances.length>0,se=[];if(F){if(t.instances.length>1){let Le=u("select","wb-live-snap-sel mono");for(let Ee of t.instances)Le.add(new Option(Ee.name||Ee.id,Ee.id));Le.value=t.wantedInstance||t.instances[0].id,Le.onchange=()=>{t.wantedInstance=Le.value},se.push(Le)}let W=t.instances.find(Le=>Le.id===t.wantedInstance)??t.instances[0],_t=t.instances.length===1&&W?.name?`${g("liveLinkStudioBtn")}: ${W.name}`:g("liveLinkStudioBtn"),Ke=u("button","wb-live-btn primary",_t);Ke.type="button",Ke.title=g("liveLinkStudioTip"),Ke.disabled=t.busy,Ke.onclick=()=>{t.attachInstance(W?.id)},se.push(Ke,u("span","wb2-sep"))}let ue=u("button",`wb-live-btn ${F?"":"primary"}`,g("liveLaunchManaged"));ue.type="button",ue.disabled=t.busy,ue.onclick=()=>{this.launch()};let ke=te(t.address,"text");ke.className="wb-live-url-inp mono",ke.placeholder="http://127.0.0.1:8380",ke.oninput=()=>{t.address=ke.value};let Re=te(this.attachToken,"password");Re.className="wb-live-tok-inp mono",Re.placeholder=g("liveAdminTokenOpt"),Re.oninput=()=>{this.attachToken=Re.value};let Te=u("button","wb-live-btn",g("liveAttachBtn"));Te.type="button",Te.disabled=t.busy,Te.onclick=()=>{t.attachAddress(t.address,this.attachToken)},ke.onkeydown=Re.onkeydown=W=>{W.key==="Enter"&&(W.preventDefault(),t.attachAddress(t.address,this.attachToken))};let ze=u("button","wb-icon-mini","×");ze.type="button",ze.title=g("close"),ze.onclick=()=>{this.barOpen=!1,this.barEl.hidden=!0,t.cb.onStateChanged()};let gt=t.cb.getIndex()?.dme,jt=gt?u("span","wb-live-dme-hint mono",gt.split(/[\\/]/).at(-1)||gt):null;this.barEl.replaceChildren(u("div","wb-live-bar-row",u("span","wb-live-pill is-idle",g("liveMode")),...se,ue,jt,u("span","wb2-sep"),u("span","wb-live-lbl",g("liveAttachLabel")),ke,Re,Te,u("span","wb-live-spacer"),ze));return}if(t.phase==="booting"){let F=u("button","wb-live-btn",this.logsExpanded?g("liveHideLogs"):g("liveShowLogs"));F.type="button",F.onclick=()=>{this.logsExpanded=!this.logsExpanded,this.drawControls()};let se=u("button","wb-live-btn danger",g("liveStop"));se.type="button",se.disabled=t.stopping,se.onclick=()=>{t.stop()};let ue=u("span","wb-live-pill is-booting",this.bootText()),ke=t.logs.length?t.logs.join(`
`):g("liveBootingWait"),Re=u("span","wb-live-boot-tail mono",t.logs[t.logs.length-1]??""),Te=this.logsExpanded?u("pre","wb-live-logs mono",ke):null;this.bootPillEl=ue,this.bootTailEl=Re,this.bootLogsEl=Te;let ze=u("div","wb-live-bar-row",u("span","wb-live-spinner"),ue,Re,u("span","wb-live-spacer"),F,se);Te?this.barEl.replaceChildren(ze,Te):this.barEl.replaceChildren(ze),Te&&(Te.scrollTop=Te.scrollHeight);return}if(t.phase==="error"){let F=u("button","wb-live-btn primary",g("liveRetry"));F.type="button",F.onclick=()=>{this.launch()};let se=u("button","wb-live-btn",g("liveBackIdle"));se.type="button",se.onclick=()=>t.dismissError();let ue=t.logs.length?u("pre","wb-live-logs mono",t.logs.slice(-30).join(`
`)):null,ke=u("div","wb-live-bar-row",u("span","wb-live-pill is-error",g("liveError")),u("span","wb-live-err-msg",t.error),u("span","wb-live-spacer"),F,se);ue?this.barEl.replaceChildren(ke,ue):this.barEl.replaceChildren(ke);return}let i=(t.paused?g("livePausedStatus"):g("liveRunningStatus")).replace("{tick}",String(t.tick)),n=u("span",`wb-live-pill ${t.paused?t.attached?"is-error":"is-paused":"is-running"} mono`,t.paused&&t.attached?be(`⚠ 在线服已暂停 · ${i}`,`⚠ LIVE SERVER PAUSED · ${i}`):i);this.statusPillEl=n;let a=u("button",`wb-live-btn ${t.paused?"primary":""}`,t.paused&&t.attached?be("立即恢复运行","Resume Live Server"):t.paused?g("liveResume"):g("livePause"));a.type="button",a.disabled=t.busy,a.onclick=()=>{t.togglePause()};let o=u("button","wb-live-btn mono","+1");o.type="button",o.title=g("liveStep1Tip"),o.disabled=t.busy,o.onclick=()=>{t.step(1)};let s=u("button","wb-live-btn mono","+10");s.type="button",s.title=g("liveStep10Tip"),s.disabled=t.busy,s.onclick=()=>{t.step(10)};let l=te(this.checkpointName,"text");l.className="wb-live-ck-inp mono",l.placeholder=`pre-test-${t.nextSnapshot}`,l.oninput=()=>{this.checkpointName=l.value};let c=u("button","wb-live-btn",g("liveSaveCheckpoint"));c.type="button",c.disabled=t.busy,c.onclick=()=>{this.saveCheckpoint()};let d=u("select","wb-live-snap-sel mono");if(t.snapshots.length===0)d.add(new Option(g("liveNoSnapshotsOpt"),"")),d.disabled=!0;else{for(let F of t.snapshots)d.add(new Option(F,F));(!t.snapshot||!t.snapshots.includes(t.snapshot))&&(t.snapshot=t.snapshots[t.snapshots.length-1]),d.value=t.snapshot,d.onchange=()=>{t.snapshot=d.value}}let h=u("button","wb-live-btn wb-live-rewind",g("liveRewind"));h.type="button",h.disabled=t.busy||t.snapshots.length===0,h.onclick=()=>{t.rewind()};let f=t.cb.getDoc().totalChangedTiles,b=f>0?`${g("livePushMap")} (${f})`:g("livePushMap"),x=u("button",`wb-live-btn ${f>0?"primary":""}`,"↑ "+b);x.type="button",x.title=g("livePushTip"),x.disabled=t.busy,x.onclick=()=>{t.push()},this.pushBtnEl=x;let k=u("button","wb-live-btn","↓ "+g("liveCaptureMap"));k.type="button",k.title=g("liveCaptureTip"),k.disabled=t.busy,k.onclick=()=>{ya(t)};let T=t.clients.length>0?` (${t.clients.length})`:"",v=u("button","wb-live-btn",be(`角色工具${T}`,`Actor Tools${T}`)+(t.playersOpen?" ▴":" ▾"));v.type="button",v.setAttribute("aria-pressed",String(t.playersOpen)),v.title=be("按指定玩家执行定位、传送、观察者切换或生成测试角色（不会误操作其他在线玩家）","Locate, teleport, switch ghost, or spawn a test character for an explicitly selected player"),v.onclick=()=>{t.playersOpen=!t.playersOpen,t.playersOpen&&t.refreshClients(!0),this.drawControls(!0),t.cb.onStateChanged()};let L=xi(t.url),_=wi()?u("button","wb-live-btn wb-live-ctrl-native",be("原生窗口","Native Window")):null;_&&(_.type="button",_.title=L?be("当前远程实例仅绑定回环地址 127.0.0.1，未配置公开 URL（请在服主台设置 public_url）","Remote target is bound to loopback without a public_url (configure public_url in Operator)"):be("在独立原生 wgpu 客户端窗口中运行实时映射测试","Open Live Mapping in native wgpu client window"),_.disabled=!t.url||L,_.onclick=()=>t.openNativeWindow());let y=u("button","wb-live-btn",g("liveSplitToggle"));y.type="button",y.setAttribute("aria-pressed",String(t.gameOpen)),y.disabled=!t.url,y.onclick=()=>t.showGame(!t.gameOpen);let w=u("a","wb-live-btn wb-live-link","↗ "+g("liveOpenTab"));t.url&&!L?(w.href=ji(t.url),ar(w)):(w.setAttribute("aria-disabled","true"),L&&(w.title=be("当前实例仅绑定回环地址 127.0.0.1，未配置公开 URL（请在服主台设置 public_url）","Target is bound to loopback without a public_url (configure public_url in Operator)")));let E=u("button","wb-live-btn",g("liveVvBtn"));E.type="button",E.onclick=()=>{t.cb.onRequestVvFocus();let F=t.cb.getSelectedTile();F&&t.inspectTile(F.x,F.y,t.cb.getDoc().z)};let M=u("button","wb-live-btn danger",t.mode==="attached"?g("liveDetach"):g("liveStop"));M.type="button",M.disabled=t.busy,M.onclick=()=>{t.stop()};let C=t.instanceName?u("span","wb-live-dme-hint mono",t.instanceName):null,A=t.currentMap?.map_files?.filter(F=>!!(F&&F.trim()))??[],$=A.length>0&&t.cb.onOpenWorkspaceMap?(()=>{let F=t.currentMap?.name||A[0].split("/").at(-1)||A[0],se=u("button","wb-live-btn",be(`打开实机图: ${F}`,`Open Live Map: ${F}`));return se.type="button",se.disabled=t.busy,se.title=be(`打开实机当前加载的源码地图：${A[0]}`,`Open the active live station source map: ${A[0]}`),se.onclick=()=>{t.openServerMap()},se})():null,z=t.space.maxZ>1?u("span","wb-live-dme-hint mono",be(`${t.space.maxZ} 层 Z`,`${t.space.maxZ} Z-lvls`)):null,O=u("div","wb-live-bar-row",n,C,z,$,u("div","wb-live-grp",x,k),u("span","wb2-sep"),u("div","wb-live-grp",y,w,_,E),u("span","wb2-sep"),u("div","wb-live-grp",a,o,s),u("span","wb2-sep"),u("div","wb-live-grp",l,c,d,h),u("span","wb2-sep"),u("div","wb-live-grp",v,M));if(!t.playersOpen){this.barEl.replaceChildren(O);return}let j=u("select","wb-live-snap-sel wb-live-client-sel mono");j.add(new Option(t.clients.length===0?be("暂无在线客户端","No connected clients"):be("— 请选择目标玩家 —","— Select target player —"),""));for(let F of t.clients){let se=typeof F.x=="number"&&typeof F.y=="number"&&typeof F.z=="number"?` (${F.x},${F.y},Z${F.z})`:"",ue=F.mob_name?` · ${F.mob_name}`:"";j.add(new Option(`${F.key||F.ckey}${ue}${se}`,F.ckey))}j.value=t.player,j.onchange=()=>{t.player=j.value,this.drawControls(!0),this.drawObjects()};let ae=u("button","wb-live-btn","↻");ae.type="button",ae.title=be("刷新在线玩家列表","Refresh connected clients"),ae.onclick=()=>{t.refreshClients(!0)};let Q=t.selectedClient,J=!t.busy&&!!t.url&&(!!t.player||t.mode==="managed"&&t.clients.length<=1),pe=u("button","wb-live-btn",be("定位到地图","Locate on Map"));pe.type="button",pe.disabled=!Q,pe.title=Q?be(`将 2D 地图视角跳转到 ${Q.key||Q.ckey} 当前位置（只读）`,`Pan map editor to ${Q.key||Q.ckey} (read-only)`):be("先选择一名在线玩家","Select an online player first"),pe.onclick=()=>t.locate();let Ie=u("button","wb-live-btn wb-live-ctrl-tp",be("传送目标至此格","Teleport Here"));Ie.type="button",Ie.disabled=!J,Ie.onclick=()=>{t.control("teleport")};let he=u("button","wb-live-btn wb-live-ctrl-ghost",be("切为自由视角","Free Ghost"));he.type="button",he.disabled=!J,he.onclick=()=>{t.control("ghost")};let ie=u("button","wb-live-btn wb-live-ctrl-human",be("生成并操控角色","Spawn Human"));ie.type="button",ie.disabled=!J,ie.onclick=()=>{t.control("human")};let ee=()=>{let F=t.controlTarget(),se=Q?Q.key||Q.ckey:be("当前目标玩家","selected player"),ue=be("请先在左侧选择目标玩家","Select a target player on the left first");Ie.title=J?be(`将 ${se} 传送到 (${F.x}, ${F.y}, Z${F.z})`,`Teleport ${se} to (${F.x}, ${F.y}, Z${F.z})`):ue,he.title=J?be(`将 ${se} 切换为自由观察者视角 @ (${F.x}, ${F.y}, Z${F.z})`,`Switch ${se} to Free Ghost camera @ (${F.x}, ${F.y}, Z${F.z})`):ue,ie.title=J?be(`在 (${F.x}, ${F.y}, Z${F.z}) 为 ${se} 生成可操控角色（将脱离其原身体）`,`Spawn & control a new human for ${se} at (${F.x}, ${F.y}, Z${F.z})`):ue};ee(),ie.onmouseenter=he.onmouseenter=Ie.onmouseenter=ee;let fe=u("div","wb-live-bar-row wb-live-actor-row",u("span","wb-live-lbl",be("目标玩家:","Target:")),j,ae,u("span","wb2-sep"),u("div","wb-live-grp",pe,Ie,he,ie),!Q&&t.clients.length>0?u("span","wb-live-dme-hint",be("需显式选择目标玩家才可执行角色操作","Select a target player before running actor actions")):null);this.barEl.replaceChildren(O,fe)}drawObjects(){let{live:e}=this;if(e.phase!=="ready"){let T=u("button","wb-mini-btn primary",g("liveOpenControls"));T.type="button",T.onclick=()=>this.openBar(),this.headEl.replaceChildren(u("div","wb-insp-head-top",u("strong","",g("liveVvTitle"))),Oe(g("liveVvInactiveHint"))),this.atomsEl.replaceChildren(T),this.varsEl.replaceChildren();return}let t=e.tile??(e.cb.getSelectedTile()?{...e.cb.getSelectedTile(),z:e.cb.getDoc().z}:null),i=u("button","wb-mini-btn","↻");i.type="button",i.title=g("liveVvRefresh"),i.disabled=!t||e.tileLoading,i.onclick=()=>{t&&e.inspectTile(t.x,t.y,t.z)};let n=u("button","wb-mini-btn primary-ghost","+ "+g("liveVvSpawnBrush"));n.type="button",n.title=e.cb.getActiveBrush().path,n.disabled=!t,n.onclick=()=>{e.spawnBrush()};let a=t?e.toLive(t.x,t.y,t.z):null;this.headEl.replaceChildren(u("div","wb-insp-head-top",u("strong","",g("liveVvTitle")),t&&a?Qt(a.x!==t.x||a.y!==t.y?`(${a.x}, ${a.y}, Z${a.z})`:a.z!==t.z?`(${t.x}, ${t.y}, Z${t.z}→${a.z})`:`(${t.x}, ${t.y}, Z${t.z})`):Oe(g("selectTileHint"))),u("div","wb-insp-head-meta",i,n));let o=u("div","wb-stack-list wb-vv-atom-list");if(e.tileLoading)o.append(Oe(g("loading")));else if(e.tileError)o.append(u("div","wb-vv-err",e.tileError));else if(!t)o.append(Oe(g("liveVvClickTileHint")));else if(e.atoms.length===0)o.append(Oe(g("liveVvEmptyTile")));else for(let T of e.atoms){let v=String(T.id),L=T.path||T.type||"/datum",_=T.kind||nt(L),y=v===e.objectId,E=_!=="turf"&&_!=="area"?u("button","wb-icon-mini danger","×"):null;E&&(E.type="button",E.title=g("liveVvDeleteTip"),E.onclick=C=>{C.stopPropagation(),e.deleteObject(T.id)});let M=u("div","wb-stack-item wb-vv-atom"+(y?" is-selected":""),u("span","wb-vv-id mono",`#${v}`),u("div","wb-stack-info",u("div","wb-stack-name",T.name||L.split("/").at(-1)||L),u("div","wb-stack-path mono",L)),E);M.onclick=()=>{e.inspectObject(v)},o.append(M)}if(this.atomsEl.replaceChildren(u("div","wb-section-bar",u("h3","",`${g("liveVvAtoms")} (${e.atoms.length})`)),o),!e.objectId){this.varsEl.replaceChildren(Oe(g("liveVvPickAtomHint")));return}let s=e.object,l=te(this.varFilter,"search");l.className="wb-var-filter",l.placeholder=g("filterVars"),l.oninput=()=>{this.varFilter=l.value,this.drawVariables(d)};let c=u("button","wb-icon-mini","↻");c.type="button",c.title=g("liveVvRefresh"),c.onclick=()=>{e.objectId&&e.inspectObject(e.objectId)};let d=u("div","wb-var-rows");e.objectLoading&&!s?d.append(Oe(g("loading"))):this.drawVariables(d);let h=te("","text");h.className="mono",h.placeholder=g("varKey");let f=te("","text");f.className="mono",f.placeholder=g("varValue");let b=u("button","wb-mini-btn primary","✓");b.type="button",b.title=g("liveVvSetVar");let x=()=>{if(!e.objectId)return;let T=h.value.trim();if(!/^[A-Za-z_][A-Za-z0-9_]*$/.test(T)){N(g("invalidVarName"),!0);return}e.setVariable(e.objectId,T,f.value.trim()||"null"),h.value="",f.value=""};b.onclick=x,f.onkeydown=T=>{T.key==="Enter"&&(T.preventDefault(),x())};let k=[u("div","wb-section-bar",u("h3","",`${g("liveVvVars")} #${e.objectId}`),c)];if(s?.path&&k.push(u("div","wb-var-target mono",s.path)),s&&(s.path.startsWith("/mob")||s.kind==="mob")){let T=e.selectedClient,v=T?be(`附身控制（${T.key||T.ckey}）`,`Possess (${T.key||T.ckey})`):be("附身控制（需先选目标玩家）","Possess (select target first)"),L=u("button","wb-live-btn wb-live-possess-btn",v);L.type="button",L.title=T?be(`将 ${T.key||T.ckey} 切换到此生物 #${s.id} (${s.path})`,`Switch ${T.key||T.ckey} to possess #${s.id} (${s.path})`):be("点击前请先在「角色工具」中选择目标玩家，避免影响其他在线玩家","Choose a target player in Actor Tools first so other online players are not affected"),L.disabled=e.busy||!Number.isFinite(Number(s.id)),L.onclick=()=>{e.possess(s.id)},k.push(u("div","wb-live-vv-actions",L))}k.push(l,d,u("div","wb-var-add-row",h,f,b)),this.varsEl.replaceChildren(...k)}drawVariables(e){let{live:t}=this,i=t.object;if(!i){e.replaceChildren(Oe(g("loading")));return}let n=this.varFilter.trim().toLowerCase(),a=n?i.vars.filter(d=>d.name.toLowerCase().includes(n)||d.value.toLowerCase().includes(n)):i.vars,o=a.filter(d=>d.isOwn),s=a.filter(d=>!d.isOwn),l=document.createDocumentFragment(),c=d=>{let h=te(d.value,"text");h.className="mono wb-vv-val-inp";let f=u("button","wb-icon-mini","✓");f.type="button",f.title=g("liveVvSetVar");let b=()=>{if(!t.objectId)return;let k=h.value.trim();k!==d.value&&t.setVariable(t.objectId,d.name,k||"null")};f.onclick=b,h.onkeydown=k=>{k.key==="Enter"&&(k.preventDefault(),b())};let x=u("div","wb-var-row"+(d.isOwn?" is-edited":""),u("div","wb-var-head",u("span","wb-var-name mono",d.name),d.defaultValue!==void 0&&d.isOwn?u("span","wb-var-def mono",`= ${d.defaultValue}`):null),u("div","wb-var-ctrl wb-vv-var-ctrl",h,f));l.append(x)};if(o.length>0){l.append(u("div","wb-var-group-title",`${g("liveVvOwnVars")} (${o.length})`));for(let d of o)c(d)}if(s.length>0){l.append(u("div","wb-var-group-title",`${g("liveVvDefaultVars")} (${s.length})`));let d=n?120:60;for(let h of s.slice(0,d))c(h);s.length>d&&l.append(Oe(g("moreVarsHint").replace("{n}",String(s.length-d))))}a.length===0&&l.append(Oe(g("noMatchingVars"))),e.replaceChildren(l)}wireSplitResizer(){let{live:e}=this,t=!1,i=0,n=0;this.splitResizerEl.addEventListener("pointerdown",o=>{o.button===0&&(t=!0,i=o.clientX,n=this.splitPaneEl.getBoundingClientRect().width||420,this.splitResizerEl.setPointerCapture(o.pointerId),this.splitResizerEl.classList.add("is-dragging"),e.frame.frame.style.pointerEvents="none")},{signal:this.signal}),this.splitResizerEl.addEventListener("pointermove",o=>{if(!t)return;let s=this.splitPaneEl.closest(".wb2");if(!s)return;let l=i-o.clientX,c=Math.max(320,Math.round(s.getBoundingClientRect().width*.65)),d=Math.max(260,Math.min(c,Math.round(n+l)));s.style.setProperty("--wb-live-w",`${d}px`)},{signal:this.signal});let a=()=>{t&&(t=!1,this.splitResizerEl.classList.remove("is-dragging"),e.frame.frame.style.pointerEvents="")};this.splitResizerEl.addEventListener("pointerup",a,{signal:this.signal}),this.splitResizerEl.addEventListener("pointercancel",a,{signal:this.signal})}};var or="dmrun.world2.autosave",Hs="dmrun.world2.maps",xa=class{constructor(e){this.storage=e}storage;raw(e){return this.attempt(t=>t.getItem($s(e)))??null}read(e){return Dh(this.raw(e))}write(e,t){return this.attempt(i=>(i.setItem($s(e),JSON.stringify(t.toDraftSnapshot())),!0))??!1}drop(e){this.attempt(t=>t.removeItem($s(e)))}ids(){return this.attempt(e=>{let t=[];for(let i=0;i<e.length;i++){let n=e.key(i);n===or?t.unshift(""):n?.startsWith(or+".")&&t.push(n.slice(or.length+1))}return t.filter(i=>this.read(i))})??[]}notes(){try{let{active:e,maps:t}=JSON.parse(this.attempt(i=>i.getItem(Hs))??"");return{active:String(e),maps:t.filter(Rh).slice(0,32)}}catch{return{active:"",maps:[]}}}remember(e){this.attempt(t=>t.setItem(Hs,JSON.stringify(e)))}clear(){for(let e of this.ids())this.drop(e);this.attempt(e=>e.removeItem(Hs))}attempt(e){try{return this.storage&&e(this.storage)}catch{return}}};function Ic(){try{return sessionStorage}catch{return}}function $s(r){return r?`${or}.${r}`:or}function Dh(r){try{let e=JSON.parse(r??"");return e.format==="dmrun-world-doc-v2"&&e.edits?.length>0?e:void 0}catch{return}}function Rh(r){return typeof r?.id=="string"&&Number.isInteger(r.z)&&(r.path===null||typeof r.path=="string")}function Rc(r,e,t){let i=r.getStack(e.x,e.y,e.z),n=r.getStack(t.x,t.y,e.z),a=i?.[e.index];if(!i||!n||!a||a.kind==="area")return;if(t.x===e.x&&t.y===e.y)return e;let o=i.filter((c,d)=>d!==e.index);a.kind==="turf"&&!o.some(Sa)&&o.splice(Ns(o),0,Oc());let s=a.kind==="turf"?n.filter(c=>!Sa(c)):[...n],l=Ns(s);return s.splice(l,0,a),r.setTileStack(e.x,e.y,o,e.z),r.setTileStack(t.x,t.y,s,e.z),{...t,z:e.z,index:l}}function zc(r,e,t,i){let n=r.getStack(e.x,e.y,e.z),a=n?.[e.index];if(!n||!a)return!1;let o=n.map(le);return o[e.index]=Dc(Dc(a,"pixel_x",t.x,i),"pixel_y",t.y,i),r.setTileStack(e.x,e.y,o,e.z)}function Bc(r,e,t){let i=(n,a,o,s)=>Math.max(1-a,Math.min(s-o-a+1,n));return{x:i(t.x,e.x,e.width,r.width),y:i(t.y,e.y,e.height,r.height)}}function Vc(r,e,t,i,n,a){if(!t.x&&!t.y)return!1;let o=c=>{let d=a?.types[c.path];return mt(c,n,d)&&!We(c,n,d)},s=[];for(let c=e.y;c<e.y+e.height;c++)for(let d=e.x;d<e.x+e.width;d++){let h=r.getStack(d,c,i),f=r.getStack(d+t.x,c+t.y,i);if(!h||!f)continue;let b=new Set(f.filter(k=>ka(k)&&!o(k)).map(k=>k.kind)),x=k=>o(k)&&!b.has(k.kind);s.push({x:d,y:c,items:h.filter(x),kept:h.filter(k=>!x(k)),destProtected:b})}let l=!1;for(let{x:c,y:d,kept:h}of s)l=r.setTileStack(c,d,zh(h),i)||l;for(let{x:c,y:d,items:h,destProtected:f}of s){let b=r.getStack(c+t.x,d+t.y,i);if(!b)continue;let x=L=>h.some(_=>_.kind===L),T=[...b.filter(L=>ka(L)?f.has(L.kind)||!x(L.kind):!o(L)),...h],v=[...T.filter(L=>!ka(L)),...T.filter(Sa),...T.filter(L=>L.kind==="area")];l=r.setTileStack(c+t.x,d+t.y,v,i)||l}return l}var Sa=r=>r.kind==="turf",ka=r=>r.kind==="turf"||r.kind==="area",Oc=()=>B("/turf/open/space");function Ns(r){let e=r.findIndex(ka);return e<0?r.length:e}function zh(r){let e=[...r];return e.some(Sa)||e.splice(Ns(e),0,Oc()),e.some(t=>t.kind==="area")||e.push(B("/area/space")),e}function Dc(r,e,t,i){let n=i?.types[r.path],a=r.vars.some(c=>c.key===e),o=a?ot(r,e):n?.[e]??0;if(!t||o===void 0)return r;let s=o+t,l=s===(n?.[e]??0)&&!!(n||!a);return qe(r,e,l?null:String(s))}var Ta=class{constructor(e){this.drafts=e}drafts;list=[];active;get unsaved(){return this.list.filter(e=>this.dirty(e))}add(e,t=!1){let i=this.spare(e,t);return this.list.splice(this.active?this.list.indexOf(this.active)+1:this.list.length,0,i),i}spare(e,t=!1){let i=this.freeId();return{...Ma(i,lr(i,e)),doc:e,multiZ:e.zLevels.length>1,fresh:t}}replace(e,t){let{id:i}=e;Object.assign(e,Ma(i,lr(i,t)),{hits:void 0,camera:void 0},{doc:t,multiZ:t.zLevels.length>1})}restore(e,t){let i={...Ma(e,lr(e,t)),doc:t,multiZ:t.zLevels.length>1};return this.list=this.list.filter(n=>n===this.active||n.id!==e),this.list.splice(Math.max(0,this.list.indexOf(this.active)),this.active?1:0,i),this.active=i}close(e){let t=this.list.indexOf(e);return t<0?this.active:(this.list.splice(t,1),this.drafts.drop(e.id),this.active===e&&(this.active=void 0),this.active??this.list[Math.min(t,this.list.length-1)])}byPath(e){return this.list.find(t=>Bh(t)===e)}dirty(e){return e.doc?e.doc.dirty:e.drafted}replaceable(e){let{doc:t,fresh:i}=e;return i&&!!t&&!t.dirty&&!t.canUndo&&!t.canRedo}keep(e){!e.touched||!e.doc||!this.list.includes(e)||(e.touched=!1,e.draftFailed=!1,e.doc.dirty?e.draftFailed=!this.drafts.write(e.id,e.doc):this.drafts.drop(e.id))}remember(){let e=this.list.filter(t=>!this.replaceable(t));this.drafts.remember({active:this.active?.id??"",maps:e.map(t=>t.note=t.doc?lr(t.id,t.doc,t.camera):t.note)})}recover(){let{active:e,maps:t}=this.drafts.notes(),i=new Set(this.list.map(o=>o.id));for(let o of this.drafts.ids()){let s=this.drafts.read(o);s&&!t.some(l=>l.id===o)&&t.push({id:o,path:s.path,title:s.title,z:s.z||1})}let n=new Set(this.drafts.ids()),a=t.filter(({id:o,path:s})=>!i.has(o)&&(s||n.has(o)));return this.list.push(...a.map(o=>({...Ma(o.id,o),drafted:n.has(o.id)}))),this.list.find(o=>o.id===e)??this.list[0]}forget(){this.list=[],this.active=void 0,this.drafts.clear()}freeId(){let e=new Set([...this.list.map(i=>i.id),...this.drafts.ids(),...this.drafts.notes().maps.map(i=>i.id)]);if(!e.has(""))return"";let t=2;for(;e.has(`m${t}`);)t++;return`m${t}`}};function Bh({doc:r,note:e}){return r?r.path:e.path}function Si({doc:r,note:e}){let{path:t,title:i}=r?lr("",r):e;return i||t?.split(/[\\/]/).at(-1)||""}function lr(r,e,t){return{id:r,path:e.path,z:e.z,...e.displayTitle&&{title:e.displayTitle},...t&&{camera:{...t}}}}function Ma(r,e){return{id:r,note:e,camera:e.camera,selection:null,tile:null,tileChosen:!1,multiZ:!1,lint:[],lintDone:!1,saving:!1,fresh:!1,touched:!1,drafted:!1,draftFailed:!1}}var jc={right:"M9 6l6 6-6 6",down:"M6 9l6 6 6-6",pages:"M8 9l4-4 4 4M8 15l4 4 4-4",plus:"M12 5v14M5 12h14",close:"M6 6l12 12M18 6L6 18",search:"M17 10.5a6.5 6.5 0 1 1-13 0a6.5 6.5 0 0 1 13 0M15.5 15.5L21 21",gear:"M4 7h9M17 7h3M4 17h3M11 17h9M17 7a2 2 0 1 1-4 0a2 2 0 0 1 4 0M11 17a2 2 0 1 1-4 0a2 2 0 0 1 4 0",user:"M16 8a4 4 0 1 1-8 0a4 4 0 0 1 8 0M4 21c0-4.5 3.5-7 8-7s8 2.5 8 7",map:"M3 6l6-2l6 2l6-2v14l-6 2l-6-2l-6 2zM9 4v14M15 6v14",image:"M4 4h16v16H4zM4 17l5-5l4 4l3-3l4 4M10 8.5a1.5 1.5 0 1 1-3 0a1.5 1.5 0 0 1 3 0",palette:"M12 3a9 9 0 1 0 0 18c2 0 2-1.500 1.500-2.500c-.7-1.500 0-3 2-3H18a3 3 0 0 0 3-3C21 7 17 3 12 3M8 10h.01M12 7h.01M16 10h.01",region:"M3 8V3h5M16 3h5v5M21 16v5h-5M8 21H3v-5M9 9h6v6H9z",server:"M3 4h18v6H3zM3 14h18v6H3zM7 7h.01M7 17h.01",code:"M8 7l-5 5l5 5M16 7l5 5l-5 5M14 4l-4 16",access:"M14 9a5 5 0 1 1-10 0a5 5 0 0 1 10 0M13 12l8 8M17 16l-2 2M20 19l-2 2",home:"M4 11l8-7l8 7v9H4zM10 20v-6h4v6",folder:"M3 19V5h6l2 3h10v11z",tree:"M4 4h5v5H4zM15 8h5v4h-5zM15 16h5v4h-5zM6.500 9v9H15M6.500 10H15",blocks:"M4 10h10v10H4zM14 3h7v7h-7z",star:"M12 3.500l2.600 5.400l5.900.8l-4.300 4.100l1.100 5.900L12 16.800l-5.300 2.900l1.100-5.900l-4.300-4.100l5.900-.8z",clock:"M21 12a9 9 0 1 1-18 0a9 9 0 0 1 18 0M12 7v5l3.500 2",more:"M5 12h.01M12 12h.01M19 12h.01",pick:"M13 7l4 4M15.500 4.500a2.500 2.500 0 0 1 4 4L10 18H6v-4zM6 18l-3 3",copy:"M9 9h11v11H9zM5 15H4V4h11v1",paste:"M8 4H5v16h6M16 9V4h-3M8 3h5v3H8zM12 11h8v10h-8z",trash:"M4 7h16M9 7V4h6v3M6 7l1 14h10l1-14M10 11v6M14 11v6",up:"M12 20V5M6 11l6-6l6 6",arrowDown:"M12 4v15M6 13l6 6l6-6",arrowLeft:"M20 12H5M11 6l-6 6l6 6",arrowRight:"M4 12h15M13 6l6 6l-6 6",rotate:"M20 12a8 8 0 1 1-2.500-5.800M20 3v5h-5",reset:"M4 12a8 8 0 1 0 2.500-5.800M4 3v5h5",clean:"M4 20L15 9M17 3v4M15 5h4M20 12v3M18.500 13.500h3M8 4v3M6.500 5.500h3",replace:"M4 4h7v7H4zM13 13h7v7h-7zM15 5h4v4M9 19H5v-4",duplicate:"M4 4h12v12H4zM8 20h12V8M10 7v6M7 10h6",sliders:"M4 6h10M18 6h2M4 12h3M11 12h9M4 18h8M16 18h4M16 4v4M9 10v4M14 16v4",pulse:"M3 12h4l3-8l4 16l3-8h4",warning:"M12 4L2.500 20h19zM12 10v4M12 17h.01",terminal:"M4 6l6 6l-6 6M13 18h7",check:"M5 12.500l4.500 4.500L19 7",external:"M14 4h6v6M20 4l-9 9M18 14v6H4V6h6",dock:"M3 4h18v16H3zM9 4v16",dockRight:"M3 4h18v16H3zM15 4v16",hidden:"M4 4l16 16M9.500 5.500A10 10 0 0 1 22 12a15 15 0 0 1-3 3.700M6 7.500A15 15 0 0 0 2 12c2 4 6 7 10 7c1.500 0 3-.4 4.300-1",lock:"M5 11h14v9H5zM8 11V8a4 4 0 0 1 8 0v3",download:"M12 4v11M7 11l5 5l5-5M4 20h16",open:"M3 19V5h6l2 3h8v3M3 19l3-8h16l-3 8z",next:"M12 5v14M6 13l6 6l6-6",full:"M9 4H4v5M15 4h5v5M9 20H4v-5M15 20h5v-5",target:"M12 3v5M12 16v5M3 12h5M16 12h5M15 12a3 3 0 1 1-6 0a3 3 0 0 1 6 0",power:"M12 3v9M6.500 6.500a8 8 0 1 0 11 0",play:"M7 4v16l13-8z",players:"M12.500 8a3.500 3.500 0 1 1-7 0a3.500 3.500 0 0 1 7 0M2 20c0-4 3-6 7-6s7 2 7 6M15.500 4.700a3.500 3.500 0 0 1 0 6.600M18 14.500c2.500.8 4 2.700 4 5.500",film:"M4 4h16v16H4zM8 4v16M16 4v16M4 9h4M4 15h4M16 9h4M16 15h4M8 12h8",file:"M6 3h8l5 5v13H6zM14 3v5h5M9 13h6M9 17h6",eye:"M2 12c2-4 6-7 10-7s8 3 10 7c-2 4-6 7-10 7s-8-3-10-7M15 12a3 3 0 1 1-6 0a3 3 0 0 1 6 0",pause:"M7 4h3v16H7zM14 4h3v16h-3z",step:"M8 4v16l10-8zM4 4v16",step10:"M4 5v14l7-7zM12 5v14l7-7zM21 5v14",stop:"M5 5h14v14H5z",monitor:"M3 4h18v12H3zM8 20h8M12 16v4",unlink:"M9 15l-2 2a3.500 3.500 0 0 1-5-5l3-3M15 9l2-2a3.500 3.500 0 0 1 5 5l-3 3M8 3v3M3 8h3M16 21v-3M21 16h-3",ghost:"M5 21V10a7 7 0 0 1 14 0v11l-3.500-2.500L12 21l-3.500-2.500zM9.500 10h.01M14.500 10h.01",refresh:"M20 11a8 8 0 0 0-14-4.500L4 9M4 4v5h5M4 13a8 8 0 0 0 14 4.500l2-2.500M20 20v-5h-5",upload:"M12 15V4M7 8l5-5l5 5M4 15v5h16v-5",swap:"M4 8h14M14 4l4 4l-4 4M20 16H6M10 12l-4 4l4 4"};function ge(r,e=15){let t="http://www.w3.org/2000/svg",i=document.createElementNS(t,"svg"),n=document.createElementNS(t,"path");return i.setAttribute("viewBox","0 0 24 24"),i.setAttribute("width",String(e)),i.setAttribute("height",String(e)),i.setAttribute("aria-hidden","true"),i.classList.add("dk-i"),i.classList.toggle("dk-dots",r==="more"),n.setAttribute("d",jc[r]??jc.more),i.append(n),i}function de(r,e,t,i=15){let n=u("button","dk-ib");return n.type="button",n.append(ge(r,i)),n.title=e,n.setAttribute("aria-label",e),t&&(n.onclick=t),n}function ut(r,e,t,i="dk-btn"){let n=u("button",i,u("span","",e));return n.type="button",r&&n.prepend(ge(r,14)),n.onclick=t,n}function lt(r,e,t={}){let i=Pt("div","dk-menu-list");i.setAttribute("role","menu");let n=Pt("div","dk-menu");t.width&&(n.style.width=`${t.width}px`);let a="",o=-1,s=[];if(t.search){let x=Pt("label","dk-in"),k=document.createElement("input");k.type="search",k.placeholder=t.search,k.setAttribute("aria-label",t.search),k.spellcheck=!1,k.oninput=()=>{a=k.value,l()},x.append(ge("search",14),k),n.append(x)}else n.tabIndex=-1;n.append(i),n.addEventListener("keydown",x=>{if(x.stopPropagation(),x.key==="ArrowDown")d(o+1);else if(x.key==="ArrowUp")d(o-1);else if(x.key==="Enter")h(s[o]?.item);else if(x.key==="Tab")b();else return;x.preventDefault()});function l(){let x=a.trim().toLowerCase(),k=typeof e=="function"?e(a.trim()):e,T=x&&typeof e!="function"?k.filter(L=>L.run&&L.label?.toLowerCase().includes(x)):k;s=[];let v=T.map(c);t.title&&!x&&v.unshift(c(t.title),Pt("hr")),T.length||v.push(Pt("div","dk-menu-empty",t.empty??"")),i.replaceChildren(...v),o=-1,(t.search||x)&&d(0),f()}function c(x){if(x.line)return Pt("hr");let k=x.on?ge("check"):typeof x.icon=="string"?ge(x.icon):x.icon??Pt("span");if(x.head||!x.run)return Pt("div",x.head?"dk-menu-head":"dk-menu-title",k,Pt("span","dk-cut",x.label??""));let T=Pt("button","dk-mi",k,Pt("span","dk-cut",x.label??""));if(x.note&&T.append(Pt("span","dk-note",x.note)),x.key&&T.append(Pt("kbd","",x.key)),T.type="button",T.setAttribute("role",x.on===void 0?"menuitem":"menuitemradio"),x.on!==void 0&&T.setAttribute("aria-checked",String(x.on)),x.note&&(T.title=`${x.label} ${x.note}`),T.disabled=!!x.off,T.onclick=()=>h(x),!x.off){let v=s.push({item:x,row:T})-1;T.onpointermove=()=>o!==v&&d(v,!1)}return T}function d(x,k=!0){s.length&&(s[o]?.row.classList.remove("on"),o=(x+s.length)%s.length,s[o].row.classList.add("on"),k&&s[o].row.scrollIntoView?.({block:"nearest"}))}function h(x){!x?.run||x.off||(b(),x.run())}let f=()=>$c(n,r,t.end),b=Hc(n,r);return l(),(n.querySelector("input")??n).focus({preventScroll:!0}),{close:b,refresh:()=>n.isConnected&&l()}}function La(r,e){let t=Pt("div","dk-menu dk-panel",e);t.tabIndex=-1;let i=Hc(t,r);return $c(t,r,!0),t.focus({preventScroll:!0}),i}var Fs;var Zs;function Hc(r,e){Fs?.();let t=document.activeElement,i=new AbortController,n=()=>{if(i.signal.aborted)return;i.abort();let o=r.contains(document.activeElement);r.remove(),Fs=void 0,e instanceof HTMLElement&&e.setAttribute("aria-expanded","false"),o&&t instanceof HTMLElement&&t.isConnected&&t.focus({preventScroll:!0})};Fs=n,e instanceof HTMLElement&&e.setAttribute("aria-expanded","true"),document.body.append(r);let{signal:a}=i;return document.addEventListener("pointerdown",o=>{let s=o.target;r.contains(s)||s.closest?.(".dm-cselect-menu")||(Zs=e instanceof HTMLElement&&e.contains(s)?e:void 0,n())},{capture:!0,signal:a}),window.addEventListener("keydown",o=>{o.key==="Escape"&&(o.preventDefault(),o.stopImmediatePropagation(),n())},{capture:!0,signal:a}),window.addEventListener("resize",n,{signal:a}),window.addEventListener("blur",n,{signal:a}),n}function ct(r,e){r.setAttribute("aria-haspopup","true"),r.addEventListener("click",()=>{let t=Zs===r;Zs=void 0,t||e()})}function $c(r,e,t=!1){let{width:i,height:n}=r.getBoundingClientRect(),a,o,s;if(e instanceof HTMLElement){let l=e.getBoundingClientRect();a=t?l.right-i:l.left,o=l.bottom+4,s=l.top-4-n}else a=e.x,o=e.y,s=innerHeight-n-6;o+n>innerHeight-6&&(o=Math.max(6,s)),r.style.left=`${Math.max(6,Math.min(a,innerWidth-i-6))}px`,r.style.top=`${o}px`}function Pt(r,e="",...t){let i=document.createElement(r);return e&&(i.className=e),i.append(...t),i}var Pa=class{constructor(e){this.desk=e;let{frame:t}=e.live,i=wi();ct(this.pull,()=>Xs(e,this.pull)),this.pull.append(ge("down",12)),ct(this.elsewhere,()=>lt(this.elsewhere,[{label:P("lv_openWindow"),icon:"monitor",run:()=>e.live.openNativeWindow()},{label:P("lv_openTab"),icon:"external",run:()=>this.tab.click()}],{end:!0,width:240})),t.frame.className="dk-game-frame",t.notice.className="dk-game-state dk-game-remote",this.log.tabIndex=0,this.note.setAttribute("role","status"),this.root.append(u("header","dk-game-bar",ge("monitor"),this.title,u("span","dk-gap"),this.pull,this.push,u("span","dk-sep"),this.follow,this.reload,i?this.elsewhere:this.tab,this.close),this.note,this.state,t.notice,t.frame)}desk;root=u("section","dk-game");title=u("b","dk-cut");pull=ut("download","",()=>{});push=Ws(()=>{this.desk.push()});follow=de("target","",()=>this.desk.setFollowing(!this.desk.following));reload=de("refresh","",()=>this.desk.live.frame.reload(()=>this.desk.live.gameOpen));tab=ar(u("a","dk-ib",ge("external")));elsewhere=de("external","");close=de("close","",()=>this.desk.showGameView(!1));note=u("div","dk-game-note");state=u("div","dk-game-state");log=u("pre","dk-game-log");drawn="";get shown(){return this.desk.live.phase!=="idle"&&this.desk.ed.desk.layout.gameView}relabel(){this.drawn="",Ot(this.title,P("lv_game")),Ot(this.pull.querySelector("span"),P("lv_pull")),this.pull.title=P("lv_pullTip"),cr(this.reload,P("lv_reload")),cr(this.tab,P("lv_openTab")),cr(this.elsewhere,P("lv_openElsewhere")),cr(this.close,P("lv_closeGame")),this.desk.live.frame.frame.title=P("lv_game")}draw(){let{desk:e}=this,{live:t}=e;if(this.root.hidden=!this.shown,!this.shown)return;let i=t.gameOpen&&(t.ready||t.lost),n=xi(t.url);this.root.classList.toggle("is-playing",i),this.pull.disabled=!t.ready||t.busy,Gs(this.push,e),this.follow.disabled=!t.ownPlayer,this.follow.setAttribute("aria-pressed",String(e.following&&!this.follow.disabled)),cr(this.follow,P(t.ownPlayer?"lv_follow":"lv_followOff")),this.reload.disabled=!i||n;let a=t.url&&!n&&(t.ready||t.lost)?ji(t.url):"";this.tab.classList.toggle("is-off",!a),a?this.tab.href=a:this.tab.removeAttribute("href"),this.elsewhere.disabled=!a,this.drawNote(),this.drawState(i)}drawNote(){let{desk:e}=this,{live:t}=e,i=e.silent?`${P("lv_silent")}. ${P("lv_silentHelp")}`:t.lost?`${P("lv_lost")}: ${e.serverName}. ${P("lv_lostHelp")}`:"";this.note.hidden=!i,Ot(this.note,i)}drawState(e){let{desk:t}=this,{live:i}=t;if(this.state.hidden=e,e)return;let n=i.phase==="booting"&&!i.lost,a=i.phase==="error",o=[i.phase,i.lost,t.isTest,i.error,i.stopping,i.busy,i.url].join("|");o!==this.drawn&&(this.drawn=o,this.state.replaceChildren(...n?this.starting():a?this.failed():this.closed())),n&&Ot(this.state.querySelector("b"),t.stateText),(n||a)&&this.drawLog()}starting(){let{desk:e}=this,t=ut("stop",P(e.isTest?"lv_stop":"lv_cancel"),()=>{e.live.stop()});return t.disabled=e.live.stopping,[u("div","dk-row",u("b","dk-cut"),u("span","dk-gap"),t),...e.isTest?[this.log]:[]]}failed(){let{desk:e}=this,t=ut("refresh",P("lv_again"),()=>e.retry(t),"dk-btn primary");return[u("b","",e.stateText),u("p","dk-game-error",e.live.error),u("div","dk-row",t,ut("",P("lv_close"),()=>e.closeFailed())),...e.live.logs.length?[this.log]:[]]}closed(){let{live:e}=this.desk;if(!e.url)return[u("p","",P("lv_loading"))];let t=Vh(e.url),i=ut("play",P("lv_joinButton"),()=>e.showGame(!0),"dk-btn primary");return i.disabled=!e.ready,[u("p","",t?P("lv_joinAs",{name:t}):P("lv_join")),i]}drawLog(){let{log:e}=this,t=this.desk.live.logs.join(`
`)||P("lv_noLog");if(e.textContent===t)return;let i=e.scrollHeight-e.scrollTop-e.clientHeight<30;e.textContent=t,i&&(e.scrollTop=e.scrollHeight)}};function Ws(r){return ut("upload","",r,"dk-btn dk-push")}function Gs(r,e){let{label:t,title:i,n}=e.pushKind();Ot(r.querySelector("span"),t),r.title=i,r.classList.toggle("primary",n>0),r.disabled=!e.live.ready||e.live.busy}function Xs(r,e){let t=i=>()=>ya(r.live,i);lt(e,[{label:P(r.ed.state().selection?"lv_pullSelection":"lv_pullVisible"),icon:"region",run:t("viewport")},{label:P("lv_pullOneArea"),icon:"map",run:t("ruin_area")},{label:P("lv_pullAround"),icon:"user",run:t("around_player")},{label:P("lv_pullAll"),icon:"full",run:t("full_z")}],{width:220})}function Vh(r){try{return new URL(ji(r)).searchParams.get("player")??""}catch{return""}}function cr(r,e){r.title!==e&&(r.title=e,r.setAttribute("aria-label",e))}function _a(r,e,t,i,n,a=[],o=!0){let s=u("button","dk-sec-head",u("b","dk-cut",t),i?u("span","dk-count",i):null);s.type="button",s.title=t;let l=u("section","dk-sec",u("header","",s,...a)),c=d=>{for(s.setAttribute("aria-expanded",String(d)),s.querySelector("svg")?.remove(),s.prepend(ge(d?"down":"right",12));l.children.length>1;)l.lastChild.remove();d&&l.append(...n())};return s.onclick=()=>{let d=s.getAttribute("aria-expanded")!=="true";r.onSection(e,d),c(d)},c(r.sections()[e]??o),l}var Oh=/^"((?:[^"\\]|\\.)*)"$/s,Hi=r=>Oh.exec(r.trim())?.[1].replace(/\\([\s\S])/g,(e,t)=>t==='"'?t:e);function $i(r){if(r.trim()==="null")return"null";let e="",t=!1;for(let i of r.replace(/\r?\n/g,"\\n"))i==='"'&&!t&&(e+="\\"),e+=i,t=i==="\\"&&!t;return`"${e}${t?"\\":""}"`}var jh=[[1,"up"],[2,"arrowDown"],[4,"arrowRight"],[8,"arrowLeft"]],Nc=[[5,"NE"],[6,"SE"],[9,"NW"],[10,"SW"]];function dr(r,e,t,i){let n=u("span","dk-var-name dk-cut",r);return n.title=i?`${r}, ${i}`:r,u("div","dk-fl"+(t?" ch":""),n,e)}function Ca(r,e,t,i,n,a){let o=u("textarea","");o.value=e,o.rows=Math.min(6,Math.ceil(e.length/36)),o.spellcheck=!1,o.dataset.var=r,o.onchange=()=>i($i(o.value));let s=u("span","dk-var-name",r);return a&&(s.title=`${r}, ${a}`),u("div","dk-long"+(t?" ch":""),s,n??null,o)}var Ea=r=>r!==void 0&&r.length>34;function Aa(r,e,t,i){return r==="dir"||t==="dir"?Hh(r,e,i):t==="bool"&&/^(?:0|1|true|false)$/i.test(e.trim())?$h(r,e,i):r==="color"||t==="color"?Nh(r,e,i):Hi(e)!==void 0||t==="text"&&e.trim()==="null"?Mi(r,e,i,"T","text"):/^-?[\d.]+(?:e[+-]?\d+)?$/i.test(e.trim())||t==="number"?Mi(r,e,i,"f","num"):t==="path"||/^\/\w/.test(e)?Mi(r,e,i,"/","path"):t==="list"||/^list[([]/.test(e)?Mi(r,e,i,"[ ]","list"):Mi(r,e,i)}function Mi(r,e,t,i="",n=""){let a=Hi(e),o=a!==void 0||n==="text",s=te(a??(n==="text"?"":e),"text");return s.spellcheck=!1,s.dataset.var=r,s.title=e,n==="text"&&a===void 0&&(s.placeholder="null"),s.onchange=()=>{let l=s.value.trim();t(o?l||a!==void 0?$i(s.value):null:l||null)},u("label","dk-in dk-val",i?u("span",`dk-chip t-${n}`,i):null,s)}function Hh(r,e,t){let i=Number(e),n=u("div","dk-tray full");for(let[s,l]of jh){let c=de(l,`${r} ${s}`,()=>t(String(s)));c.setAttribute("aria-pressed",String(i===s)),n.append(c)}let a=de("more",P("dk_otherDirs")),o=Nc.find(([s])=>s===i);return o&&a.replaceChildren(o[1]),a.setAttribute("aria-pressed",String(!!o)),ct(a,()=>lt(a,Nc.map(([s,l])=>({label:`${l}, ${s}`,on:s===i,run:()=>t(String(s))})),{end:!0,width:120})),n.append(a),n}function $h(r,e,t){let i=te("","checkbox");return i.checked=/^(?:1|true)$/i.test(e.trim()),i.className="dk-check",i.dataset.var=r,i.setAttribute("aria-label",r),i.onchange=()=>t(i.checked?"1":"0"),i}function Nh(r,e,t){let i=te(Ps(e),"color");i.className="dk-swatch",i.setAttribute("aria-label",r),i.onchange=()=>t(`"${i.value}"`);let n=Mi(r,e,t,"","text");return n.prepend(i),n}var Fc=new WeakMap,nn=64;function Ni(r,e){r.width!==nn&&(r.width=r.height=nn),r.classList.toggle("dk-blank",!e);let t=r.getContext("2d");if(!t||(t.clearRect(0,0,nn,nn),t.imageSmoothingEnabled=!1,!e||e.sw<=0||e.sh<=0))return;let i=Fh(e)??{x:0,y:0,w:e.sw,h:e.sh},n=Math.max(i.w,i.h,16),a=nn/n;try{t.drawImage(e.source,e.sx+i.x,e.sy+i.y,i.w,i.h,(nn-i.w*a)/2,(nn-i.h*a)/2,i.w*a,i.h*a)}catch{r.classList.add("dk-blank")}}function Fh(r){let e=Fc.get(r.source);e||Fc.set(r.source,e=new Map);let t=[r.sx,r.sy,r.sw,r.sh].join(),i=e.get(t);return i===void 0&&e.set(t,i=Zh(r)),i}function Zh({source:r,sx:e,sy:t,sw:i,sh:n}){let a=document.createElement("canvas");a.width=i,a.height=n;let o=a.getContext("2d",{willReadFrequently:!0});if(!o)return null;try{o.drawImage(r,e,t,i,n,0,0,i,n);let{data:s}=o.getImageData(0,0,i,n),l=i,c=n,d=-1,h=-1;for(let f=3,b=0;f<s.length;f+=4,b++){if(s[f]<16)continue;let x=b%i,k=(b-x)/i;l=Math.min(l,x),d=Math.max(d,x),c=Math.min(c,k),h=k}return d<0?null:{x:l,y:c,w:d-l+1,h:h-c+1}}catch{return null}}function ur(r,e){let t=r.resolveVisual(e);return t?r.getSprite(t):r.getTypeThumbnail(e.path)}function ii(r,e,t="dk-thumb"){let i=u("canvas",t),n=typeof e=="string"?B(e):e,a=()=>{let o=ur(r,n);return Ni(i,o),!!o};if(!a()){let o=r.watch(()=>{(!i.isConnected||a())&&o()})}return i}var Zc=60,Ia=class{constructor(e){this.desk=e;let t=e.ed.desk;this.sections={sections:()=>t.layout.sections,onSection:(i,n)=>t.saveLayout({sections:{...t.layout.sections,[i]:n}})},this.find.oninput=()=>this.drawValues(),this.checkpoint.spellcheck=!1,this.checkpoint.onkeydown=i=>{i.key==="Enter"&&this.saveCheckpoint()},ct(this.pull,()=>Xs(e,this.pull))}desk;find=te("","search");findRow=u("div","dk-insp-find",u("label","dk-in",ge("search",14),this.find));slots={notices:u("div","dk-live-notes"),tile:u("div"),object:u("div"),values:u("div"),players:u("div"),checkpoints:u("div")};keys={};scroller=u("div","dk-insp-scroll",this.slots.notices,this.slots.tile,this.slots.object,this.findRow,this.slots.values,this.slots.players,this.slots.checkpoints);empty=u("div","dk-live-empty");emptyKey="";name=u("b","dk-cut");map=u("span","dk-note dk-cut");endIcon="";end=ut("","",()=>{this.desk.live.stop()});pull=ut("download","",()=>{});push=Ws(()=>{this.desk.push()});show=de("monitor","",()=>this.desk.showGameView(!0));tools=u("div","dk-row dk-live-tools",this.pull,this.push,u("span","dk-gap"),this.show);foot=u("footer","dk-live-foot",this.tools,u("div","dk-row",ge("server"),this.name,this.map,u("span","dk-gap"),this.end));checkpoint=te("","text");showAll=!1;drawnObject="";defaults={path:"",of:{}};root=u("div","wb-insp-panel dk-insp dk-live",this.empty,this.scroller,this.foot);sections;relabel(){this.keys={},this.emptyKey="",this.find.placeholder=P("lv_find"),this.find.setAttribute("aria-label",P("lv_find")),this.checkpoint.setAttribute("aria-label",P("lv_newCheckpoint")),Ot(this.pull.querySelector("span"),P("lv_pull")),this.pull.title=P("lv_pullTip"),this.show.title=P("lv_showGame"),this.show.setAttribute("aria-label",this.show.title)}draw(){let{live:e}=this.desk,t=e.ready||e.lost;this.scroller.hidden=!t,this.empty.hidden=t,this.foot.hidden=e.phase==="idle"||e.phase==="error",t?(this.drawNotices(),this.drawTile(),this.drawObject(),this.drawPlayers(),this.drawCheckpoints()):this.drawEmpty(),this.foot.hidden||this.drawFoot()}askForPlayer(){this.sections.onSection("livePlayers",!0),this.keys.players="",this.draw(),this.slots.players.querySelector(".dk-pick-player")?.focus()}changed(e,...t){let i=JSON.stringify(t);return this.keys[e]===i?!1:(this.keys[e]=i,!0)}section(e,t,i,n,a=[],o=!0){return _a(this.sections,e,t,i,n,a,o)}drawEmpty(){let{desk:e}=this,{live:t}=e,i=[t.phase,t.error,e.isTest].join("|");if(i!==this.emptyKey){this.emptyKey=i;let a=ut("play",P("dk_goLive"),()=>e.ed.act.goLive(),"dk-btn primary"),o=ut("refresh",P("lv_again"),()=>e.retry(o),"dk-btn primary");this.empty.replaceChildren(...t.phase==="idle"?[u("p","",P("lv_idle")),a]:t.phase==="error"?[u("b"),u("p","dk-game-error",t.error),u("div","dk-row",o,ut("",P("lv_close"),()=>e.closeFailed()))]:[u("b")])}let n=this.empty.querySelector("b");n&&Ot(n,e.stateText)}drawNotices(){let{desk:e}=this,{live:t}=e,i=t.relation(),[n]=t.mapFiles,a=t.attached&&t.paused&&t.pauseKnown;if(!this.changed("notices",e.silent,t.lost,i,e.itsMap,a,t.busy,t.pauseKnown))return;let o=[],s=(l,c)=>o.push(u("div","dk-live-note",u("span","",l),c??null));e.silent?s(`${P("lv_silent")}. ${P("lv_silentHelp")}`):t.lost&&s(`${P("lv_lost")}. ${P("lv_lostHelp")}`),a&&s(P("lv_frozen"),this.button("play","lv_play",()=>t.togglePause())),i==="other"?s(P("lv_otherMap",{map:e.itsMap}),n?this.button("map","",()=>t.openServerMap(),P("lv_showMap",{map:e.itsMap})):void 0):i==="unknown"&&t.pauseKnown&&s(P("lv_runsUnknown")),this.slots.notices.replaceChildren(...o)}button(e,t,i,n=P(t)){let a=ut(e,n,()=>{i()});return a.disabled=this.desk.live.busy,a}drawTile(){let{desk:e}=this,{live:t,ed:i}=e,{tile:n}=t,a=t.relation()==="other",{brush:o}=i.state(),s=n&&t.toLive(n.x,n.y,n.z),l=t.missing.has("objects");if(this.slots.tile.hidden=a,this.slots.tile.classList.toggle("is-waiting",t.tileLoading),t.tileLoading&&t.atoms.length)return;let c=t.atoms.map(({id:b,name:x,path:k,type:T,icon_state:v,dir:L})=>[b,x,k??T,v,L]);if(!this.changed("tile",a,s,c,t.tileError,t.objectId,l,t.tileLoading,o.path,t.space.maxZ,t.lost))return;let d=de("refresh",P("lv_refresh"),()=>n&&void t.inspectTile(n.x,n.y,n.z)),h=de("plus",P("lv_spawn",{name:i.state().index?.types[o.path]?.name||o.path}),()=>{t.spawnBrush()});d.disabled=!n||!t.ready,h.disabled=d.disabled||l;let f=s?P(t.space.maxZ>1?"lv_tileZ":"lv_tile",{...s}):P("lv_noTile");this.slots.tile.replaceChildren(this.section("liveTile",f,"",()=>{let b=n?l?P("lv_noObjects"):t.tileError||(c.length?"":P(t.tileLoading?"lv_loading":"lv_emptyTile")):P("lv_noTile");return b?[u("p","dk-live-hint",b)]:[u("div","dk-list",...t.atoms.map(x=>this.atom(x)))]},[h,d]))}atom(e){let{live:t,ed:i}=this.desk,n=e.path||e.type||"/datum",a=e.kind||nt(n),o=String(e.id),s=o===t.objectId,l=a==="turf"||a==="area",c=B(n);e.icon_state&&(c=qe(c,"icon_state",$i(e.icon_state))),e.dir&&(c=qe(c,"dir",String(e.dir)));let d=u("button","dk-li-name",ii(i.atlas,c),u("span","dk-cut",e.name||n.split("/").at(-1)||n));d.type="button",d.title=`${n}
#${o}`,d.setAttribute("aria-pressed",String(s)),d.onclick=()=>{t.inspectObject(o)};let h=u("div","dk-li"+(s?" on":""),d);return l&&h.append(u("span","dk-note",a)),s&&h.append(de("pick",P("dk_useAsBrush"),()=>i.act.setBrush(B(n)),13)),s&&!l&&h.append(de("trash",P("lv_delete"),()=>{t.deleteObject(e.id)},13)),h}drawObject(){let{desk:e}=this,{live:t}=e,{object:i}=t,n=t.relation()==="other"||!t.objectId;if(this.slots.object.hidden=this.slots.values.hidden=this.findRow.hidden=n,n)return;i&&this.defaults.path!==i.path&&this.loadDefaults(i.path),this.drawnObject!==t.objectId&&(this.drawnObject=t.objectId,this.showAll=!1);let a=i&&(i.kind==="mob"||i.path.startsWith("/mob")),o=t.selectedClient??(e.isTest&&t.clients.length===1?t.clients[0]:null);if(this.changed("object",i?.id,i?.path,o?.ckey,t.busy)){let s=a&&this.button("user","",()=>t.possess(i.id),o?P("lv_possessAs",{who:o.key||o.ckey}):P("lv_possess"));this.slots.object.replaceChildren(...i?[u("div","dk-live-object",u("div","dk-path",i.path),s||null)]:[])}this.drawValues()}async loadDefaults(e){this.defaults={path:e,of:{}};let t=(await this.desk.ed.inspector.defaultsFor([e]))(e);!t||this.defaults.path!==e||this.desk.live.signal.aborted||(this.defaults={path:e,of:t},this.drawValues())}drawValues(){let{live:e}=this.desk,{object:t}=e,i=this.find.value.trim().toLowerCase();if(!t||t.id!==e.objectId){this.changed("values","loading")&&this.slots.values.replaceChildren(u("p","dk-live-hint",P("lv_loading")));return}if(!this.changed("values",t,i,this.showAll,this.defaults.path===t.path&&Object.keys(this.defaults.of).length))return;let n=this.slots.values.contains(document.activeElement)?document.activeElement.dataset.var:void 0,a=this.scroller.scrollTop;this.slots.values.replaceChildren(...this.groups(t.id,t.vars,i)),this.scroller.scrollTop=a,n&&this.slots.values.querySelector(`[data-var="${CSS.escape(n)}"]`)?.focus({preventScroll:!0})}groups(e,t,i){let n=l=>l.map(c=>this.variable(e,c)),a=l=>{let c=l.length-Zc;return this.showAll||c<=0?n(l):[...n(l.slice(0,Zc)),ut("",P("lv_showAll",{n:c}),()=>{this.showAll=!0,this.drawValues()})]};if(i){let l=t.filter(({name:c,value:d})=>`${c} ${d}`.toLowerCase().includes(i)).sort((c,d)=>Number(d.name.toLowerCase().includes(i))-Number(c.name.toLowerCase().includes(i)));return[u("div","dk-sec",...l.length?a(l):[u("p","dk-live-hint",P("dk_nothingFound"))])]}let o=t.filter(({isOwn:l})=>l),s=t.filter(({isOwn:l})=>!l);return[this.section("liveOwn",P("lv_own"),String(o.length),()=>[...n(o),this.addVariable(e)]),this.section("liveDefault",P("lv_default"),String(s.length),()=>a(s),[],!1)]}variable(e,{name:t,value:i,isOwn:n}){let{live:a}=this.desk,o=this.defaults.of[t],s=Hi(i),l=h=>{a.setVariable(e,t,h??"null")},c=n&&o!==void 0&&o!==i?de("reset",P("lv_toDefault",{value:o}),()=>l(o),13):void 0;if(Ea(s)&&t!=="icon_state")return Ca(t,s,n,l,c);let d=dr(t,Aa(t,i,void 0,l),n);return c&&d.append(c),d}addVariable(e){let t=te("","text"),i=te("","text");t.placeholder=P("dk_variable"),i.placeholder=P("dk_value");let n=()=>{let a=t.value.trim();if(!/^[A-Za-z_]\w*$/.test(a)){N(this.desk.ed.tr("invalidVarName"),!0),t.focus();return}this.desk.live.setVariable(e,a,i.value.trim()||"null")};for(let a of[t,i])a.spellcheck=!1,a.setAttribute("aria-label",a.placeholder),a.onkeydown=o=>{o.key==="Enter"&&n()};return u("div","dk-live-add",u("label","dk-in",t),u("label","dk-in",i),de("plus",P("lv_setVariable"),n))}drawPlayers(){let{desk:e}=this,{live:t}=e,{clients:i,selectedClient:n}=t,a=t.missing.has("players"),o=t.relation()==="other",s=t.controlTarget();this.changed("players",i,t.player,t.canControl,s,a,t.ready,o)&&this.slots.players.replaceChildren(this.section("livePlayers",P("lv_players"),i.length?P("lv_online",{n:i.length}):"",()=>{if(a)return[u("p","dk-live-hint",P("lv_noPlayerList"))];let l=u("button","dk-in dk-pick-player",ge("user",14),u("span","dk-cut",n?pr(n):P(i.length?"lv_choosePlayer":"lv_nobody")),ge("down",12));l.type="button",l.disabled=!i.length,l.title=n?`${pr(n)}, ${Wc(n)}`:"",ct(l,()=>lt(l,i.map(f=>({label:pr(f),note:Wc(f),on:f===n,run:()=>{t.player=f.ckey,e.draw()}})),{width:290,...i.length>8?{search:P("dk_search")}:{}}));let c=n?pr(n):i[0]?pr(i[0]):"",d=(f,b)=>{let x=this.button(f,"lv_"+b,()=>t.control(b));return x.disabled=!t.canControl||!t.ready||o,x.title=t.canControl&&c?P("lv_actionAt",{action:P("lv_"+b),who:c,x:s.x,y:s.y}):P("lv_"+b),x},h=this.button("target","lv_locate",()=>t.locate());return h.disabled=!n||!t.ready||o,[l,u("div","dk-live-acts",h,d("swap","teleport"),d("ghost","ghost"),d("user","human"))]},[de("refresh",P("lv_refresh"),()=>{t.refreshClients(!0)})]))}drawCheckpoints(){let{live:e}=this.desk;if(this.checkpoint.placeholder=`pre-test-${e.nextSnapshot}`,!this.changed("checkpoints",e.snapshots,e.busy,e.ready))return;let t=document.activeElement===this.checkpoint;this.slots.checkpoints.replaceChildren(this.section("liveCheckpoints",P("lv_checkpoints"),String(e.snapshots.length||""),()=>{let i=this.button("","lv_save",()=>this.saveCheckpoint()),n=e.busy||!e.ready;return i.disabled=n,[u("div","dk-row dk-live-new",u("label","dk-in",this.checkpoint),i),e.snapshots.length?u("div","dk-list",...e.snapshots.map(a=>{let o=de("reset",P("lv_rewindTo",{name:a}),()=>{e.rewind(a)},13);return o.disabled=n,u("div","dk-li",u("span","dk-li-name dk-cut",ge("clock",13),u("span","dk-cut",a)),o)})):u("p","dk-live-hint",P("lv_noCheckpoints"))]})),t&&this.checkpoint.focus({preventScroll:!0})}async saveCheckpoint(){await this.desk.saveCheckpoint(this.checkpoint.value)&&(this.checkpoint.value="")}drawFoot(){let{desk:e}=this,{live:t}=e;Ot(this.name,e.serverName),Ot(this.map,[e.itsMap,t.space.maxZ>1&&t.ready?P("lv_levels",{n:t.space.maxZ}):""].filter(Boolean).join(", ")),this.name.title=e.serverName,this.map.title=t.mapFiles.join(`
`),Ot(this.end.querySelector("span"),P(e.isTest?"lv_stop":"lv_detach"));let i=e.isTest?"stop":"unlink";this.endIcon!==i&&(this.endIcon=i,this.end.querySelector("svg")?.remove(),this.end.prepend(ge(i,14))),this.end.title=P(e.isTest?"lv_stopTest":"lv_detachTip"),this.end.disabled=t.stopping,this.tools.hidden=e.ed.desk.layout.gameView||!t.ready,this.pull.disabled=t.busy,this.tools.hidden||Gs(this.push,e)}};function pr({key:r,ckey:e}){return r||e}function Wc({mob_name:r,x:e,y:t,z:i}){return[r,typeof e=="number"&&`${e}, ${t}, Z ${i}`].filter(Boolean).join(", ")}function Xc(r,e){let{name:t,players:i}=e;switch(r.do){case"pause":return{title:["askPause",{name:t}],body:[["askPauseBody",{n:i}]],confirm:"pause",danger:!0};case"step":{let{ticks:n}=r;return{title:["askPause",{name:t}],body:[["askStepBody",{n:i,ticks:n}]],confirm:n===1?"step1":"step10",danger:!0}}case"rewind":return{title:["askRewind",{name:r.name}],body:[["askRewindBody"]],confirm:"rewind",danger:!0};case"delete":return{title:["askDelete",{name:e.object||`#${r.id}`}],body:[["askDeleteBody"]],confirm:"deleteNow",danger:!0};case"end":{let n=Gc(e);return!e.managed&&e.paused&&n.push([e.lost?"endFrozen":"endResumes"]),n.length?e.managed?{title:["askStop"],body:n,confirm:"stop",danger:!0}:{title:["askDetach",{name:t}],body:[...n,["endKeeps"]],confirm:"detach",danger:!1}:void 0}case"replace":{let n=[[e.managed?"endStops":e.paused?"endFrozen":"endKeeps"],...Gc(e)];return{title:["askReplace"],body:n,confirm:"continue",danger:e.managed}}case"push":{let{map:n,game:a,tiles:o}=r;return a?{title:["askPushOther",{map:n}],body:[["askPushOtherBody",{game:a,n:o}]],confirm:"push",danger:!0}:{title:["askPushUnknown",{map:n}],body:[["askPushUnknownBody",{n:o}]],confirm:"push",danger:!1}}}}function Gc({managed:r,unpushed:e,checkpoints:t,players:i}){let n=[];return e&&n.push(["endUnpushed",{n:e}]),r&&t&&n.push(["endCheckpoints",{n:t}]),r&&i&&n.push(["endPlayers",{n:i}]),n}var Uc=2e3,Wh=4096,Gh=3e6,Yc=new WeakMap,Da=class{constructor(e,t){this.doc=e;for(let[i,n]of t?.base??[])this.base.set(i,n);for(let[i,n]of t?.sent??[])this.sent.set(i,n);this.update()}doc;tiles=new Map;base=new Map;sent=new Map;checkpoints=new Map;get count(){let e=0;for(let t of this.tiles.values())e+=t.size;return e}update(){let{doc:e}=this;for(let{x:t,y:i,z:n}of e.changedTiles()){let a=this.key(t,i,n);this.base.has(a)||this.base.set(a,hr(e.getOriginalStack(t,i,n)))}this.tiles.clear();for(let[t,i]of this.base){let{x:n,y:a,z:o}=this.at(t),s=e.getStack(n,a,o);if(!s||hr(s)===(this.sent.get(t)??i))continue;let l=this.tiles.get(o);l?l.add(e.tileIndex(n,a)):this.tiles.set(o,new Set([e.tileIndex(n,a)]))}}edits(){let e=[];for(let[t,i]of this.tiles)for(let n of i){let a=n%this.doc.width+1,o=Math.floor(n/this.doc.width)+1;e.push({x:a,y:o,z:t,stack:this.doc.getStack(a,o,t).map(le)})}return e}pushed(e){for(let{x:t,y:i,z:n,stack:a}of e)this.gameHas(t,i,n,a);this.update()}pulled({x:e,y:t,z:i,width:n,height:a}){for(let o=0;o<a;o++)for(let s=0;s<n;s++){let l=this.doc.getStack(e+s,t+o,i);l&&this.gameHas(e+s,t+o,i,l)}this.update()}save(e){this.checkpoints.set(e,new Map(this.sent))}rewind(e){this.sent=new Map(this.checkpoints.get(e)),this.update()}note(){if(!(!this.base.size||this.base.size>Uc||this.sent.size>Uc))return{base:[...this.base],sent:[...this.sent]}}gameHas(e,t,i,n){let a=this.key(e,t,i);if(!this.base.has(a)){let o=hr(this.doc.getOriginalStack(e,t,i));if(o===hr(n))return;this.base.set(a,o)}this.sent.set(a,hr(n))}key(e,t,i){return(i-1)*this.doc.width*this.doc.height+this.doc.tileIndex(e,t)}at(e){let{width:t,height:i}=this.doc,n=t*i,a=e%n;return{x:a%t+1,y:Math.floor(a/t)+1,z:Math.floor(e/n)+1}}};function Kc(r,e=Wh,t=Gh){let i=[],n=1/0;for(let a of r){let o=JSON.stringify(a).length;(n+o>t||i.at(-1).length>=e)&&(i.push([]),n=0),i.at(-1).push(a),n+=o}return i}function hr(r){if(!r)return"";let e=Yc.get(r);return e===void 0&&Yc.set(r,e=Ra(vi(r))),e}function Ra(r){let e=3735928559,t=1103547991;for(let i=0;i<r.length;i++){let n=r.charCodeAt(i);e=Math.imul(e^n,2654435761),t=Math.imul(t^n,1597334677)}return e=Math.imul(e^e>>>16,2246822507)^Math.imul(t^t>>>13,3266489909),t=Math.imul(t^t>>>16,2246822507)^Math.imul(e^e>>>13,3266489909),(4294967296*(2097151&t)+(e>>>0)).toString(36)}var Us="dmrun-studio-live-edits",kn="",xn=new Map,za={};function Ys(r,e){r!==kn&&(kn=r,xn=new Map,za=Xh(r));let t=xn.get(e);return t||xn.set(e,t=new Da(e,e.path?za[e.path]:void 0)),t}function fr(r){return r===kn?[...xn]:[]}function qc(r){if(!kn)return;let e={};for(let[t,i]of xn){let n=t.path&&r(t)?i.note():void 0;n&&(e[t.path]=n)}try{sessionStorage.setItem(Us,JSON.stringify({session:Ra(kn),maps:{...za,...e}}))}catch{}}function Ks(){kn="",xn=new Map,za={};try{sessionStorage.removeItem(Us)}catch{}}function Xh(r){try{let e=JSON.parse(sessionStorage.getItem(Us)??"");return e.session===Ra(r)&&e.maps?e.maps:{}}catch{return{}}}var Uh=400,Yh=3,Kh=200,qh=new Set,Va=class{constructor(e,t){this.ed=e;this.showTab=t;this.live=e.live,this.live.view=this,this.game=new Pa(this),this.panel=new Ia(this);let{goLive:i}=e.parts;i.className="dk-btn dk-live-go",i.replaceChildren(this.lamp,this.state,ge("down",12)),ct(i,e.act.goLive),this.top.append(this.tray,i);let n=Ba,a=Z.session,o=()=>{n!==Ba||a!==Z.session||qc(s=>e.isOpen(s))};window.addEventListener("pagehide",o,{signal:e.signal}),e.signal.addEventListener("abort",()=>{clearTimeout(this.followTimer),!(n!==Ba||a!==Z.session)&&(o(),mr=this.live.active)},{once:!0}),mr=!1,queueMicrotask(()=>!e.signal.aborted&&this.live.look()),this.relabel()}ed;showTab;onlyItsMap=!0;live;top=u("div","dk-row dk-live-top");game;panel;following=!1;play=de("play","",()=>{this.live.togglePause()});pause=de("pause","",()=>{this.live.togglePause()});step1=de("step","",()=>{this.live.step(1)});step10=de("step10","",()=>{this.live.step(10)});tray=u("div","dk-tray",this.play,this.pause,this.step1,this.step10);lamp=u("span","dk-lamp");state=u("span","dk-cut");tried;next;menu;lookedAt="";followTimer=0;wantsItsMap=!1;closing=!1;pushing=!1;lastTick=0;wasLost=!1;drawnTone;drawnPhase="idle";sure=new WeakSet;get doc(){return this.ed.state().doc}get silent(){return this.live.active&&this.live.missed>=Yh}get isTest(){let{live:e,tried:t}=this;return t&&!e.ready&&!e.lost?t.by==="test":e.mode==="managed"}get serverName(){let{live:e}=this;return this.isTest?P("lv_test"):e.instanceName||e.instanceId||Jh(e.url)||P("lv_server")}get itsMap(){let{currentMap:e,mapFiles:t}=this.live;return e?.name||t[0]?.split("/").at(-1)||""}get pending(){let{live:e}=this;return e.sessionId&&(e.ready||e.lost)?Ys(e.sessionId,this.doc):void 0}get stateText(){let{live:e}=this,t=e.tick;return e.phase==="idle"?P("dk_goLive"):e.phase==="error"?P(this.isTest?"lv_failed":"lv_attachFailed"):this.silent?P("lv_silent"):e.lost?P("lv_lost"):e.phase==="booting"||!e.pauseKnown?this.isTest?P("lv_starting",{n:e.bootSeconds}):P("lv_attaching"):P(e.paused?"lv_paused":"lv_running",{n:t})}get tone(){let{live:e}=this;if(e.phase!=="idle")return e.phase==="error"?"bad":this.silent||e.lost?"lost":e.ready&&e.pauseKnown&&!e.paused?"ok":"warn"}text(e,t={}){return P("lv_"+e,t)}relabel(){let e=[[this.play,"lv_play"],[this.pause,"lv_pause"],[this.step1,"lv_step1"],[this.step10,"lv_step10"]];for(let[t,i]of e)t.title=P(i),t.setAttribute("aria-label",t.title);this.game.relabel(),this.panel.relabel(),this.draw()}draw(){let{live:e,tone:t}=this,{goLive:i}=this.ed.parts;if(this.noticeRestart(),this.drawnPhase!==e.phase){let a=e.phase==="booting"&&!e.lost;this.drawnPhase=e.phase,a&&!this.ed.desk.layout.gameView&&this.ed.desk.saveLayout({gameView:!0})}if(this.wantsItsMap&&e.ready&&e.pauseKnown&&this.goToItsMap(),e.ready&&this.isTest&&e.url&&!e.gameOpen&&this.ed.desk.layout.gameView){e.showGame(!0);return}this.tray.hidden=!e.ready;let n=e.busy||!e.pauseKnown;this.play.disabled=n||!e.paused,this.pause.disabled=n||e.paused,this.step1.disabled=this.step10.disabled=n,this.lamp.hidden=!t,this.lamp.className="dk-lamp "+t,Ot(this.state,this.stateText),i.title=t?`${this.serverName}: ${this.stateText}`:P("dk_goLive"),i.setAttribute("aria-label",i.title),this.game.draw(),this.panel.draw(),this.refreshMenu(),this.drawnTone!==t&&(this.drawnTone=t,this.ed.desk.fit(),this.ed.desk.changed(),this.ed.act.redraw())}drawControls(){this.draw()}drawBoot(){this.draw()}drawGame(){this.live.gameOpen&&!this.ed.desk.layout.gameView&&this.showGameView(!0),this.game.draw()}drawObjects(){this.panel.draw()}drawPlayers(){this.draw()}drawConnection(){this.draw()}open(){this[this.live.active?"next":"tried"]={by:"server",id:this.live.wantedInstance},this.wantsItsMap=!0,this.showGameView(!0),this.showTab(),this.draw()}askForPlayer(){this.showTab(),this.panel.askForPlayer()}ended(e){e&&Ks(),e&&!this.closing&&N(P("lv_stopped")),this.closing=!1,this.following=!1,this.draw(),e||this.live.fetchStatus(!0)}async ask(e){if(e.do==="end"&&this.closing)return!0;let t=Xc(e,this.facts(e));if(!t)return!0;let i=([a,o])=>P("lv_"+a,o),n=await ei(t.body.map(i).join(`
`),{title:i(t.title),confirmLabel:P("lv_"+t.confirm),danger:t.danger,signal:this.live.signal});return e.do==="replace"&&(n?this.tried=this.next:this.wantsItsMap=!1),n}facts(e){let{live:t}=this,i=e.do==="end"||e.do==="replace"?t.ownPlayer:void 0;return{managed:this.isTest,paused:t.paused&&t.pauseKnown,lost:t.lost||this.silent,name:this.serverName,players:t.clients.filter(n=>n!==i).length,unpushed:this.unpushed(),checkpoints:t.snapshots.length,object:e.do==="delete"?t.atoms.find(({id:n})=>String(n)===e.id)?.name??"":""}}unpushed(){let{live:e,ed:t}=this;return this.pending?fr(e.sessionId).reduce((i,[n,a])=>i+(t.isOpen(n)&&(e.relation(n)==="same"||this.sure.has(n))?a.count:0),0):0}startTest(){this.begin({by:"test"},()=>this.live.startManaged())}attach(e){this.begin({by:"server",id:e},()=>this.live.attachInstance(e))}retry(e){let{tried:t}=this;t?.by==="address"||!t&&!this.isTest?this.askAddress(e):t?.by==="server"?this.attach(t.id):this.startTest()}begin(e,t){this.live.active?this.next=e:this.tried=e,t().then(()=>{this.live.ready&&!this.live.pauseKnown&&this.live.fetchStatus(!0)})}begins(){this.live.instanceId=this.live.instanceName="",this.live.frame.clear()}closeFailed(){this.closing=!0,this.live.stop()}showGameView(e){let{desk:t}=this.ed;t.layout.gameView!==e&&t.saveLayout({gameView:e}),!e&&this.live.gameOpen?this.live.showGame(!1):this.draw(),t.fit(),this.ed.act.redraw()}openMenu(){let{goLive:e}=this.ed.parts;this.live.look(),this.menu={handle:lt(e,()=>this.menuItems(),{width:290}),key:this.menuKey()}}refreshMenu(){let{menu:e}=this;if(!e)return;let t=this.menuKey();e.key!==t&&(e.key=t,e.handle.refresh())}menuKey(){let{live:e}=this;return[e.phase,e.busy,e.instanceId,...e.instances.map(({id:t,name:i})=>`${t}:${i}`)].join("|")}menuItems(){let{live:e,ed:t}=this,i=t.state().index?.dme?.split(/[\\/]/).at(-1),n=e.active?e.instanceId:"",a=[{label:P("lv_startTest"),note:i,icon:"play",off:e.busy,run:()=>this.startTest()},...e.instances.length?[{label:P("lv_servers"),head:!0}]:[],...e.instances.map(({id:o,name:s})=>({label:s||o,icon:"server",off:e.busy||o===n,run:()=>this.attach(o),...o===n?{on:!0}:{}})),{label:P("lv_byAddress"),icon:"access",off:e.busy,run:()=>this.askAddress(t.parts.goLive)}];return e.active?[{label:this.serverName,note:this.itsMap,head:!0},{label:P("lv_showLive"),icon:"pulse",run:this.showTab},...t.desk.layout.gameView?[]:[{label:P("lv_showGame"),icon:"monitor",run:()=>this.showGameView(!0)}],this.endItem(),{line:!0},{label:P("lv_elsewhere"),head:!0},...a]:a}endItem(){return this.isTest?{label:P("lv_stopTest"),icon:"stop",off:this.live.stopping,run:()=>this.live.stop()}:{label:P("lv_detach"),icon:"unlink",off:this.live.stopping,run:()=>this.live.stop()}}askAddress(e){let{live:t}=this,i=te(t.address,"text"),n=te("","password");i.spellcheck=!1,n.autocomplete="off",i.oninput=()=>{t.address=i.value,o.disabled=!i.value.trim()};let a=Yi("lv_attach",[tt("lv_address",i),tt("lv_token",n)],()=>{let l=n.value;n.value="",s(),this.begin({by:"address"},()=>t.attachAddress(i.value,l))});a.classList.add("dk-live-address");let o=a.querySelector("button"),s=La(e,a);i.focus(),i.select()}goToItsMap(){this.wantsItsMap=!1,this.live.mapFiles.length&&this.live.relation()==="other"&&this.live.openServerMap()}documentChanged(){this.pending?.update(),this.live.documentChanged(),this.draw()}marks(){let e=this.ownPending;return e&&(e.tiles.get(this.doc.z)??qh)}get missingTiles(){return this.ownPending?.count??0}get ownPending(){let{pending:e}=this;if(!e)return;let t=this.live.relation();return t==="same"||t==="unknown"&&!this.doc.isLiveSnapshot||this.sure.has(this.doc)?e:void 0}toneOf(e){return e&&this.live.phase!=="error"&&this.live.relation(e)==="same"?this.tone:void 0}pushKind(){let e=this.pending?.count??0;return e?{label:P("lv_pushN",{n:e}),title:P("lv_pushNTip",{n:e}),n:e}:{label:P("lv_push"),title:P(this.ed.state().selection?"lv_pushSelection":"lv_pushTile"),n:e}}async push(){if(!(this.pushing||!this.live.ready)){this.pushing=!0;try{await this.pushMap()}finally{this.pushing=!1}}}async pushMap(){let{live:e,doc:t,pending:i}=this,n=i?.edits()??[],a=n.length?n:this.chosenTiles();if(!a.length)return N(P("lv_nothingToPush"));let o=e.relation(t);if(o!=="same"&&!this.sure.has(t)){let l=t.path?.split("/").at(-1)||this.ed.maps().find(({active:d})=>d)?.name||P("dk_map"),c=o==="other"?this.itsMap:"";if(!await this.ask({do:"push",map:l,game:c,tiles:a.length}))return;o==="unknown"&&this.sure.add(t)}let s=0;for(let l of Kc(a)){if(this.doc!==t||!await e.send(l,!0))break;i?.pushed(l),s+=l.length}s&&N(P("lv_pushed",{n:s})),this.draw(),this.ed.act.redraw()}chosenTiles(){let{doc:e,selection:t,tile:i}=this.ed.state(),n=[],a=t??(i&&{...i,width:1,height:1});if(!a)return n;for(let o=a.y;o<a.y+a.height;o++)for(let s=a.x;s<a.x+a.width;s++){let l=e.getStack(s,o);l&&n.push({x:s,y:o,z:e.z,stack:l.map(le)})}return n}pulled(e,t){this.live.sessionId&&Ys(this.live.sessionId,e).pulled(t)}async saveCheckpoint(e){if(!await this.live.saveCheckpoint(e))return!1;for(let[,t]of fr(this.live.sessionId))t.save(this.live.snapshot);return this.draw(),!0}rewound(e){this.lastTick=0;for(let[,t]of fr(this.live.sessionId))t.rewind(e);this.ed.act.redraw()}noticeRestart(){let{live:e}=this;if(e.lost&&(this.wasLost=!0),!e.ready)return;if(this.lastTick-e.tick>(this.wasLost?0:Kh))for(let[,i]of fr(e.sessionId))i.rewind("");this.wasLost=!1,this.lastTick=e.tick}setFollowing(e){this.following=e,e&&this.follow(),this.draw()}lookingAt(){let{camera:e,doc:t}=this.ed.state();return`${Math.round(e.x)},${Math.round(e.y)},${t.z}`}cameraMoved(){if(!this.following)return;let e=this.lookingAt();e!==this.lookedAt&&(this.lookedAt=e,clearTimeout(this.followTimer),this.followTimer=window.setTimeout(()=>this.follow(),Uh))}follow(){if(!this.following||!this.live.ownPlayer)return;this.lookedAt=this.lookingAt();let[e,t,i]=this.lookedAt.split(",").map(Number),{width:n,height:a}=this.doc;this.live.follow(Math.max(1,Math.min(n,e)),Math.max(1,Math.min(a,t)),i)}},mr=!1,Ba=0;function Jc(){Ba++,mr=!1,Ks()}function Qc(){let r=mr;return mr=!1,r}function Ot(r,e){r.textContent!==e&&(r.textContent=e)}function Jh(r){try{return new URL(r).host}catch{return""}}function qs(r,e,t,i,n=[]){let a=u("div","dk-dock-tabs"),o=u("div","dk-rail"),s=u("aside",`dk-dock dk-dock-${r}`,a,...e.map(l=>l.body),...n,o);return a.setAttribute("role","tablist"),{root:s,draw(l,c){s.classList.toggle("dk-folded",!c),a.replaceChildren(...e.map(d=>{let h=u("button","dk-dock-tab",ge(d.icon,14),u("span","dk-cut",P(d.label)));return h.type="button",h.setAttribute("role","tab"),h.setAttribute("aria-selected",String(d.id===l)),h.onclick=()=>t(d.id),h}),u("span","dk-gap"),de(r==="left"?"dock":"dockRight",P("dk_foldPanel"),i,14)),o.replaceChildren(...e.map(d=>de(d.icon,P(d.label),()=>t(d.id))));for(let d of e){let h=!c||d.id!==l;d.body.hidden&&!h&&d.show?.(),d.body.hidden=h}for(let d of n)d.hidden=!c}}}var Js=500;function ed({kinds:r,signal:e,shown:t,demo:i,current:n,extra:a}){let o=te("","search"),s=u("div","dk-tray full"),l=u("div","dk-files-list"),c=u("div","dk-pane dk-files",u("div","dk-pane-head",u("label","dk-in",ge("search",14),o),a),r.length>1&&u("div","dk-pane-head",s),l),d=r[0],h=0,f=0;return o.spellcheck=!1,o.oninput=()=>{clearTimeout(h),h=window.setTimeout(x,160)},e.addEventListener("abort",()=>clearTimeout(h),{once:!0}),b(),{root:c,refresh:b};function b(){o.placeholder=P("dk_findFile"),o.setAttribute("aria-label",o.placeholder),s.replaceChildren(...r.map(T=>{let v=u("button","",P(T.label));return v.type="button",v.setAttribute("aria-pressed",String(d===T)),v.onclick=()=>{d=T,b()},v})),t()&&x()}async function x(){let T=++f;if(Z.demo&&!i){l.replaceChildren(u("p","dk-empty",P("dk_noFiles")));return}try{let v=await Z.request(d.route,{query:{q:o.value.trim(),limit:Js},wrap:d.wrap??"files",signal:e});T===f&&l.replaceChildren(...k(v.map(L=>L.path))),l.querySelector(".on")?.scrollIntoView({block:"nearest"})}catch(v){T===f&&!e.aborted&&l.replaceChildren(u("p","dk-empty",v.message))}}function k(T){if(!T.length)return[u("p","dk-empty",P("dk_noFiles"))];let v="",L=T.sort((_,y)=>_.localeCompare(y)).flatMap(_=>{let y=_.lastIndexOf("/"),w=_.slice(0,Math.max(0,y)),E=w!==v?[u("div","dk-folder dk-cut",w||"/")]:[];v=w;let{open:M}=d,C=u("button","dk-li dk-li-name"+(_===n?.()?" on":""),ge(d.icon,14),u("span","dk-cut",_.slice(y+1)));return C.type="button",C.title=_,C.onclick=()=>M(_),E[0]&&(E[0].title=w),[...E,C]});return T.length>=Js&&L.push(u("p","dk-empty",P("dk_filesLimit",{n:Js}))),L}}var Qh={brush:"B",line:"L",connect:"C",rect:"R",rect_outline:"",fill:"F",erase:"E",select:"S",paste:"V",move:"M",inspect:"I",pick:"P",pan:"Space",rotate:"Q",mirrorH:"H",mirrorV:"J",grid:"G",fit:"0",open:"Ctrl O",save:"Ctrl S",undo:"Ctrl Z",redo:"Ctrl Y",copy:"Ctrl C",find:"Ctrl F",palette:"Ctrl K",slot:"",level:"",next:"",previous:"",goto:"",deselect:"Esc",reset:"",holdPick:"Alt",holdErase:"X"},ef={brush:"1",rect:"2",select:"3",move:"4",slot:"Shift",level:"Ctrl Up",next:"F3",previous:"Shift F3",goto:"Ctrl G",deselect:"Ctrl D",reset:"F5",holdPick:"S",holdErase:"D"},Ft=(r,e)=>(r==="strongdmm"?ef[e]:void 0)??Qh[e],td={KeyS:"pick",KeyD:"delete",KeyR:"replace"};function id(r){let e=r.ctrlKey||r.metaKey,t=Number(/^Digit([1-9])$/.exec(r.code)?.[1]??0);if(r.key==="F3")return{do:"hit",step:r.shiftKey?-1:1};if(r.key==="F5"&&!e)return{do:"reset"};if(e)return t>=1&&t<=4?{do:"layers",index:t-1}:r.key==="ArrowUp"?{do:"level",step:1}:r.key==="ArrowDown"?{do:"level",step:-1}:r.code==="KeyG"?{do:"goto"}:r.code==="KeyD"?{do:"deselect"}:void 0;if(t&&r.shiftKey)return{do:"slot",index:t-1};if(t===1)return{do:"tool",tool:"brush"};if(t===2)return{do:"tool",tool:"rect"};if(t===3)return{do:"tool",tool:"select"};if(t===4)return{do:"tool",tool:"move"};if(t)return{do:"nothing"};let i=Qs(r.code);return i&&{do:"hold",held:i}}var Qs=r=>Object.hasOwn(td,r)?td[r]:void 0;var tf={left:[200,460],right:[280,520],bottom:[120,560],overview:[90,360]},rd=300,nf=620,nd={columns:[300,290],rows:[170,130]};var ad=()=>({left:240,right:318,bottom:220,overview:174,leftOpen:!0,rightOpen:!0,overviewOpen:!0,list:null,leftTab:"types",rightTab:"inspector",gameView:!0,gameShare:.5,spriteTab:"states",spriteGrid:!1,pixelGrid:!0,sections:{}});function eo(r,e){let[t,i]=tf[r];return typeof e=="number"&&Number.isFinite(e)?Math.round(Math.max(t,Math.min(i,e))):ad()[r]}function sd(r){return typeof r=="number"&&Number.isFinite(r)?Math.max(.2,Math.min(.8,r)):ad().gameShare}function od(r,e,t){let i=r<nf,n=i?e:r,[a,o]=i?nd.rows:nd.columns;return{stacked:i,size:Math.round(Math.max(Math.min(o,n/2),Math.min(n*t,n-a)))}}function Oa(r,e,t,i,n=r==="row"?-1:1){let a=u("div",`dk-sash dk-sash-${r}`);a.tabIndex=0,a.setAttribute("role","separator"),a.setAttribute("aria-orientation",r==="column"?"vertical":"horizontal");let o=d=>r==="column"?d.clientX:d.clientY,s=0,l=0,c=!1;a.addEventListener("pointerdown",d=>{d.button===0&&(c=!0,s=o(d),l=e(),a.setPointerCapture(d.pointerId))}),a.addEventListener("mousedown",d=>d.preventDefault()),a.addEventListener("pointermove",d=>{c&&t(l+(o(d)-s)*n)});for(let d of["pointerup","pointercancel"])a.addEventListener(d,()=>c=!1);return a.addEventListener("dblclick",i),a.addEventListener("keydown",d=>{let[h,f]=r==="column"?["ArrowLeft","ArrowRight"]:["ArrowUp","ArrowDown"];if(d.key==="Enter")i();else if(d.key===h)t(e()-16*n);else if(d.key===f)t(e()+16*n);else return;d.preventDefault(),d.stopPropagation()}),a}var rf=500,af={error:"close",warning:"warning",info:"more"};function ld(r){let e=te("","search"),t=u("div","dk-rows"),i=u("div","dk-list-bar"),n=u("p","dk-list-note"),a=u("div","dk-problems",i,n,t);return e.spellcheck=!1,e.oninput=l,o(),{root:a,refresh:o,warn:s,count:()=>r.state().lintDone?sf(r.state().lint):""};function o(){let{lint:c,lintBusy:d}=r.state();e.placeholder=P("dk_filterProblems"),e.setAttribute("aria-label",e.placeholder);let h=ut("warning",P(d?"dk_checking":"dk_check"),r.act.runLint);h.disabled=d;let f=ut("",P("dk_clearMarks"),r.act.clearLint);f.disabled=!c.length,i.replaceChildren(u("label","dk-in",ge("search",14),e),h,f,u("span","dk-gap"),de("close",P("dk_close"),()=>r.desk.showList(null))),s(),l()}function s(){n.hidden=!r.state().lintMissesEdits,n.textContent=P("dk_lintSavedFile")}function l(){let{lint:c,lintDone:d}=r.state(),h=e.value.trim().toLowerCase(),f=c.filter(b=>!h||`${b.message} ${b.code} ${b.path??""}`.toLowerCase().includes(h));if(!f.length){t.replaceChildren(u("p","dk-empty",P(d?c.length?"dk_nothingFound":"dk_noProblems":"dk_notChecked")));return}t.replaceChildren(...f.slice(0,rf).map(b=>{let x=u("button",`dk-row-line sev-${b.severity}`,ge(af[b.severity]??"more",13),u("span","dk-cut",b.message),u("span","dk-note dk-cut",b.code),u("span","dk-note",`${b.x}, ${b.y}, ${b.z}`));return x.type="button",x.title=b.message,x.onclick=()=>r.act.jump(b.x,b.y,b.z),x}))}}function sf(r){let e=i=>r.filter(n=>n.severity===i).length;return[["error","dk_errors"],["warning","dk_warnings"],["info","dk_notes"]].map(([i,n])=>[e(i),n]).filter(([i])=>i).map(([i,n])=>P(n,{n:i})).join(", ")||"0"}function cd(r){let e=u("div","dk-search-steps"),t=u("div","dk-search",r.search.root,e);return r.search.root.prepend(u("div","wb-srch-side",...r.search.root.querySelectorAll(".wb-srch-form, .wb-srch-replace"))),i(),{root:t,refresh:i,count:()=>r.search.hitCount?String(r.search.hitCount):""};function i(){let n=(s,l)=>{let c=Ft(r.desk.keys,l);return c?`${P(s)} (${c})`:P(s)},a=de("up",n("dk_previousHit","previous"),()=>r.search.step(-1)),o=de("next",n("dk_nextHit","next"),()=>r.search.step(1));a.disabled=o.disabled=!r.search.hitCount,e.replaceChildren(a,o,de("close",P("dk_close"),()=>r.desk.showList(null)))}}function br(r,e,t){let{doc:i,filter:n,index:a}=r.state(),o=i.getStack(e,t)??[],s=c=>mt(c,n,a?.types[c.path]),l=o.map(c=>c.kind!=="turf"&&c.kind!=="area"&&s(c)).lastIndexOf(!0);return l>=0?l:Math.max(0,o.findIndex(c=>c.kind==="turf"))}function ja(r,e,t,i){let{doc:n,index:a,clipboard:o,brush:s,filter:l}=r.state(),c=n.getStack(e,t),d=c?.[i];if(!c||!d)return[];let h=a?.types[d.path],f=r.desk.keys,b=d.kind==="turf"||d.kind==="area",x=c.map((L,_)=>_).filter(L=>c[L].kind!=="turf"&&c[L].kind!=="area"),k=We(d,l,h),T=/^'(.*)'$/.exec(d.vars.find(L=>L.key==="icon")?.value.trim()??"")?.[1]??h?.icon,v=(L,_=i)=>{L&&(r.inspector.select(_),r.act.mutated())};return[{label:P("dk_useAsBrush"),icon:"pick",key:Ft(f,"pick"),run:()=>r.act.setBrush(d)},{label:P("dk_copyTile"),icon:"copy",key:Ft(f,"copy"),run:()=>r.act.copyTile(e,t)},{label:P("dk_paste"),icon:"paste",off:!o,run:()=>r.act.pasteAt(e,t)},{label:P("dk_duplicate"),icon:"duplicate",off:k||b,run:()=>!k&&v(n.duplicateStackItem(e,t,i),i+1)},{label:P("dk_delete"),icon:"trash",key:"Del",off:k||b&&c.filter(L=>L.kind===d.kind).length<2,run:()=>!k&&v(n.deleteStackItem(e,t,i),Math.max(0,i-1))},{line:!0},{label:P("dk_moveUp"),icon:"up",off:k||b||i===x.at(-1),run:()=>!k&&v(n.reorderStack(e,t,i,i+1),i+1)},{label:P("dk_moveDown"),icon:"arrowDown",off:k||b||i===x[0],run:()=>!k&&v(n.reorderStack(e,t,i,i-1),i-1)},{label:P("dk_rotate"),icon:"rotate",off:k,run:()=>{if(k)return;let L=c.map(le);L[i]=Jn(d,a),v(n.setTileStack(e,t,L))}},{label:P("dk_clean"),icon:"clean",off:k||!d.vars.length,run:()=>!k&&void hd(r,e,t,[i])},{line:!0},{label:P("dk_findAll"),icon:"search",run:()=>r.act.findAll(d.path)},{label:P("dk_replaceAll"),icon:"replace",off:k||s.kind!==d.kind||!!r.state().stamp,run:()=>!k&&void of(r,d.path,s)},{label:P("dk_showInTypes"),icon:"tree",run:()=>r.act.showInTypes(d.path)},{label:P("dk_openIcon"),icon:"image",off:!T,run:()=>T&&r.desk.openSprite(T)},{line:!0},{label:P("dk_saveTile"),icon:"blocks",run:()=>r.act.saveTile(e,t)}]}function ud(r,e,t,i){let{doc:n,index:a}=r.state(),o=n.getStack(e,t)?.[i];return o?{label:a?.types[o.path]?.name||o.path.split("/").at(-1),icon:ii(r.atlas,o)}:{label:""}}function pd(r,e,t){let{doc:i,clipboard:n,filter:a,index:o}=r.state(),s=i.getStack(e,t)??[],l=s.some(c=>!We(c,a,o?.types[c.path]));return[{label:P("dk_tileAsBrush"),icon:"pick",run:()=>r.act.stampTile(e,t)},{label:P("dk_copyTile"),icon:"copy",key:Ft(r.desk.keys,"copy"),run:()=>r.act.copyTile(e,t)},{label:P("dk_paste"),icon:"paste",off:!n,run:()=>r.act.pasteAt(e,t)},{label:P("dk_saveTile"),icon:"blocks",run:()=>r.act.saveTile(e,t)},{line:!0},{label:P("dk_cleanTile"),icon:"clean",off:!l,run:()=>{hd(r,e,t,s.map((c,d)=>d))}}]}async function hd(r,e,t,i){let{doc:n,filter:a,index:o}=r.state(),s=n.getStack(e,t);if(!s)return;let l=i.filter(h=>s[h]&&!We(s[h],a,o?.types[s[h].path]));if(!l.length)return;let c=await r.inspector.defaultsFor(l.map(h=>s[h].path));if(r.state().doc!==n||n.getStack(e,t)!==s)return;let d=0;n.beginBatch("clean");for(let h of l)d+=n.sanitizePrefab(e,t,h,c(s[h].path)??{});n.commitBatch(),d&&r.act.mutated(),N(r.tr(d?"sanitizedCount":"sanitizeNone").replace("{n}",String(d)))}var fd=(r,e,t)=>P("dk_copied",{w:e,h:t,paste:Ft(r,"paste"),rotate:Ft(r,"rotate"),mirrorH:Ft(r,"mirrorH"),mirrorV:Ft(r,"mirrorV")});async function of(r,e,t){let{doc:i}=r.state(),n=i.z,a=i.countPath(e),o=P("dk_replaceAllAsk",{n:a,from:dd(e),to:dd(t.path)});if(!await ei(o,{title:P("dk_replaceAll"),confirmLabel:P("dk_replace"),signal:r.signal})||r.state().doc!==i||i.z!==n)return;let s=i.replacePath(e,t);s&&r.act.mutated(),N(P("dk_replaced",{n:s}))}var dd=r=>r.split("/").slice(-2).join("/");var lf=[["brush","line","connect","rect","rect_outline","fill"],["erase"],["select","move","paste"],["inspect","pick","pan"]],cf=[["area"],["turf"],["cables","pipes","disposals","decals","objects"],["mobs"]];function md(r){let{desk:e,parts:t,act:i,signal:n}=r,a,o=()=>e.keys==="strongdmm",s=V=>Ft(e.keys,V),l=ld(r),c=cd(r),d=ed({signal:n,shown:()=>e.layout.leftTab==="files",kinds:[{route:"atelier/dmm/list",icon:"map",label:"dk_maps",open:V=>i.openMap(V)},{route:"atelier/dmi/tree",icon:"image",label:"dk_sprites",open:V=>e.openSprite(V)}]}),h=u("button","dk-brush"),f=u("canvas","dk-thumb"),b=u("span","dk-cut"),x=de("pages",""),k=u("kbd","dk-slot-hint"),T=u("div","dk-slots",r.hotbar.slotsEl),v=u("div","dk-options",t.connectBar,t.pasteMode),L=u("div","dk-row",t.layers,t.grid,t.areaTint,t.multiZ,t.zSelect),_=u("div","dk-mapbar",h,k,T,x,v,u("span","dk-sep"),t.smart,u("span","dk-gap"),L),y=u("div","dk-tools"),w=u("button","wb2-tool-btn",ge("pick")),E=u("div","dk-loading");E.hidden=!0;let M=u("div","dk-center",_,t.banner,u("div","dk-map",y,t.viewport,E)),C=new Va(r,()=>ve("live")),A=C.game.root,$=["column","row"].map(V=>Oa(V,()=>V==="row"?A.offsetHeight:A.offsetWidth,G=>e.saveLayout({gameShare:sd(G/(V==="row"?z.clientHeight:z.clientWidth))}),()=>C.showGameView(!1),-1)),z=u("div","dk-stage",M,...$,A),O=u("span","dk-count"),j=u("button","dk-sec-head"),ae=u("div","dk-minimap",t.minimap),Q=Oa("row",()=>e.layout.overview,V=>{e.saveLayout({overview:eo("overview",V)}),i.redraw()},()=>$e()),J=u("section","dk-overview",u("header","",j),ae),pe=qs("left",[{id:"types",icon:"tree",label:"dk_types",body:r.tree.root},{id:"prefabs",icon:"blocks",label:"dk_prefabs",body:t.prefabs,show:i.loadPrefabs},{id:"files",icon:"folder",label:"dk_files",body:d.root,show:d.refresh}],V=>pt({leftTab:V}),()=>re("left",!1),[Q,J]),Ie=qs("right",[{id:"inspector",icon:"sliders",label:"dk_inspector",body:r.inspector.root},{id:"live",icon:"pulse",label:"dk_live",body:C.panel.root}],V=>pt({rightTab:V}),()=>re("right",!1)),he=V=>(V==="left"?pe:Ie).root.getBoundingClientRect().width,ie=V=>Oa("column",()=>he(V),G=>e.saveLayout({[V]:eo(V,G)}),()=>re(V,!1),V==="left"?1:-1),ee=ie("left"),fe=ie("right"),F=u("span","dk-hint dk-cut"),se=u("span","dk-state dk-cut"),ue=u("button","dk-coords"),ke=u("span","dk-area dk-cut"),Re=u("button","dk-ib","-"),Te=u("button","dk-zoom"),ze=u("button","dk-ib","+"),gt=de("target","",i.fit),jt=de("full","",vt),W=u("div","dk-row",F,se,ue,ke,u("span","dk-row dk-zooms",Re,Te,ze),gt,jt);for(let V of[h,w,j,ue,Re,Te,ze])V.type="button";Re.onclick=()=>i.zoom(1/1.25),ze.onclick=()=>i.zoom(1.25),Te.onclick=i.zoomReset,ct(ue,Mt),ct(h,()=>lt(h,kr(),{width:280})),ct(x,()=>lt(x,Ht(),{width:220})),w.onclick=i.pickOnce,j.onclick=$e,h.append(f,b,ge("down",12));let _t=de("down","",i.exportDialog,12),Ke={maps:r.maps,showMap:i.showMap,closeMap:i.closeMap,project:()=>r.state().index?.dme?.split(/[\\/]/).at(-1)?.replace(/\.dme$/i,"")??"",lists:{problems:l.root,search:c.root},counts:()=>({problems:l.count(),search:c.count()}),onList(V){V==="search"&&!r.search.isOpen&&i.openSearch(),V==="problems"&&!r.state().lintDone&&!r.state().lintBusy&&i.runLint()},top:{live:C.top,history:u("div","dk-row",t.undo,t.redo),save:u("div","dk-row dk-save",t.save,_t)},status:W,openMenu:()=>[{label:P("dk_openMap"),icon:"open",key:s("open"),run:()=>it(i.openDialog)},{label:P("dk_newMap"),icon:"map",run:()=>it(i.newDialog)}],projectMenu:Ct,find:V=>r.tree.find(V,12).map(({path:G,name:oe})=>({label:oe||G.split("/").at(-1),note:G,icon:ii(r.atlas,G),run:()=>it(()=>i.showInTypes(G))})),commands:Je,openMap:V=>i.openMap(V.path,V.width?V:void 0),beside:()=>C.game.shown?rd:0};t.workspace.replaceChildren(pe.root,ee,z,fe,Ie.root),t.frame.classList.add("dk-frame"),t.frame.replaceChildren(t.workspace),wr(),Sn(),e.attach(Ke,n),window.addEventListener("dmrun-desk-keys",Sn,{signal:n}),window.addEventListener("dmrun-desk-layout",Y,{signal:n});let Le=new ResizeObserver(ht);Le.observe(ae);let Ee=new ResizeObserver(Ge);Ee.observe(z);let U=0,rt=r.atlas.watch(()=>{U||=requestAnimationFrame(()=>{U=0,Ne()})});return n.addEventListener("abort",()=>{rt(),Le.disconnect(),Ee.disconnect(),cancelAnimationFrame(U)},{once:!0}),{live:C,sync:xr,status:Fe,relabel:Sn,showInspector:ve,keydown:Sr,keyup:ni,release:Wi,problems(){l.refresh(),e.changed()},hits(){c.refresh(),e.changed()},menuAt(V,G,oe){let Be=br(r,V.x,V.y);i.selectTile(V.x,V.y,Be),lt({x:G,y:oe},ja(r,V.x,V.y,Be),{width:262,search:P("dk_search"),title:ud(r,V.x,V.y,Be)})},busy(V){E.textContent=V&&P("dk_opening",{name:V}),E.hidden=!V,e.changed()},get held(){return a},get strong(){return o()}};function pt(V){e.saveLayout({...V,["leftTab"in V?"leftOpen":"rightOpen"]:!0}),Y()}function Y(){let{leftTab:V,rightTab:G,leftOpen:oe,rightOpen:Be,overviewOpen:wt}=e.layout;pe.draw(V,oe),Ie.draw(G,Be),ee.hidden=!oe,fe.hidden=!Be,Q.hidden=!oe||!wt,ae.hidden=!wt,j.setAttribute("aria-expanded",String(wt)),Ge(),j.replaceChildren(ge(wt?"down":"right",12),u("b","",P("dk_overview")),O),i.redraw()}function re(V,G){e.saveLayout(V==="left"?{leftOpen:G}:{rightOpen:G}),Y()}function $e(){e.saveLayout({overviewOpen:!e.layout.overviewOpen}),Y()}function vt(){let{leftOpen:V,rightOpen:G}=e.layout,oe=!V&&!G;e.saveLayout({leftOpen:oe,rightOpen:oe}),Y()}function ve(V){pt({rightTab:V})}function Ge(){if(!z.clientWidth)return;let{stacked:V,size:G}=od(z.clientWidth,z.clientHeight,e.layout.gameShare);z.classList.toggle("is-stacked",V),z.classList.toggle("has-game",C.game.shown),A.style.flexBasis=`${G}px`}function ht(){let{width:V,height:G}=ae.getBoundingClientRect();V<1||G<1||t.minimap.width===Math.round(V)&&t.minimap.height===Math.round(G)||(t.minimap.width=Math.round(V),t.minimap.height=Math.round(G),i.redraw())}function wr(){let V={pick:w};for(let G of lf)y.append(...G.map(oe=>V[oe]??t.tools.get(oe)),u("hr"));y.append(t.rotate,t.mirrorH,t.mirrorV)}function Sn(){for(let[V,G]of t.tools)gr(G,P("dk_tool_"+V),s(V));gr(w,P("dk_tool_pick"),s("pick")),gr(t.rotate,P("dk_rotate"),s("rotate")),gr(t.mirrorH,P("dk_mirrorH"),s("mirrorH")),gr(t.mirrorV,P("dk_mirrorV"),s("mirrorV")),bt(t.undo,P("dk_undo"),s("undo")),bt(t.redo,P("dk_redo"),s("redo")),bt(t.smart,P("dk_smartReplace")),bt(t.layers,P("dk_layers")),bt(t.grid,P("dk_grid"),s("grid")),bt(t.areaTint,P("dk_areaColors")),bt(t.multiZ,P("dk_levelsBelow")),bt(x,P("dk_slotPages"),"[ ]"),bt(ue,P("dk_goTo"),s("goto")),bt(Te,P("dk_zoomReset")),bt(ze,P("dk_zoomIn")),bt(Re,P("dk_zoomOut")),bt(gt,P("dk_wholeMap"),s("fit")),bt(jt,P("dk_mapOnly")),bt(_t,P("dk_saveOptions")),bt(t.zSelect,P("dk_level"),s("level")),C.relabel(),k.textContent=s("slot"),k.hidden=!s("slot"),r.tree.refreshLocale(),r.inspector.refresh(),l.refresh(),c.refresh(),d.refresh(),Y(),xr(),e.changed()}function xr(){let{doc:V,brush:G,stamp:oe,tool:Be,clipboard:wt}=r.state();Ne(),b.textContent=oe?P("dk_tileBrush",{n:oe.length}):Zi(G.path),h.title=oe?P("dk_brush"):`${P("dk_brush")}, ${G.path}`,O.textContent=`${V.width} x ${V.height}`,t.pasteMode.hidden=Be!=="paste"||!wt;let Tt=Be==="connect"||!t.pasteMode.hidden;v.hidden=!Tt,l.warn(),T.hidden=x.hidden=Tt,k.hidden=Tt||!s("slot"),e.changed(),Fe()}function Ne(){let{brush:V,stamp:G}=r.state(),oe=G?.find(Be=>Be.kind==="obj"||Be.kind==="mob")??G?.[0]??V;Ni(f,ur(r.atlas,oe))}function Fe(){let{doc:V,hover:G,tile:oe,camera:Be,index:wt,readonly:Tt,draftFailed:Ti}=r.state(),ai=G??oe;vr(ue,ai?`${ai.x}, ${ai.y}`:`${V.width} x ${V.height}`);let Et=ai&&V.getStack(ai.x,ai.y)?.find(li=>li.kind==="area");vr(ke,Et?wt?.types[Et.path]?.name||Zi(Et.path):""),vr(Te,`${Math.round(Be.zoom/32*100)}%`);let{sheetsLoaded:Ut,spritesCached:Li}=r.atlas.getStats();ke.title=Et?.path??"",Te.title=`${P("dk_zoomReset")}, ${Ut} DMI, ${Li} spr`;let si=V.totalChangedTiles,oi=C.missingTiles;vr(se,[si?P("dk_tilesChanged",{n:si}):"",oi?P("lv_unpushed",{n:oi}):"",Ti?P("dk_draftFailed"):"",V.isLiveSnapshot?P("dk_snapshot"):Tt?P("dk_readonly"):""].filter(Boolean).join(", ")),se.title=se.textContent??"",vr(F,Xe()),F.title=F.textContent??""}function Xe(){if(a==="delete")return P(Ha?"dk_held_deleteTile":"dk_held_delete");if(a==="replace")return P("dk_held_replace");if(a==="pick"||t.frame.dataset.mod==="pick")return P("dk_held_pick");if(t.frame.dataset.mod==="erase")return P("dk_held_delete");let{tool:V,selection:G}=r.state();return V==="move"?P("dk_hintMove"):V==="select"&&G?P("dk_hintSelection",{key:s("deselect")}):o()?P("dk_hintStrong"):V==="brush"?P("dk_hintBrush",{pick:s("holdPick"),erase:s("holdErase")}):""}function Zi(V){return r.state().index?.types[V]?.name?.replace(/\\(?:improper|proper)\s?/g,"")||V.split("/").at(-1)||V}function kr(){let{brush:V}=r.state(),G=r.tree.recentPaths().slice(0,12);return[{label:P("dk_storeSlot"),icon:"download",run:()=>r.hotbar.storeCurrentBrush()},{label:P("dk_showInTypes"),icon:"tree",run:()=>i.showInTypes(V.path)},...G.length?[{label:P("dk_recent"),head:!0}]:[],...G.map(oe=>({label:Zi(oe),note:oe,icon:ii(r.atlas,oe),run:()=>i.showInTypes(oe)}))]}function Ht(){let V=r.hotbar.pageList(),G=V.findIndex(oe=>oe.active);return[...V.map((oe,Be)=>({label:oe.name,on:oe.active,run:()=>r.hotbar.showPage(Be)})),{line:!0},{label:P("dk_newPage"),icon:"plus",run:()=>r.hotbar.addCustomPage()},{label:P("dk_removePage"),icon:"trash",off:V[G]?.builtin!==!1||V.length<2,run:()=>r.hotbar.removePage(G)},{label:P("dk_storeSlot"),icon:"download",run:()=>r.hotbar.storeCurrentBrush()}]}function Ct(){let{index:V,canSwitchProject:G}=r.state(),oe=V&&(V.type_count??Object.keys(V.types).length);return[{label:V?V.dme||".dme":P("dk_noProject"),head:!0},...oe?[{label:P("dk_typeCount",{n:oe}),head:!0}]:[],{label:P("dk_rescan"),icon:"reset",run:i.rescan},...G?[{label:P("dk_switchProject"),icon:"folder",run:i.switchProject}]:[]]}function Je(){return[{label:P("dk_list_search"),icon:"search",key:s("find"),run:()=>it(i.openSearch)},{label:P("dk_check"),icon:"warning",run:()=>it(i.runLint)},{label:P("dk_goTo"),icon:"target",key:s("goto"),run:()=>it(Mt)},{label:P("dk_wholeMap"),icon:"full",key:s("fit"),run:()=>it(i.fit)},{label:P("dk_saveOptions"),icon:"download",run:()=>it(i.exportDialog)},{label:P("dk_resetLayout"),icon:"dock",key:s("reset"),run:e.resetLayout}]}function it(V){e.showMap(),V()}function Mt(){let{doc:V,tile:G}=r.state(),oe=te(G?`${G.x}, ${G.y}, ${V.z}`:"","text");oe.setAttribute("aria-label",P("dk_goTo"));let Be=La(ue,Yi(P("dk_go"),[oe],()=>{let[wt,Tt,Ti=V.z]=(oe.value.match(/\d+/g)??[]).map(Number);if(!V.contains(wt,Tt)||!V.zLevels.includes(Ti)){oe.select();return}Be(),i.jump(wt,Tt,Ti)}));oe.focus(),oe.select()}function Sr(V){if(Ha=V.altKey,V.key==="Delete"&&!V.ctrlKey&&!V.metaKey&&!r.state().selection)return $t(V);if(!o())return!1;let G=id(V);return G?(V.preventDefault(),V.repeat&&G.do!=="hit"&&G.do!=="level"||(G.do==="tool"?i.setTool(G.tool):G.do==="slot"?r.hotbar.selectSlot(G.index):G.do==="layers"?i.toggleLayers(cf[G.index]):G.do==="level"?i.stepLevel(G.step):G.do==="hit"?r.search.step(G.step):G.do==="goto"?Mt():G.do==="deselect"?i.deselect():G.do==="reset"?e.resetLayout():G.do==="hold"&&ri(G.held)),!0):(V.key==="Alt"&&Fe(),!1)}function $t(V){let G=r.inspector.selected;if(!G||!r.state().tileChosen)return!1;V.preventDefault();let{doc:oe,filter:Be,index:wt}=r.state(),Tt=oe.getStack(G.x,G.y)?.[G.index];return!Tt||We(Tt,Be,wt?.types[Tt.path])||oe.deleteStackItem(G.x,G.y,G.index)&&(r.inspector.select(Math.max(0,G.index-1)),i.mutated()),!0}function ni(V){Ha=V.altKey,a&&Qs(V.code)===a?ri(void 0):V.key==="Alt"&&Fe()}function ri(V){a=V,a==="pick"?t.frame.dataset.mod="pick":a==="delete"?t.frame.dataset.mod="erase":delete t.frame.dataset.mod,Fe(),i.redraw()}function Wi(){Ha=!1,a&&ri(void 0)}}var Ha=!1;function gr(r,e,t){let i=r.querySelector("kbd");i||r.append(i=u("kbd")),i.textContent=t.length<3?t:"",bt(r,e,t)}function bt(r,e,t=""){r.title=t?`${e} (${t})`:e,r.setAttribute("aria-label",e)}function vr(r,e){r.textContent!==e&&(r.textContent=e)}var bd=["dir","pixel_x","pixel_y","layer","plane","density","anchored","piping_layer"],gd=["icon","icon_state","color","alpha","opacity"],df=150,$a=class extends vn{constructor(t,i,n){super(t,i,n);this.desk=i;this.root.className="wb-insp-panel dk-insp",this.root.replaceChildren(this.scroller,this.foot)}desk;scroller=u("div","dk-insp-scroll");foot=u("div","dk-insp-foot");chosen;select(t){this.selectedStackIdx=t,this.chosen=this.selected,this.render()}get selected(){let t=this.tile&&this.desk.getDoc().getStack(this.tile.x,this.tile.y);return this.tile&&t?.[this.selectedStackIdx]?{...this.tile,index:this.selectedStackIdx}:void 0}async defaultsFor(t){return await Promise.all(t.map(i=>this.ensureTypeVars(i))),i=>this.getDefaultsMap(i)}render(){let t=this.root.contains(document.activeElement)?document.activeElement.dataset.var:void 0,i=this.scroller.scrollTop;this.draw(),this.scroller.scrollTop=i,t&&this.root.querySelector(`[data-var="${CSS.escape(t)}"]`)?.focus({preventScroll:!0})}refreshThumbs(){for(let t of this.scroller.querySelectorAll("canvas[data-stack-idx]")){let i=this.tile&&this.desk.getDoc().getStack(this.tile.x,this.tile.y)?.[Number(t.dataset.stackIdx)];i&&Ni(t,ur(this.atlas,i))}}draw(){let t=this.desk.getDoc(),i=this.tile&&t.getStack(this.tile.x,this.tile.y);if(this.foot.hidden=!i?.length,!this.tile||!i?.length){this.scroller.replaceChildren(u("p","dk-empty",P("dk_selectTile")));return}this.selectedStackIdx=Math.max(0,Math.min(this.selectedStackIdx,i.length-1));let n=i[this.selectedStackIdx],a=this.typeVarsCache.get(n.path);a||this.ensureTypeVars(n.path).then(()=>{!this.signal.aborted&&this.typeVarsCache.has(n.path)&&this.render()});let o=a??oa(n.path,this.desk.getIndex()?.types[n.path]),s={...this.tile,index:this.selectedStackIdx,prefab:n,schema:new Map(o.map(c=>[c.name,c])),changed:new Map(n.vars.map(c=>[c.key,c.value]))},l=u("div","dk-groups");this.scroller.replaceChildren(this.head(s),this.tileSection(s,i),this.finder(s,()=>this.drawGroups(l,s)),l),this.drawGroups(l,s),this.foot.replaceChildren(...this.addVariable(s))}head({x:t,y:i,index:n,prefab:a}){let o=u("button","dk-btn",ge("pick",14),u("span","",P("dk_useAsBrush")));o.type="button",o.onclick=()=>this.desk.onPickPrefab(a);let s=de("star",P("dk_star"),()=>{this.desk.onStar(a.path),this.render()});s.setAttribute("aria-pressed",String(this.desk.isStarred(a.path))),s.classList.add("dk-star");let l=de("more",P("dk_more"));ct(l,()=>lt(l,this.desk.objectMenu(t,i,n),{end:!0,width:262,search:P("dk_search")}));let c=u("div","dk-path",a.path);return c.title=a.path,u("header","dk-insp-head",this.thumb(a,n),u("div","dk-insp-title",u("b","dk-cut",this.typeName(a)),u("div","dk-row",o,u("span","dk-gap"),s,l)),c)}typeName(t){let i=t.vars.find(a=>a.key==="name")?.value;return(i&&Hi(i)||this.desk.getIndex()?.types[t.path]?.name||t.path.split("/").at(-1)||t.path).replace(/\\(?:improper|proper|the|The)\s?/g,"")}thumb(t,i){let n=ii(this.atlas,t);return n.dataset.stackIdx=String(i),n}tileSection({x:t,y:i},n){let a=this.desk.getDoc(),o=de("plus",P("dk_addToTile"));ct(o,()=>lt(o,[{label:P("dk_addBrush"),icon:"pick",note:this.typeName(this.desk.getActiveBrush()),run:()=>this.add(t,i,this.desk.getActiveBrush())},{label:P("dk_addPath"),icon:"tree",run:()=>this.askPath(t,i)}],{end:!0,width:280}));let s=de("more",P("dk_more"));ct(s,()=>lt(s,this.desk.tileMenu(t,i),{end:!0,width:280}));let l=u("div","dk-list"),c=n.map((b,x)=>x).filter(b=>n[b].kind!=="turf"&&n[b].kind!=="area").reverse(),d=["turf","area"].flatMap(b=>n.map((x,k)=>k).filter(x=>n[x].kind===b));for(let b of[...c,...d])l.append(this.stackRow(t,i,n,b));let h=a.diffTiles.has(a.tileIndex(t,i)),f=[P("dk_objects",{n:n.length}),h&&P("dk_changedTile")].filter(Boolean).join(", ");return this.section("tile",P("dk_tile",{x:t,y:i}),f,()=>[l],[o,s])}stackRow(t,i,n,a){let o=this.desk.getDoc(),s=n[a],l=this.desk.getIndex()?.types[s.path],c=s.kind==="turf"||s.kind==="area",d=u("button","dk-li-name",this.thumb(s,a),u("span","dk-cut",this.typeName(s)));d.type="button",d.title=s.path,d.onclick=()=>this.select(a);let h=u("div","dk-li"+(a===this.selectedStackIdx?" on":""),d);h.oncontextmenu=x=>{x.preventDefault(),this.select(a),lt({x:x.clientX,y:x.clientY},this.desk.objectMenu(t,i,a),{width:262,search:P("dk_search")})};let f=(x,k)=>{let T=u("span","dk-sign",ge(x,13));T.title=k,h.append(T)};mt(s,this.desk.getFilter(),l)||f("hidden",P("dk_hidden"));let b=We(s,this.desk.getFilter(),l);if(b&&f("lock",P("dk_locked")),a===this.selectedStackIdx){let x=de("duplicate",P("dk_duplicate"),()=>!b&&this.change(o.duplicateStackItem(t,i,a),a+1)),k=de("trash",P("dk_delete"),()=>!b&&this.change(o.deleteStackItem(t,i,a),a-1));x.disabled=b||c,k.disabled=b||c&&n.filter(T=>T.kind===s.kind).length<2,h.append(de("pick",P("dk_useAsBrush"),()=>this.desk.onPickPrefab(s)),x,k)}else c&&h.append(u("span","dk-note",s.kind));return!c&&!b&&this.allowOrder(h,t,i,a),h}allowOrder(t,i,n,a){let o="application/x-dmrun-stack";t.draggable=!0,t.ondragstart=s=>s.dataTransfer?.setData(o,String(a)),t.ondragover=s=>{s.dataTransfer?.types.includes(o)&&(s.preventDefault(),t.classList.add("dk-drop"))},t.ondragleave=()=>t.classList.remove("dk-drop"),t.ondrop=s=>{s.preventDefault(),t.classList.remove("dk-drop");let l=Number(s.dataTransfer?.getData(o)||NaN),c=this.desk.getDoc(),d=c.getStack(i,n),h=Number.isInteger(l)?d?.[l]:void 0,f=d?.[a],b=this.desk.getIndex()?.types;!h||!f||We(h,this.desk.getFilter(),b?.[h.path])||We(f,this.desk.getFilter(),b?.[f.path])||this.change(c.reorderStack(i,n,l,a),a)}}add(t,i,n){let a=this.desk.getDoc(),o=a.addStackItem(t,i,n);this.change(o,(a.getStack(t,i)??[]).map(s=>s.path).lastIndexOf(n.path))}askPath(t,i){let n=te("","text"),a=u("form","dk-add-path",n,u("button","dk-btn",P("dk_add")));n.placeholder="/obj/structure/table",n.spellcheck=!1,a.onsubmit=o=>{o.preventDefault();let s=n.value.trim();/^\/(?:obj|mob|turf|area)(?:\/\w+)+$/.test(s)?this.add(t,i,B(s)):n.focus()},this.scroller.querySelector(".dk-list")?.after(a),n.focus()}change(t,i){t&&(this.select(Math.max(0,i)),this.desk.onMutated())}finder(t,i){let n=te(this.varFilter,"search");return n.placeholder=P("dk_findVariables",{n:new Set([...t.schema.keys(),...t.changed.keys()]).size}),n.setAttribute("aria-label",n.placeholder),n.dataset.var=" find",n.oninput=()=>{this.varFilter=n.value,i()},u("div","dk-insp-find",u("label","dk-in",ge("search",14),n))}drawGroups(t,i){let{schema:n,changed:a,x:o,y:s,index:l}=i,c=[...new Set([...a.keys(),...n.keys()])],d=v=>v.map(L=>this.variable(L,i)),h=this.varFilter.trim().toLowerCase();if(h){let v=c.filter(_=>`${_} ${a.get(_)??n.get(_)?.default}`.toLowerCase().includes(h)).sort((_,y)=>Number(y.includes(h))-Number(_.includes(h))),L=u("div","dk-sec",...d(v.slice(0,df)));v.length||L.append(u("p","dk-empty",P("dk_nothingFound"))),t.replaceChildren(L);return}let f=[];if(a.size){let v=de("reset",P("dk_resetAll"),()=>{let L=this.desk.getDoc();L.beginBatch("reset");for(let _ of a.keys())L.mutateVar(o,s,l,_,null);L.commitBatch(),this.desk.onMutated()});f.push(this.section("changed",P("dk_changed"),String(a.size),()=>d([...a.keys()]),[v]))}let b=v=>v.filter(L=>n.has(L));f.push(this.section("placement",P("dk_placement"),"",()=>this.placement(b(bd),i)),this.section("appearance",P("dk_appearance"),"",()=>d(b(gd))));let x=new Set([...bd,...gd]),k=new Map;for(let v of n.values()){if(x.has(v.name))continue;let L=v.declared_on||i.prefab.path;k.set(L,[...k.get(L)??[],v.name])}let T=[...k].sort(([v],[L])=>L.split("/").length-v.split("/").length||v.localeCompare(L));for(let[v,L]of T)f.push(this.section(`type:${v}`,v,String(L.length),()=>d(L.sort()),[],!1));t.replaceChildren(...f)}section(t,i,n,a,o=[],s=!0){return _a(this.desk,t,i,n,a,o,s)}placement(t,i){let n=t.includes("pixel_x")&&t.includes("pixel_y"),a=(o,s,l)=>Mi(o,this.value(o,i),this.saves(i,o),s,l);return t.flatMap(o=>{if(!n||!o.startsWith("pixel_"))return[this.variable(o,i)];if(o==="pixel_y")return[];let s=u("div","dk-two",a("pixel_x","X","x"),a("pixel_y","Y","y"));return[dr("pixel_x, pixel_y",s,i.changed.has("pixel_x")||i.changed.has("pixel_y"))]})}variable(t,i){let{schema:n,changed:a}=i,o=n.get(t)?.declared_on,s=a.has(t),l=this.saves(i,t),c=s?de("reset",P("dk_reset"),()=>l(null),13):void 0,d=this.value(t,i),h=Hi(d);if(Ea(h)&&t!=="icon_state")return Ca(t,h,s,l,c,o);let f=dr(t,this.control(t,d,i),s,o);return c&&f.append(c),f}control(t,i,n){return t==="icon"?this.iconFile(t,i,n):t==="icon_state"?this.iconState(t,i,n):t==="piping_layer"?this.pipeLayer(t,i,n):Aa(t,i,n.schema.get(t)?.val_type,this.saves(n,t))}saves(t,i){return n=>this.set(t,i,n)}pipeLayer(t,i,n){let a=u("div","dk-tray full");for(let o of["1","2","3","4","5"]){let s=u("button","",o);s.type="button",s.setAttribute("aria-pressed",String(i.trim()===o)),s.onclick=()=>this.set(n,t,o),a.append(s)}return a}iconFile(t,i,n){let a=/^'(.*)'$/.exec(i.trim())?.[1],o=te(a??i,"text");o.spellcheck=!1,o.dataset.var=t,o.title=i,o.onchange=()=>{let l=o.value.trim().replace(/^'|'$/g,"");this.set(n,t,l?l==="null"?l:`'${l}'`:null)};let s=de("external",P("dk_openIcon"),()=>a&&this.desk.onOpenIcon(a),13);return s.disabled=!a,u("span","dk-in dk-val",u("span","dk-chip t-path",ge("image",12)),o,s)}iconState(t,i,n){let a=/^'(.*)'$/.exec(this.value("icon",n).trim())?.[1]??this.desk.getIndex()?.types[n.prefab.path]?.icon,o=Mi(t,i,this.saves(n,t),"","text");o.prepend(this.thumb(n.prefab,n.index));let s=a?this.atlas.getSheetStates(a):void 0,l=de("down",P("dk_chooseState"),void 0,12);return l.disabled=!a,ct(l,()=>lt(o,c=>{let d=c.toLowerCase();return(a&&this.atlas.getSheetStates(a)||s||[]).filter(f=>f.toLowerCase().includes(d)).slice(0,80).map(f=>({label:f||'""',icon:ii(this.atlas,qe(n.prefab,"icon_state",$i(f))),run:()=>this.set(n,t,$i(f))}))},{search:P("dk_search"),width:260,end:!0,empty:P("dk_nothingFound")})),o.append(l),o}addVariable(t){let i=te("","text"),n=te("","text");i.placeholder=P("dk_variable"),n.placeholder=P("dk_value"),i.spellcheck=n.spellcheck=!1;let a=()=>{let o=i.value.trim();if(!/^[A-Za-z_]\w*$/.test(o)){i.focus();return}this.set(t,o,n.value.trim()||"null"),N(`${o} = ${n.value.trim()||"null"}`)};for(let o of[i,n])o.setAttribute("aria-label",o.placeholder),o.onkeydown=s=>{s.key==="Enter"&&a()};return[u("label","dk-in",i),u("label","dk-in",n),de("plus",P("dk_addVariable"),a)]}value(t,{schema:i,changed:n}){return n.get(t)??i.get(t)?.default??""}set({x:t,y:i,index:n},a,o){this.desk.getDoc().mutateVar(t,i,n,a,o)&&this.desk.onMutated()}};function vd(r,e,t){return new Promise(i=>{let n=(c,d,h)=>{let f=u("button",d,c);return f.type="button",f.onclick=()=>{i(h),l.close()},f},a=t&&n(t,"primary","save"),o=n(P("dk_closeWithoutSaving"),"danger","drop"),s=n(P("cancel"),"","cancel"),l=zt(P("dk_closeAsk",{name:r}),u("p","muted",e),u("div","row dk-close-ask",a,o,s));l.addEventListener("close",()=>i("cancel"),{once:!0}),(a||s).focus()})}var yd=`/* DMRun World Studio 2.0 — 3-Pane SS13 Map Editor Workbench */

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
`;document.head.append(u("style","",yd));var to="dmrun.world2.prefabs.local",pf="dmrun.world2.minimap.pos.v1",hf="dmrun.world2.hotbar.pos.v1",ff={1:"↑",2:"↓",4:"→",8:"←",5:"↗",6:"↘",9:"↖",10:"↙"},wd={brush:"M19 3c2-1 3 0 2 2L11 16l-4-4z M7 12c-4 0-3 6-5 8 3 0 8 1 9-4",line:"M5 17 17 5 M3 17h4v4H3z M17 3h4v4h-4z",connect:"M4 6h7v6h2v6h7 M4 6m-2 0a2 2 0 1 0 4 0a2 2 0 1 0-4 0 M20 18m-2 0a2 2 0 1 0 4 0a2 2 0 1 0-4 0 M11 12h4",rect:"M3 5h18v14H3z",rect_outline:"M4 5h16v14H4z M8 9h8v6H8z",fill:"m3 12 9-9 9 9-9 9z M6 2l7 7 M6 14h12 M21 16v5",erase:"m3 14 11-11 7 7-11 11H8z M8 9l7 7 M9 21h12",select:"M3 6V3h3M10 3h4M18 3h3v3M3 10v4M21 10v4M3 18v3h3M10 21h4M18 21h3v-3",paste:"M9 9h12v12H9z M15 6V3H3v12h3",moveObject:"M3 12h9v9H3z M13 11l8-8 M15 3h6v6",inspect:"M19 11a8 8 0 1 0-16 0 8 8 0 0 0 16 0ZM17 17l5 5M8 11h6M11 8v6",pan:"M12 2v20M2 12h20M9 5l3-3 3 3M19 9l3 3-3 3M9 19l3 3 3-3M5 9l-3 3 3 3",undo:"m8 4-6 6 6 6 M3 10h12a6 6 0 0 1 6 6v3",redo:"m16 4 6 6-6 6 M21 10H9a6 6 0 0 0-6 6v3",rotate:"M3 4v6h6 M3 10a9 9 0 1 1 3 9",mirrorH:"M12 3v18 M4 8l5 4-5 4z M20 8l-5 4 5 4z",mirrorV:"M3 12h18 M8 4l4 5 4-5z M8 20l4-5 4 5z",grid:"M3 3h18v18H3z M9 3v18M15 3v18M3 9h18M3 15h18",layers:"M12 3 2 8l10 5 10-5-10-5z M2 13l10 5 10-5 M2 18l10 5 10-5",search:"M11 19a8 8 0 1 0 0-16 8 8 0 0 0 0 16z M21 21l-4.3-4.3",lint:"M12 2 2 20h20L12 2z M12 9v5 M12 17h.01",fit:"M9 3H3v6 M15 3h6v6 M9 21H3v-6 M15 21h6v-6",expand:"M3 9V3h6M15 3h6v6M3 15v6h6M15 21h6v-6",open:"M3 19V5h7l3 3h7v3M3 19l3-8h16l-3 8z",folder:"M3 7a2 2 0 0 1 2-2h5l2 2h7a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z",new:"M4 12h16M12 4v16",save:"M5 3h11l5 5v13H3V3h2z M7 3v6h9V3 M7 21v-7h10v7",export:"M12 3v12 M7 10l5 5 5-5 M4 17v4h16v-4",play:"M6 4v16l14-8z",panelLeft:"M3 4h18v16H3z M9 4v16",panelRight:"M3 4h18v16H3z M15 4v16",smart:"M13 2 3 14h7l-1 8 10-12h-7l1-8z",areaTint:"M12 3a9 9 0 1 0 9 9c0-1.5-1-2.5-2.5-2.5H16a2 2 0 0 1 0-4h2"};function je(r,e=16){let t=un.services.svg;return t("svg",{viewBox:"0 0 24 24",width:String(e),height:String(e),stroke:"currentColor","stroke-width":"1.75","stroke-linecap":"round","stroke-linejoin":"round",fill:r==="play"?"currentColor":"none","aria-hidden":"true"},t("path",{d:wd[r]??wd.new}))}function Za(r,e){let t=typeof e=="string"?new Blob([e],{type:"application/octet-stream"}):e,i=URL.createObjectURL(t),n=u("a");n.download=r,n.href=i,document.body.append(n),n.click(),n.remove(),setTimeout(()=>URL.revokeObjectURL(i),6e4)}var mf=new Intl.Collator(void 0,{numeric:!0,sensitivity:"base"}).compare;function yr(r){if(r.path)return r.path.split(/[\\/]/).at(-1)?.replace(/\.dmm$/i,"")??"map";if(r.displayTitle){let e=r.displayTitle.replace(/[^\w.-]+/g,"_").replace(/^_+|_+$/g,"");if(e)return e}return"untitled"}function Sd(r){let e=r.toDraftSnapshot();Za(`${yr(r)}.draft.json`,JSON.stringify(e,null,2))}function Md(r){r.doc?Sd(r.doc):Za(`${Si(r).replace(/\.dmm$/i,"")||"map"}.draft.json`,ne.drafts.raw(r.id)??"")}function xd(r,e){let t=[];for(let n=1;n<=r.height&&t.length<500;n++)for(let a=1;a<=r.width&&t.length<500;a++){let o=r.getStack(a,n);if(!o||o.length===0)continue;let s=0,l=0;for(let c of o)c.kind==="turf"&&s++,c.kind==="area"&&l++,e&&!e.types[c.path]&&c.path!=="/turf"&&c.path!=="/area"&&t.push({code:"unknown_type",severity:"warning",message:`Type not found in .dme index: ${c.path}`,x:a,y:n,z:r.z,path:c.path});s===0?t.push({code:"missing_turf",severity:"error",message:"Tile is missing a /turf",x:a,y:n,z:r.z}):s>1&&t.push({code:"duplicate_turf",severity:"warning",message:`Tile has ${s} /turf atoms`,x:a,y:n,z:r.z}),l===0?t.push({code:"missing_area",severity:"error",message:"Tile is missing an /area",x:a,y:n,z:r.z}):l>1&&t.push({code:"duplicate_area",severity:"warning",message:`Tile has ${l} /area atoms`,x:a,y:n,z:r.z})}return t}var ne=new Ta(new xa(Ic())),Fi,Na=!1;Z.worldDraft={confirmSwitch:()=>!ne.unsaved.length||ei(g("discard"),{danger:!0}),forget:()=>{ne.forget(),Jc(),delete document.documentElement.dataset.worldDirty,delete document.documentElement.dataset.pendingLiveInstance},recovery:()=>{let{unsaved:r}=ne,e=r.map(t=>Nt(r.length>1?`${g("exportDraft")}: ${Si(t)||g("untitled")}`:g("exportDraft"),()=>Md(t)));return e.length>1?u("div","stack",...e):e[0]}};window.addEventListener("beforeunload",r=>{if(Z.desk)for(let e of ne.list)ne.keep(e);ne.unsaved.length&&(r.preventDefault(),r.returnValue=!0)});function bf(r){if(!(r instanceof HTMLElement))return!1;let e=r.tagName;return e==="INPUT"||e==="TEXTAREA"||e==="SELECT"||r.isContentEditable}var io=!1;async function Fa(r,e){if(Z.demo)return null;if(io)return{cancelled:!0};io=!0;try{let t=await Z.request("system/pick-path",{method:"POST",body:r,signal:e});return!t||typeof t!="object"?null:{path:t.path,relative_path:t.relative_path??null,in_workspace:!!t.in_workspace,cancelled:!!t.cancelled}}catch(t){let i=t.status;if(i===403||i===404||i===501)return null;throw t}finally{io=!1}}function Td(r,e,t){let i=!!ne.active?.doc,n=Z.desk&&ne.recover(),a=i||!n?void 0:n;i||(ne.active=a?void 0:ne.add(dt.createStarterStation(),!0));let o=ne.active??ne.spare(dt.createStarterStation()),s=o.doc,l=Fi,c=pl(),d="brush",h=!0,f=!1,b=s.zLevels.length>1,x=!0,k=!1,T="replace",v=B("/turf/closed/wall"),L=null,_=null,y=null,w=null,E=!1,M=null,C=!1,A=!1,$=!1,z=!1,O=Z.desk,j,ae=!1;O?.keys==="strongdmm"&&(h=!1);let Q=!1,J=!1,pe="types",Ie="inspector",he=!1,ie=[],ee=[],fe=!1,F=!1,se=!1,ue=!1,ke=()=>!!document.documentElement.lang?.toLowerCase().startsWith("zh"),Re=ha(l),Te="cable",ze={cable:0,pipe:0,disposal:0},gt=Re.pipe[0]?.pipingLayer??2;function jt(){let p=Re[Te],m=Math.max(0,Math.min(p.length-1,ze[Te]??0)),S=p[m]??p[0];return{...S,pipingLayer:Te==="pipe"?gt:S.pipingLayer}}let W=i&&o.camera?{...o.camera}:{x:s.width/2+.5,y:s.height/2+.5,zoom:32},_t=0,Ke=0,Le=u("canvas","wb-canvas wb-map");Le.tabIndex=0,Le.setAttribute("role","application");let Ee=()=>Le.focus({preventScroll:!0}),U=(p=!1)=>{_t||e.aborted||(_t=requestAnimationFrame(()=>{_t=0,!e.aborted&&Zd()}))},rt=new Xr(()=>U());l&&rt.setIndex(l);let pt=new ra(Le,rt),Y=()=>{o.touched=!0,clearTimeout(Ke),Ke=window.setTimeout(()=>{ne.keep(o),xt()},1200)},re=new sa(rt,{onSelect:p=>{L=null,v=B(p),d==="inspect"||d==="pan"||d==="paste"||d==="select"||d==="connect"?Qe("brush"):Pe(),Ee()},onPinToHotbar:p=>{Ge.pinPath(p)}},e,O&&{rowHeight:26,thumb:Ni,mark:p=>ge({open:"down",closed:"right",star:"star",pin:"plus",favorites:"star",recent:"clock"}[p],13),placeholder:p=>P("dk_searchTypes",{n:p})}),$e={getDoc:()=>s,getFilter:()=>c,getIndex:()=>l,getActiveBrush:()=>le(v),onMutated:()=>{Ve()},onPickPrefab:p=>{L=null,v=le(p),re.revealPath(p.path),Qe("brush"),Pe(),Ee()},onCopyTileStamp:(p,m)=>{let S=Lt(s.getStack(p,m));S&&(L=S,Qe("brush"),N(`${g("stamp")} (${p}, ${m})`),Pe(),Ee())}},vt=O&&new $a(rt,{...$e,sections:()=>O.layout.sections,onSection:(p,m)=>O.saveLayout({sections:{...O.layout.sections,[p]:m}}),isStarred:p=>re.isFavorite(p),onStar:p=>re.toggleFavorite(p),onOpenIcon:O.openSprite,objectMenu:(p,m,S)=>ja(Wt,p,m,S),tileMenu:(p,m)=>pd(Wt,p,m)},e),ve=vt??new vn(rt,$e,e),Ge=new ca(rt,{getIndex:()=>l,captureCurrent:()=>{if(L)return{kind:"stamp",stack:Lt(L)??[],label:`${g("stamp")}(${L.length})`};let p=v.path.slice(v.path.lastIndexOf("/")+1)||v.path;return{kind:"prefab",prefab:le(v),label:p.length>10?p.slice(0,9)+"…":p}},onActivateSlot:p=>{p.kind==="prefab"?(L=null,v=le(p.prefab),re.setActivePath(v.path,!0)):L=Lt(p.stack),d==="inspect"||d==="pan"||d==="erase"||d==="paste"||d==="connect"?Qe("brush"):Pe(),Ee()}},e,O&&{thumb:Ni}),ht=new ua({getDoc:()=>s,onJumpTo:(p,m,S)=>{zr(p,m,S)},onHighlightsChanged:()=>{U(!0),j?.hits()},onMutated:()=>Ve(),onVisibility:p=>{p&&O?.layout.list!=="search"?O?.showList("search"):!p&&O?.layout.list==="search"&&O.showList(null)}},e);function wr(){let p=Le.getBoundingClientRect(),m=p.width||640,S=p.height||480,I=m/Math.max(4,W.zoom)*.5,D=S/Math.max(4,W.zoom)*.5;return{minX:Math.max(1,Math.floor(W.x-I)),maxX:Math.min(s.width,Math.ceil(W.x+I)),minY:Math.max(1,Math.floor(W.y-D)),maxY:Math.min(s.height,Math.ceil(W.y+D))}}function Sn(){if(E&&w){let p=wr();if(w.x>=p.minX&&w.x<=p.maxX&&w.y>=p.minY&&w.y<=p.maxY)return{x:Math.max(1,Math.min(s.width,Math.round(w.x))),y:Math.max(1,Math.min(s.height,Math.round(w.y))),z:s.z}}return{x:Math.max(1,Math.min(s.width,Math.round(W.x))),y:Math.max(1,Math.min(s.height,Math.round(W.y))),z:s.z}}function xr(){if(y)return{x:Math.max(1,Math.min(s.width,y.x)),y:Math.max(1,Math.min(s.height,y.y)),z:s.z,width:Math.max(1,Math.min(64,y.width)),height:Math.max(1,Math.min(64,y.height))};let{minX:p,maxX:m,minY:S,maxY:I}=wr();if(m-p+1>64){let D=Math.max(1,Math.min(s.width,Math.round(W.x)));p=Math.max(1,Math.min(s.width-63,D-32)),m=Math.min(s.width,p+63)}if(I-S+1>64){let D=Math.max(1,Math.min(s.height,Math.round(W.y)));S=Math.max(1,Math.min(s.height-63,D-32)),I=Math.min(s.height,S+63)}return{x:p,y:S,z:s.z,width:Math.max(1,Math.min(64,m-p+1)),height:Math.max(1,Math.min(64,I-S+1))}}let Ne=new va({getDoc:()=>s,getIndex:()=>l,getActiveBrush:()=>le(v),getSelectedTile:()=>w?{...w}:null,isSelectedTileExplicit:()=>E,getControlTargetTile:()=>Sn(),getSelectionRect:()=>y?{...y}:null,getViewportCaptureBounds:()=>xr(),onDocMutated:()=>Ve(),onStateChanged:()=>{Pe(),U(!0)},onRequestVvFocus:()=>{j?.showInspector("live"),J&&(J=!1,Xe.classList.remove("wb2-right-collapsed"),Be.setAttribute("aria-pressed","true")),Ga("live_vv")},onJumpToTile:(p,m,S)=>{zr(p,m,S)},onOpenWorkspaceMap:async p=>{await Gt()&&(e.aborted||(await Ii(p,1),ft()))},onAdoptVirtualDoc:async p=>{await Gt()&&(e.aborted||(Di(p),ft()))},isWorkspaceReadonly:()=>ue},e),Fe=O?void 0:new wa(Ne,e),Xe=u("section","wb wb2"),Zi=u("strong","wb-title"),kr=u("span","wb2-chip mono"),Ht=Bt([["1","Z1"]],"1");Ht.className="wb2-z-select mono",Ht.setAttribute("aria-label","Z-Level"),Ht.onchange=()=>{let p=Number(Ht.value);Number.isFinite(p)&&Rr(p)};let Ct=u("button","wb2-chip-btn",je("layers",14),u("span","",g("multiZPreview")));Ct.type="button",Ct.dataset.action="multiZPreview",Ct.title=g("multiZPreviewTip"),Ct.hidden=s.zLevels.length<=1,Ct.onclick=()=>{b=!b,b&&Dr(),Pe(),U(!1),Ee()};let Je=u("button","wb2-dme-badge mono",g("dmeIndexing"));Je.type="button",Je.title=g("reindexDme"),Je.onclick=()=>{Gi(!0)};let it=u("span","wb2-ro-badge mono");it.hidden=!0;let Mt=u("button","wb2-icon-btn",je("folder",15));Mt.type="button",Mt.dataset.action="switchWorkspace",Mt.title=g("switchWorkspace"),Mt.setAttribute("aria-label",g("switchWorkspace")),Mt.hidden=!!Z.demo,Mt.onclick=()=>{Ir()};let Sr=u("span","",g("saveMap")),$t=u("button","wb2-cmd primary",je("save",15),Sr);$t.type="button",$t.dataset.action="save",$t.title=`${g("saveMap")} (Ctrl+S)`,$t.onclick=()=>{ts()};let ni=u("button","wb2-cmd",je("open",15),u("span","",g("openMap")));ni.type="button",ni.dataset.action="openMap",ni.title=`${g("openMap")} (Ctrl+O)`,ni.onclick=()=>is();let ri=u("button","wb2-cmd",je("new",15),u("span","",g("new")));ri.type="button",ri.dataset.action="newMap",ri.onclick=()=>vo();let Wi=u("button","wb2-cmd",je("export",15),u("span","",g("exportDmm")));Wi.type="button",Wi.dataset.action="export",Wi.onclick=()=>Br();let V=u("button","wb2-cmd wb2-live-btn",je("play",14),u("span","",g("liveMode")));V.type="button",V.dataset.action="live",O||(V.onclick=()=>yo());let G=u("button","wb2-icon-btn",je("expand",16));G.type="button",G.dataset.action="expand",G.title=g("expand"),G.onclick=()=>{Xe.classList.toggle("wb-focus"),G.setAttribute("aria-pressed",String(Xe.classList.contains("wb-focus"))),U(!1),Ee()};let oe=u("button","wb2-icon-btn",je("panelLeft",16));oe.type="button",oe.title=g("toggleLeft"),oe.onclick=()=>{Q=!Q,Xe.classList.toggle("wb2-left-collapsed",Q),oe.setAttribute("aria-pressed",String(!Q)),U(!1)};let Be=u("button","wb2-icon-btn",je("panelRight",16));Be.type="button",Be.title=g("toggleRight"),Be.onclick=()=>{J=!J,Xe.classList.toggle("wb2-right-collapsed",J),Be.setAttribute("aria-pressed",String(!J)),U(!1)};let wt=u("header","wb2-topbar",u("div","wb2-top-left",oe,Zi,kr,Ht,Ct,Je,it,Mt),u("div","wb2-top-right",ni,ri,$t,Wi,V,G,Be)),Tt=[{id:"brush",icon:"brush",labelKey:"brush",key:"B"},{id:"line",icon:"line",labelKey:"line",key:"L"},{id:"connect",icon:"connect",labelKey:"connectTool",key:"C"},{id:"rect",icon:"rect",labelKey:"rect",key:"R"},{id:"rect_outline",icon:"rect_outline",labelKey:"rectOutline",key:""},{id:"fill",icon:"fill",labelKey:"fill",key:"F"},{id:"erase",icon:"erase",labelKey:"erase",key:"E"},{id:"select",icon:"select",labelKey:"selectBox",key:"S"},{id:"paste",icon:"paste",labelKey:"pasteSlot",key:"V"},...O?[{id:"move",icon:"moveObject",labelKey:"dk_tool_move",key:"M"}]:[],{id:"inspect",icon:"inspect",labelKey:"inspect",key:"I"},{id:"pan",icon:"pan",labelKey:"pan",key:"Space"}],Ti=new Map,ai=u("div","wb2-tgroup");for(let p of Tt){let m=u("button","wb2-tool-btn",je(p.icon,15));m.type="button",m.dataset.tool=p.id,m.title=`${g(p.labelKey)}${p.key?` (${p.key})`:""}`,m.setAttribute("aria-label",g(p.labelKey)),m.onclick=()=>{if(p.id==="paste"&&!_){N(g("blockHint"));return}Qe(p.id),Ee()},Ti.set(p.id,m),ai.append(m)}let Et=u("button","wb2-tool-btn",je("undo",15));Et.type="button",Et.dataset.action="undo",Et.title=`${g("undo")} (Ctrl+Z)`,Et.onclick=()=>{s.undo()&&Ve(),Ee()};let Ut=u("button","wb2-tool-btn",je("redo",15));Ut.type="button",Ut.dataset.action="redo",Ut.title=`${g("redo")} (Ctrl+Y)`,Ut.onclick=()=>{s.redo()&&Ve(),Ee()};let Li=u("button","wb2-tool-btn",je("rotate",15));Li.type="button",Li.title=`${g("rotate")} (Q / R)`,Li.onclick=()=>{ns(),Ee()};let si=u("button","wb2-tool-btn",je("mirrorH",15));si.type="button",si.title=`${g("mirrorH")} (H)`,si.onclick=()=>{Or("h"),Ee()};let oi=u("button","wb2-tool-btn",je("mirrorV",15));oi.type="button",oi.title=`${g("mirrorV")} (J)`,oi.onclick=()=>{Or("v"),Ee()};let li=u("button","wb2-chip-btn",g("pasteModeReplace"));li.type="button",li.hidden=!0,li.onclick=()=>{T=T==="replace"?"overlay":"replace",Pe()};let Pi=u("button","wb2-chip-btn",je("smart",14),u("span","",g("smartReplace")));Pi.type="button",Pi.title=g("smartReplaceTip"),Pi.onclick=()=>{h=!h,Pe(),Ee()};let _i=u("button","wb2-chip-btn",je("grid",14),u("span","",g("grid")));_i.type="button",_i.title=`${g("grid")} (G)`,_i.onclick=()=>{f=!f,Pe(),U(!1),Ee()};let rn=u("button","wb2-chip-btn",je("areaTint",14),u("span","",g("areaTint")));rn.type="button",rn.onclick=()=>{c.areaTint=!c.areaTint,c.areaLabels=c.areaTint,Pe(),Bn(),U(!1),Ee()};let At=u("div","wb2-layer-popover");At.hidden=!0;let Yt=u("button","wb2-chip-btn",je("layers",14),u("span","",g("layerFilter")));Yt.type="button",Yt.onclick=p=>{p.stopPropagation(),At.hidden=!At.hidden,Yt.setAttribute("aria-pressed",String(!At.hidden)),At.hidden||Bn()};let an=u("button","wb2-chip-btn",je("search",14),u("span","",g("globalSearch")));an.type="button",an.title=`${g("globalSearch")} (Ctrl+F)`,an.onclick=()=>{ht.toggle(v.path)};let Mn=u("button","wb2-chip-btn",je("lint",14),u("span","",g("lintMap")));Mn.type="button",Mn.dataset.action="lint",Mn.onclick=()=>{Ka()};let sn=u("button","wb2-tool-btn",je("fit",15));sn.type="button",sn.dataset.action="fit",sn.title=`${g("fit")} (0)`,sn.onclick=()=>{ft(),Ee()};let Ld=u("div","wb2-toolbar",ai,u("span","wb2-sep"),u("div","wb2-tgroup",Et,Ut),u("span","wb2-sep"),u("div","wb2-tgroup",Li,si,oi,li),u("span","wb2-sep"),u("div","wb2-tgroup",Pi,_i,rn,Yt,an,Mn,sn)),Tn=u("div","wb2-connect-bar");Tn.hidden=!0;function Ci(){let p=[{id:"cable",labelKey:"connectKindCable"},{id:"pipe",labelKey:"connectKindPipe"},{id:"disposal",labelKey:"connectKindDisposal"}],m=u("div","wb2-connect-kinds");for(let q of p){let K=u("button","wb2-connect-kind",g(q.labelKey));K.type="button",K.setAttribute("aria-pressed",String(Te===q.id)),K.onclick=()=>{Te=q.id,Ci(),xt(),U(!1),Ee()},m.append(K)}let S=Re[Te],I=Math.max(0,Math.min(S.length-1,ze[Te]??0));ze[Te]=I;let D=u("select","wb2-connect-preset mono");D.setAttribute("aria-label",g("connectPreset")),S.forEach((q,K)=>{let Ae=q.label?`${q.label} (${q.basePath.split("/").slice(-2).join("/")})`:q.basePath;D.add(new Option(Ae,String(K)))}),D.value=String(I),D.onchange=()=>{let q=Number(D.value)||0;ze[Te]=q;let K=S[q];Te==="pipe"&&K?.pipingLayer&&(gt=K.pipingLayer),Ci(),xt(),U(!1),Ee()};let R=null;if(Te==="pipe"){R=u("div","wb2-connect-layers",u("span","wb2-connect-lbl",g("connectLayer")));for(let q of[1,2,3,4,5]){let K=u("button","wb-pipe-pill"+(gt===q?" is-active":""),`L${q}`);K.type="button",K.onclick=()=>{gt=q,Ci(),xt(),U(!1),Ee()},R.append(K)}}let X=[u("span","wb2-connect-lbl",g("connectTool")),m,D];R&&X.push(R),X.push(u("span","wb2-connect-hint",g("connectHint"))),Tn.replaceChildren(...X)}Ci();let on=u("span","wb2-tab-badge mono","");on.hidden=!0;let Ln=u("button","wb2-tab is-active",g("tabTypes")),Pn=u("button","wb2-tab",g("tabPrefabs")),_n=u("button","wb2-tab",g("tabLint"),on);Ln.type=Pn.type=_n.type="button";let Cn=u("div","wb2-side-pane wb2-prefabs-pane"),Mr=u("div","wb2-side-pane wb2-lint-pane");Cn.hidden=!0,Mr.hidden=!0;let Tr=p=>{pe=p,Ln.classList.toggle("is-active",p==="types"),Pn.classList.toggle("is-active",p==="prefabs"),_n.classList.toggle("is-active",p==="lint"),re.root.hidden=p!=="types",Cn.hidden=p!=="prefabs",Mr.hidden=p!=="lint",p==="prefabs"&&Ei(),p==="lint"&&ln()};Ln.onclick=()=>Tr("types"),Pn.onclick=()=>{Tr("prefabs"),uo()},_n.onclick=()=>Tr("lint");let Pd=u("aside","wb2-left",u("div","wb2-side-tabs",Ln,Pn,_n),re.root,Cn,Mr),no=u("div","wb2-resizer"),ro=u("div","wb2-resizer wb2-right-resizer");kd(no,"--wb-left-w",210,460,1,e),kd(ro,"--wb-right-w",240,480,-1,e);let It=u("canvas","wb2-minimap-canvas");It.width=164,It.height=164;let En=u("button","wb2-minimap-toggle","−");En.type="button",En.title="Minimap";let Wa=u("div","wb2-minimap-bar",u("span","wb2-minimap-label",la(),u("span","mono","MAP")),En);Wa.title=g("dragPanelTip");let ao=u("div","wb2-minimap",Wa,It);En.onclick=()=>{he=!he,It.hidden=he,En.textContent=he?"+":"−",he||U(!0)};let Lr=!1,so=p=>{let m=It.getBoundingClientRect();if(m.width<=0||m.height<=0)return;let S=Math.min(m.width/s.width,m.height/s.height),I=s.width*S,D=s.height*S,R=(m.width-I)*.5,X=(m.height-D)*.5,q=Math.max(0,Math.min(1,(p.clientX-m.left-R)/Math.max(1,I))),K=Math.max(0,Math.min(1,(p.clientY-m.top-X)/Math.max(1,D)));W.x=1+q*Math.max(0,s.width-1),W.y=1+(1-K)*Math.max(0,s.height-1),U(!1)};It.addEventListener("pointerdown",p=>{p.button===0&&(Lr=!0,It.setPointerCapture(p.pointerId),so(p))},{signal:e}),It.addEventListener("pointermove",p=>{Lr&&so(p)},{signal:e}),It.addEventListener("pointerup",()=>{Lr=!1},{signal:e}),It.addEventListener("pointercancel",()=>{Lr=!1},{signal:e});let Pr=u("div","wb2-viewport",Le,At,ht.root,ao,Ge.root);_s(ao,Wa,Pr,pf,e),_s(Ge.root,Ge.headEl,Pr,hf,e);let An=u("button","wb2-tab is-active",g("tabInspector")),_r=u("span","wb2-tab-badge mono","LIVE");_r.hidden=!0;let In=u("button","wb2-tab",g("tabLiveVv"),_r);An.type=In.type="button",Fe&&(Fe.vvPanelEl.hidden=!0);function Ga(p){Ie=p,An.classList.toggle("is-active",p==="inspector"),In.classList.toggle("is-active",p==="live_vv"),ve.root.hidden=p!=="inspector",Fe&&(Fe.vvPanelEl.hidden=p!=="live_vv"),p==="live_vv"&&w&&Ne.ready&&Ne.inspectTile(w.x,w.y,s.z)}An.onclick=()=>Ga("inspector"),In.onclick=()=>Ga("live_vv");let _d=u("aside","wb2-right",u("div","wb2-side-tabs",An,In),ve.root,Fe?.vvPanelEl??null),oo=u("div","wb2-workspace",Pd,no,Pr,Fe?.splitResizerEl??null,Fe?.splitPaneEl??null,ro,_d),lo=u("span","wb2-stat mono","X 1 Y 1 Z 1"),Xa=u("button","wb2-stat-btn","−"),Dn=u("button","wb2-stat-btn mono","100%"),Ua=u("button","wb2-stat-btn","+");Xa.type=Dn.type=Ua.type="button",Xa.onclick=()=>Vr(1/1.25),Ua.onclick=()=>Vr(1.25),Dn.onclick=()=>{W.zoom=32,xt(),U(!1)};let Rn=u("span","wb2-stat wb2-backend mono",pt.backend.toUpperCase());Rn.title=pt.backend==="webgl2"?g("backendWebgl2Tip"):g("backendCanvas2dTip");let Cr=u("span","wb2-stat wb2-brush-stat mono",""),ci=u("span","wb2-mod-pill","");ci.hidden=!0;let Ya=u("span","wb2-stat mono",""),co=u("span","wb2-stat mono",""),Cd=u("footer","wb2-statusbar",u("div","wb2-stat-group",lo,u("div","wb2-zoom-ctrl",Xa,Dn,Ua),Rn),u("div","wb2-stat-group",ci,Cr),u("div","wb2-stat-group",Ya,co)),Zt=u("div","wb-nodme-banner");Zt.setAttribute("role","status"),Zt.hidden=!0;let zn=u("button","wb-nodme-dismiss","×");zn.type="button",zn.title=g("noDmeBannerDismiss"),zn.setAttribute("aria-label",g("noDmeBannerDismiss")),zn.onclick=()=>{Na=!0,Zt.hidden=!0,U(!1)};let Er=u("button","wb-mini-btn primary",je("folder",13),u("span","",g("switchWorkspace")));Er.type="button",Er.hidden=!!Z.demo,Er.onclick=()=>{Ir()},Zt.append(u("span","wb-nodme-pill mono",g("noDmeBannerTitle")),u("span","wb-nodme-msg",g("noDmeBannerBody")),Er,zn);let Wt=O&&vt&&{desk:O,signal:e,atlas:rt,tr:g,hotbar:Ge,tree:re,inspector:vt,search:ht,live:Ne,isOpen:p=>ne.list.some(m=>m.doc===p),state:()=>({doc:s,filter:c,camera:W,tool:d,clipboard:_,selection:y,lintDone:se,index:l,brush:v,stamp:L,tile:w,tileChosen:E,hover:M,readonly:ue,lint:ee,lintBusy:fe,lintMissesEdits:s.dirty&&ho(s)&&!F,canSwitchProject:!Z.demo&&!ue,draftFailed:o.draftFailed}),maps:()=>ne.list.map(p=>({id:p.id,name:Si(p)||g("untitled"),path:p.doc?.path??p.note.path??"",dirty:ne.dirty(p),active:p===(ne.active??di),fixed:ne.list.length===1&&ne.replaceable(p),live:j?.live.toneOf(p.doc??{path:p.note.path})})),parts:{frame:Xe,connectBar:Tn,zSelect:Ht,workspace:oo,viewport:Pr,banner:Zt,prefabs:Cn,undo:Et,redo:Ut,save:$t,goLive:V,rotate:Li,mirrorH:si,mirrorV:oi,pasteMode:li,smart:Pi,grid:_i,areaTint:rn,layers:Yt,multiZ:Ct,minimap:It,tools:Ti},act:{mutated:()=>Ve(),setTool:p=>Qe(p),setBrush:p=>$e.onPickPrefab(p),pickOnce:()=>{z=!z,ui(),U(!1)},stampTile:(p,m)=>$e.onCopyTileStamp(p,m),copyTile:(p,m)=>{_=s.copyRegion(p,m,p,m),Pe(),pe==="prefabs"&&Ei()},pasteAt:(p,m)=>{_&&s.pasteBlock(p,m,_,T,l)>0&&Ve()},saveTile:(p,m)=>{po(s.copyRegion(p,m,p,m))},findAll:p=>ht.find(p,"exact"),openSearch:()=>ht.open(v.path),showInTypes:p=>{O.saveLayout({leftTab:"types",leftOpen:!0}),j?.relabel(),L=null,v=B(p),re.revealPath(p),Qe("brush")},openMap:(p,m)=>{ae=!0,pn(async()=>{await Gt()&&await Ii(p,m?.z??1,m&&{centerX:m.x+m.width/2,centerY:m.y+m.height/2,zoom:32})})},showMap:p=>{let m=ne.list.find(S=>S.id===p);m&&(ae=!0,Xi(m))},closeMap:p=>{let m=ne.list.find(S=>S.id===p);m&&(ae=!0,pn(()=>Rd(m)))},openDialog:()=>is(),newDialog:()=>vo(),exportDialog:()=>Br(),rescan:()=>{Gi(!0)},switchProject:()=>{Ir()},runLint:()=>{Ka()},clearLint:()=>{ee=[],se=!1,Vn(),ln()},jump:(p,m,S)=>{O.showMap(),zr(p,m,S)},stepLevel:p=>{let m=s.zLevels[s.zLevels.indexOf(s.z)+p];m!==void 0&&Rr(m)},zoom:p=>Vr(p),zoomReset:()=>Dn.click(),fit:()=>ft(),toggleLayers:p=>{let m=!p.some(S=>c.visible[S]);for(let S of p)c.visible[S]=m;Bn(),ve.refresh(),U(!0)},deselect:()=>{y=null,Pe(),U(!1)},selectTile:(p,m,S)=>{as(p,m),vt.select(S)},loadPrefabs:()=>{pe="prefabs",Ei(),uo()},redraw:()=>U(!0),goLive:()=>yo()}};Fe&&Xe.append(wt,Ld,Tn,Fe.barEl,Zt,oo,Cd),r.replaceChildren(Xe);function Bn(){let p=u("div","wb2-lp-presets"),m=["all","structure","atmos","power","areas","playview"];for(let R of m){let X=u("button","wb-mini-btn",g(`preset_${R}`));X.type="button",X.onclick=()=>{c=hl(R,c),Bn(),Pe(),U(!0)},p.append(X)}let S=u("div","wb2-lp-table");S.append(u("div","wb2-lp-head",u("span","",g("layerFilter")),u("span","",g("visibleCol")),u("span","",g("lockedCol"))));for(let R of ul){let X=te("","checkbox");X.checked=c.visible[R],X.onchange=()=>{c.visible[R]=X.checked,U(!0),ve.refresh()};let q=te("","checkbox");q.checked=c.locked[R],q.onchange=()=>{c.locked[R]=q.checked,ve.refresh()},S.append(u("div","wb2-lp-row",u("span","",g(`cat_${R}`)),X,q))}let I=u("div","wb2-lp-pipes");for(let R of[1,2,3,4,5]){let X=u("button","wb-pipe-pill"+(c.pipeLayers[R]?" is-active":""),`L${R}`);X.type="button",X.onclick=()=>{c.pipeLayers[R]=!c.pipeLayers[R],Bn(),U(!1)},I.append(X)}let D=u("button","wb-icon-mini","×");D.type="button",D.onclick=()=>{At.hidden=!0,Yt.setAttribute("aria-pressed","false")},At.replaceChildren(u("div","wb2-lp-top",u("strong","",g("layerFilter")),D),u("div","wb2-lp-sec-label",g("layerPreset")),p,S,u("div","wb2-lp-sec-label",g("pipeLayersLabel")),I)}document.addEventListener("pointerdown",p=>{!At.hidden&&!At.contains(p.target)&&!Yt.contains(p.target)&&(At.hidden=!0,Yt.setAttribute("aria-pressed","false"))},{signal:e});async function uo(){if(!Z.demo)try{let p=await Z.request("atelier/prefabs/list",{signal:e}),m=Array.isArray(p)?p:p?.prefabs;if(Array.isArray(m)){ie=m,Ei();return}}catch{}try{let p=localStorage.getItem(to);ie=p?JSON.parse(p):[]}catch{ie=[]}Ei()}async function po(p=_){if(!p){N(g("blockHint"),!0);return}let m=p.label||`Prefab ${p.width}x${p.height}`,S=O?await Ed(m):prompt(g("prefabNamePrompt"),m);if(!S||!S.trim())return;let I={id:`pf-${Date.now()}-${Math.random().toString(36).slice(2,7)}`,name:S.trim(),width:p.width,height:p.height,created_at:Date.now(),tiles:p.tiles.map(R=>Lt(R))},D=!1;if(!Z.demo)try{let R=await Z.request("atelier/prefabs/save",{method:"POST",body:{id:I.id,name:I.name,width:I.width,height:I.height,tiles:I.tiles},signal:e}),X=R&&"prefab"in R&&R.prefab?R.prefab:R;X?.id&&(I.id=X.id,I.created_at=X.created_at??I.created_at),D=!0}catch{}if(ie.unshift(I),!D)try{localStorage.setItem(to,JSON.stringify(ie.slice(0,50)))}catch{}N(g("prefabSaved")),Ei()}function Ed(p){return new Promise(m=>{let S=te(p),I=zt("dk_saveTile",Yi("dk_save",[tt("dk_name",S)],()=>{m(S.value),I.close()}));I.addEventListener("close",()=>m(void 0),{once:!0}),S.select()})}async function Ad(p){if(!Z.demo)try{await Z.request("atelier/prefabs/delete",{method:"POST",body:{id:p},signal:e})}catch{}ie=ie.filter(m=>m.id!==p);try{localStorage.setItem(to,JSON.stringify(ie.slice(0,50)))}catch{}N(g("prefabDeleted")),Ei()}function Ei(){let p=u("button","primary wb-mini-btn","+ "+g("savePrefabBtn"));p.type="button",p.disabled=!_,p.onclick=()=>{po()};let m=u("div","wb2-prefab-list");if(!ie.length)m.append(Oe(g("prefabsEmpty")));else for(let S of ie){let I=u("button","wb-icon-mini danger","×");I.type="button",I.title=g("remove"),I.onclick=R=>{R.stopPropagation(),Ad(S.id)};let D=u("div","wb2-prefab-card",u("div","wb2-prefab-info",u("strong","",S.name),Qt(`${S.width}×${S.height}`)),I);D.onclick=()=>{_={width:S.width,height:S.height,tiles:S.tiles.map(R=>Lt(R)),label:S.name},Qe("paste"),Ee()},m.append(D)}Cn.replaceChildren(u("div","wb2-pane-head",p),m)}function ho(p){return!!(!Z.demo&&p.path&&p.sha256&&!p.isMerged)}async function Ka(){if(fe)return;let p=o,m=o.doc,S=[];fe=!0,O?O.showList("problems"):Tr("lint"),Q&&(Q=!1,Xe.classList.remove("wb2-left-collapsed")),ln();try{if(F=!1,ho(m))try{S=(await Z.request("atelier/dmm/lint",{method:"POST",body:{path:m.path,z:m.z,...l?.dme?{dme:l.dme}:{},max_issues:500},signal:e})).issues??[]}catch{F=!0,S=xd(m,l)}else S=xd(m,l);if(o!==p||o.doc!==m){p.doc===m&&Object.assign(p,{lint:S,lintDone:!0});return}ee=S,Vn(),se=!0}finally{fe=!1,ln()}}function Vn(){s.lintHighlights.clear();let p={info:1,warning:2,error:3};for(let m of ee){if(m.z!==s.z||!s.contains(m.x,m.y))continue;let S=s.tileIndex(m.x,m.y),I=s.lintHighlights.get(S),D=m.severity==="error"||m.severity==="warning"?m.severity:"info";(!I||p[D]>p[I])&&s.lintHighlights.set(S,D)}ee.length>0?(on.textContent=String(ee.length),on.hidden=!1):on.hidden=!0,U(!0)}function ln(){if(j){j.problems();return}let p=u("button","primary wb-mini-btn",fe?g("lintRunning"):g("lintMap"));p.type="button",p.disabled=fe,p.onclick=()=>{Ka()};let m=u("button","wb-mini-btn",g("clearHighlight"));m.type="button",m.disabled=ee.length===0,m.onclick=()=>{ee=[],Vn(),ln()};let S=0,I=0,D=0;for(let q of ee)q.severity==="error"?S++:q.severity==="warning"?I++:D++;let R=ee.length===0?g("lintClean"):g("lintSummary").replace("{e}",String(S)).replace("{w}",String(I)).replace("{i}",String(D)),X=u("div","wb2-lint-list");for(let q of ee.slice(0,300)){let K=u("button",`wb2-lint-item sev-${q.severity}`,u("div","wb2-lint-top",Qt(`(${q.x},${q.y},Z${q.z})`),u("span","mono",q.code)),u("div","wb2-lint-msg",q.message));K.type="button",K.onclick=()=>{zr(q.x,q.y,q.z)},X.append(K)}Mr.replaceChildren(u("div","wb2-pane-head",p,m),u("div","wb2-lint-summary mono",R),X)}async function Gi(p=!1){if(Z.demo){Zt.hidden=!0,Je.textContent=g("dmeFallback"),Ai();return}if(!p&&Fi&&Fi.types&&typeof Fi.types=="object"){let m=Fi;l=m,Zt.hidden=!0,rt.setIndex(m),Je.textContent=g("dmeReady").replace("{n}",String(m.type_count??Object.keys(m.types).length)).replace("{ms}",String(m.parse_ms??0)),Je.title=`${m.dme||".dme"} · ${g("reindexDme")}`,Je.classList.add("is-ready"),Re=ha(m),Ci(),Ai();return}p&&(Na=!1),Je.textContent=g("dmeIndexing");try{let m=await Z.request("atelier/project/dmes",{signal:e});if(e.aborted)return;if(Array.isArray(m?.dmes)&&m.dmes.length===0){l=void 0,Fi=void 0,Je.textContent=g("dmeFallback"),Je.title=g("reindexDme"),Je.classList.remove("is-ready"),Zt.hidden=Na,Ai(),U(!1);return}Zt.hidden=!0}catch{}try{let m=await Z.request("atelier/project/index",{query:p?{refresh:1}:void 0,signal:e});if(e.aborted)return;if(m&&m.types&&typeof m.types=="object"){l=m,Fi=m,Zt.hidden=!0,rt.setIndex(m),ve.clearTypeVarsCache(),Je.textContent=g("dmeReady").replace("{n}",String(m.type_count??Object.keys(m.types).length)).replace("{ms}",String(m.parse_ms??0)),Je.title=`${m.dme||".dme"} · ${g("reindexDme")}`,Je.classList.add("is-ready"),Re=ha(m),ze.cable=Math.min(ze.cable,Math.max(0,Re.cable.length-1)),ze.pipe=Math.min(ze.pipe,Math.max(0,Re.pipe.length-1)),ze.disposal=Math.min(ze.disposal,Math.max(0,Re.disposal.length-1)),gt=Re.pipe[ze.pipe]?.pipingLayer??gt,Ci(),Ai(),pt.invalidateAll(),U(!0);return}}catch{}e.aborted||(Je.textContent=g("dmeFallback"),Je.classList.remove("is-ready"),Ai())}function Ai(){let p=s.collectAllPaths();re.setData(l,p),re.setActivePath(v.path);let m=new Set(p);if(l?.types)for(let S of Object.keys(l.types))m.add(S);Ge.syncAvailablePaths(m),j?.sync()}async function Ar(p){let m=await Z.request("system/workspace",{method:"POST",body:{path:p},signal:e});return l=void 0,Fi=void 0,Na=!1,rt.setIndex(void 0),ve.clearTypeVarsCache(),pt.invalidateAll(),m}async function Ir(p){try{let m=await Fa({kind:"folder",title:g("switchWorkspace")},e);if(m===null)return N(g("pickerUnavailable"),!0),!1;if(m.cancelled||!m.path)return!1;let S=await Ar(m.path);return await Gi(!0),N(g("workspaceSwitched").replace("{path}",S.workspace_root)),p?.(),!0}catch(m){return m instanceof DOMException&&m.name==="AbortError"||N(m.message||g("error"),!0),!1}}function fo(p){let m=te("","file");m.accept=".dmm",m.multiple=!0,m.hidden=!0,m.addEventListener("cancel",()=>m.remove(),{once:!0}),m.onchange=async()=>{let S=Array.from(m.files??[]);if(m.remove(),S.length!==0)try{if(!await Gt())return;if(S.length===1){let I=S[0],D=await I.text(),R=Yr(D,I.name),X=dt.fromFullMap(R[0]);for(let q=1;q<R.length;q++)X.loadZLevel(R[q],{switchTo:!1,targetZ:R[q].z});X.switchZ(R[0].z),X.savedRevision=X.revision,Di(X),ft(),N(`${I.name} (${s.width}×${s.height} · Z${s.z})`)}else{S.sort((R,X)=>mf(R.name,X.name));let I=await Promise.all(S.map(async R=>({name:R.name,text:await R.text()}))),D=dt.mergeParsedMaps(I);Di(D),ft(),N(g("mergeOpenedToast").replace("{n}",String(S.length)).replace("{w}",String(s.width)).replace("{h}",String(s.height)).replace("{z}",String(s.zLevels.length)))}p?.()}catch(I){N(I.message||g("error"),!0)}},document.body.append(m),m.click()}let mo=new WeakMap;async function On(p,m){return Z.request("atelier/dmm/map",{method:"POST",body:{path:p,z:m},signal:e})}async function cn(p,m=s){if(m.hasZLoaded(p))return!0;if(!m.zLevels.includes(p)||Z.demo)return!1;let S=mo.get(m)??new Map;mo.set(m,S);let I=S.get(p);if(I)return I;let D=m.zSources?.get(p),R=D?D.path:m.path,X=D?D.sourceZ:p;if(!R)return!1;let q=(async()=>{try{let K=await On(R,X);return e.aborted||O&&!D&&m.sha256&&K.sha256!==m.sha256?!1:(D?m.loadZLevelPadded(K,p,!1):m.loadZLevel(K,{switchTo:!1,targetZ:p}),m===s&&U(!0),!0)}catch{return!1}finally{S.delete(p)}})();return S.set(p,q),q}function Dr(){let p=s;if(!b||s.z<=1||Z.demo)return;let m=s.z-1,S=s.z-2,I=s.zLevels.includes(m)&&!s.hasZLoaded(m),D=S>=1&&s.zLevels.includes(S)&&!s.hasZLoaded(S);!I&&!D||s.hasOpenspaceTurf(s.z)&&(I?cn(m).then(R=>{R&&p===s&&b&&s.z===m+1&&s.z>2&&s.zLevels.includes(S)&&!s.hasZLoaded(S)&&s.hasOpenspaceTurf(m)&&cn(S)}):D&&s.hasOpenspaceTurf(m)&&cn(S))}async function bo(p){if(!(!p.zSources||p.zSources.size===0)){for(let m of p.zLevels)if(!p.hasZLoaded(m)&&!await cn(m,p))throw new Error(`Failed to load Z${m}`)}}async function Ii(p,m=1,S){let I=O&&ne.byPath(p);if(I)await Xi(I);else{let D=await On(p,m);if(e.aborted)return;let R=O&&ne.byPath(p);R?await Xi(R):Di(dt.fromFullMap(D))}e.aborted||s.path!==p||(S?(s.z!==m&&await Rr(m),W.x=Math.max(1,Math.min(s.width,S.centerX)),W.y=Math.max(1,Math.min(s.height,S.centerY)),W.zoom=S.zoom??32,U(!0)):I||ft(),I||N(`${p} (${s.width}×${s.height} · Z${s.z})`))}async function go(p,m,S){if(p.length===0)return;if(p.length===1&&(!S||S.length===0)){await Ii(p[0],1);return}let I=await Z.request("atelier/dmm/merge",{method:"POST",body:{paths:p},signal:e});e.aborted||(Di(dt.fromMergedMap(I,m,S)),ft(),N(g("mergeOpenedToast").replace("{n}",String(p.length)).replace("{w}",String(s.width)).replace("{h}",String(s.height)).replace("{z}",String(s.zLevels.length))))}async function Rr(p){let m=s;if(s.hasZLoaded(p))s.switchZ(p);else if(!Z.demo&&(s.zSources?.has(p)||s.path)){let S=await cn(p);if(e.aborted||m!==s)return;if(!S||!s.switchZ(p)){N(g("error"),!0),Ht.value=String(s.z);return}}else return;Dr(),ht.syncHighlightsForActiveZ(),Vn(),Ai(),ve.refresh(),Ne.selectTile(w),Pe(),U(!0)}async function Gt(){return!!O||!s.dirty||await ei(g("discard"),{danger:!0,signal:e})}function Di(p){if(O&&ne.active&&!ne.replaceable(o)){Ja(),Ri(ne.add(p));return}ne.active&&ne.replace(o,p),Ri(ne.active??ne.add(p))}let di;async function Xi(p){if(di=p,p===o&&ne.active){qa("");return}p.doc||(qa(Si(p)),await Id(p),(di===p||!di)&&qa("")),!(e.aborted||di!==p||!p.doc||!ne.list.includes(p))&&(ne.active&&Ja(),Ri(p),p.camera||ft())}function qa(p){Xe.inert=!!p,j?.busy(p)}function Ja(){xo(),clearTimeout(Ke),O&&ne.keep(o),Object.assign(o,{camera:{...W},selection:y,tile:w,tileChosen:E,multiZ:b,lint:ee,lintDone:se,hits:ht.memo()})}function Ri(p){di=void 0,o=ne.active=p,s=p.doc,s.markAllDirty(),p.camera&&Object.assign(W,p.camera),b=p.multiZ,y=p.selection,w=p.tile??{x:Math.ceil(s.width/2),y:Math.ceil(s.height/2)},E=p.tileChosen,ee=p.lint,se=p.lintDone,p.hits?ht.recall(p.hits):ht.clearHighlights(),Vn(),j?.problems(),pt.invalidateAll(),Ai(),ve.setTile(w),Ne.selectTile(w),(Fe??j?.live)?.documentChanged(),Pe(),Dr(),O&&ne.remember(),U(!0)}let Qa=new WeakMap;function Id(p){let m=Qa.get(p)??Dd(p).finally(()=>Qa.delete(p));return Qa.set(p,m),m}async function Dd(p){let m=ne.drafts.read(p.id);try{let S=m?await es(m):dt.fromFullMap(await On(p.note.path,p.note.z));if(e.aborted)return;p.doc=S,p.multiZ=S.zLevels.length>1,m&&N(P(m.sha256!==S.sha256?"dk_fileChanged":"dk_editsBack",{name:Si(p)}))}catch(S){if(e.aborted)return;m?zt(Si(p),u("p","",P("dk_draftKept")),u("p","muted",S.message),yt(Nt(g("exportDraft"),()=>Md(p)))):N(`${Si(p)}: ${S.message}`,!0)}}async function es(p){if(!p.path||Z.demo)return dt.fromDraft(p);let m=dt.fromFullMap(await On(p.path,p.z||1));for(let S of ia(p))m.hasZLoaded(S)||m.loadZLevel(await On(p.path,S),{switchTo:!1,targetZ:S});return m.applyDraftSnapshot(p),m}async function Rd(p){if(ne.dirty(p)){if(p!==o&&await Xi(p),e.aborted||p.doc&&p!==o)return;let S=await zd(p);if(S==="save"&&await ts(),e.aborted||S==="cancel"||S==="save"&&ne.dirty(p))return}p===o&&(xo(),clearTimeout(Ke));let m=ne.close(p);if(m&&m===ne.active){ne.remember(),O?.changed();return}m?.doc?Ri(m):m&&await Xi(m),!e.aborted&&(ne.active||Ri(ne.add(dt.createStarterStation(),!0)),o.camera||ft())}function zd(p){let{doc:m}=p,S=m?.path&&m.sha256&&!m.isMerged&&!ue&&!Z.demo;return vd(Si(p)||g("untitled"),m?P("dk_tilesChanged",{n:m.totalChangedTiles}):P("dk_unsaved"),m&&P(S?"dk_saveAndClose":"dk_download"))}async function zr(p,m,S){let I=s;S!==s.z&&await Rr(S),I===s&&(W.x=p,W.y=m,W.zoom=Math.max(W.zoom,32),w={x:p,y:m},E=!0,ve.setTile(w),Ne.selectTile(w),xt(),U(!0))}async function ts(){let p=o,m=o.doc;if(!p.saving){if(ue||m.isLiveSnapshot||!m.path||!m.sha256||m.isMerged||Z.demo){Br();return}if(!m.dirty){N(g("saveNoChanges"));return}p.saving=$t.disabled=!0;try{let S=m.tilesNow(),I=m.buildSavePayload({sanitize:x,pruneUnusedKeys:k,dme:l?.dme}),D=await Z.request("atelier/dmm/save",{method:"POST",body:I,signal:e});if(e.aborted)return;m.markSaved(D.sha256,S),p.touched=!0,ne.keep(p),O&&ne.remember(),Pe(),ve.refresh(),U(!0),N(g("saveSuccess").replace("{path}",D.path).replace("{n}",String(D.edited_tiles)))}catch(S){S.status===409?(N(g("saveConflict"),!0),p===o&&Br(g("saveConflict"))):N(S.message||g("error"),!0)}finally{p.saving=!1,$t.disabled=o.saving}}}async function Bd(p){if(Z.demo||!p.path||!p.sha256||p.isMerged){!Z.demo&&p.isMerged&&await bo(p),Za(`${yr(p)}.dmm`,p.serializeTgm());return}let m=p.buildExportFullPayload({sanitize:x,pruneUnusedKeys:k,dme:l?.dme}),S=await fetch("/api/v1/atelier/dmm/export-full",{method:"POST",cache:"no-store",credentials:"same-origin",signal:e,body:JSON.stringify(m),headers:{"Content-Type":"application/json",Accept:"application/octet-stream",...Z.token&&{Authorization:"Bearer "+Z.token},...Z.bridgeToken&&{"X-DMRun-Token":Z.bridgeToken}}});if(S.status===401&&Z.onUnauthorized(),S.status===409)throw new Error(g("saveConflict"));if(!S.ok){let D=await S.json().catch(()=>({}));throw new Error(D.error??`HTTP ${S.status}`)}let I=await S.blob();Za(`${yr(p)}.dmm`,I)}function is(){let p=te("","search");p.placeholder=g("openMapFilter");let m=u("div","wb2-modal-list"),S=u("div","wb2-modal-preview muted",g("loading")),I=Bt([["1","Z1"]],"1"),D=u("button","primary",g("openFullMap"));D.type="button",D.disabled=!0;let R="",X=0,q=[],K=[],Ae=u("div","stack");Ae.hidden=!0,Ae.style.gap="6px",Ae.style.padding="8px 10px",Ae.style.borderRadius="7px",Ae.style.border="1px solid var(--bd)",Ae.style.background="var(--s2)";let _e=u("div","stack");_e.hidden=!0,_e.style.gap="6px",_e.style.padding="9px 10px",_e.style.borderRadius="7px",_e.style.border="1px solid color-mix(in srgb, var(--tl) 42%, var(--bd))",_e.style.background="var(--s2)";let at=te("","file");at.accept=".json";let Ui=Nt(g("browseLocalDmm"),async()=>{if(!Z.demo){let Se=await Fa({kind:"file",extensions:["dmm"],title:g("browseLocalDmm")},e);if(Se!==null){if(Se.cancelled||!Se.path||!await Gt()||!Ue.open||e.aborted)return;if(Se.in_workspace&&Se.relative_path){await Ii(Se.relative_path,1),Ue.close();return}let Me=await Ar(Se.path);if(await Gi(!0),Me.relative_path){await Ii(Me.relative_path,1),N(g("workspaceSwitched").replace("{path}",Me.workspace_root)),Ue.close();return}}}fo(()=>Ue.close())},"wb2-open-browse-btn");Ui.prepend(je("open",15));let kt=Nt(g("mergeLocalFiles"),()=>{fo(()=>Ue.close())});kt.prepend(je("layers",15));let Dt=Z.demo?null:Nt(g("switchWorkspace"),async()=>{await Ir(()=>{R="",K.length=0,Rt(),Ao(),ss()})});Dt?.prepend(je("folder",15));let Ue=zt(g("openMap"),yt(Ui,kt,Dt),Ae,u("div","wb2-open-grid",u("div","stack",p,m),u("div","stack",S,tt("Z-Level",I),D,u("hr","wb2-hr"),tt(g("importDraftJson"),at))),_e);Ue.classList.add("wb-dialog","wb2-open-dialog");let jr=async Se=>{R=Se,D.disabled=!0,S.textContent=g("loading");try{let Me=await Z.request("atelier/dmm/summary",{query:{path:Se,z:1},wrap:"summary",signal:e});if(!Ue.open||R!==Se)return;I.replaceChildren(...Me.z_levels.map(st=>new Option(`Z${st}`,String(st))));let He=u("img","wb2-open-minimap");He.src=`data:image/png;base64,${Me.minimap_png_base64}`,S.replaceChildren(He,u("div","mono",`${Me.width} × ${Me.height} · ${Me.z_levels.length} Z`)),D.disabled=!1}catch(Me){S.textContent=Me.message||g("error")}},Rt=()=>{if(K.length===0){_e.hidden=!0,_e.replaceChildren();return}_e.hidden=!1;let Se=u("button","wb-mini-btn",g("mergeClear"));Se.type="button",Se.onclick=()=>{K.length=0,Rt(),dn()};let Me=u("button","primary wb-mini-btn",g("mergeOpenBtn").replace("{n}",String(K.length)));Me.type="button",Me.onclick=async()=>{if(K.length!==0&&await Gt()&&!(!Ue.open||e.aborted)){Me.disabled=!0;try{await go([...K]),Ue.close()}catch(Ze){N(Ze.message||g("error"),!0),Me.disabled=!1}}};let He=u("div","",u("strong","",g("mergeQueueTitle")),u("div","row",Se,Me));He.style.display="flex",He.style.alignItems="center",He.style.justifyContent="space-between",He.style.gap="8px",He.style.flexWrap="wrap";let st=u("div","stack");st.style.gap="4px",st.style.maxHeight="156px",st.style.overflowY="auto",K.forEach((Ze,et)=>{let St=u("span","wb2-chip mono",`Z${et+1}`);St.style.flex="none";let Jt=u("span","mono",Ze);Jt.title=Ze,Jt.style.flex="1",Jt.style.minWidth="0",Jt.style.overflow="hidden",Jt.style.textOverflow="ellipsis",Jt.style.whiteSpace="nowrap",Jt.style.fontSize="11px";let Nn=u("button","wb-icon-mini","↑");Nn.type="button",Nn.title=g("moveUpShort"),Nn.disabled=et===0,Nn.onclick=()=>{if(et<=0)return;let os=K[et-1];K[et-1]=K[et],K[et]=os,Rt(),dn()};let Fn=u("button","wb-icon-mini","↓");Fn.type="button",Fn.title=g("moveDownShort"),Fn.disabled=et===K.length-1,Fn.onclick=()=>{if(et>=K.length-1)return;let os=K[et+1];K[et+1]=K[et],K[et]=os,Rt(),dn()};let Hr=u("button","wb-icon-mini danger","×");Hr.type="button",Hr.title=g("remove"),Hr.onclick=()=>{K.splice(et,1),Rt(),dn()};let Bi=u("div","",St,Jt,Nn,Fn,Hr);Bi.style.display="flex",Bi.style.alignItems="center",Bi.style.gap="5px",Bi.style.padding="3px 6px",Bi.style.borderRadius="5px",Bi.style.background="var(--sf)",Bi.style.border="1px solid var(--bd)",st.append(Bi)}),_e.replaceChildren(He,st)},dn=()=>{q.length&&m.replaceChildren(...q.map(Se=>{let Me=u("button","file-choice"+(Se.path===R?" current":""),Se.path);Me.type="button",Me.style.flex="1",Me.style.minWidth="0",Me.onclick=()=>{for(let et of m.querySelectorAll("button.file-choice"))et.classList.toggle("current",et===Me);jr(Se.path)},Me.ondblclick=()=>{R||(R=Se.path),D.click()};let He=K.indexOf(Se.path),st=u("button","wb-mini-btn mono"+(He>=0?" primary-ghost":""),He>=0?`Z${He+1} ✓`:g("mergeAddZ"));st.type="button",st.title=g("mergeAddZTip"),st.setAttribute("aria-pressed",String(He>=0)),st.style.flex="none",st.onclick=et=>{et.stopPropagation();let St=K.indexOf(Se.path);St>=0?K.splice(St,1):K.length<32&&K.push(Se.path),Rt(),dn()};let Ze=u("div","",Me,st);return Ze.style.display="flex",Ze.style.alignItems="center",Ze.style.gap="4px",Ze}))},Ao=async()=>{if(Z.demo){Ae.hidden=!0;return}try{let Se=await Z.request("atelier/dmm/stations",{signal:e});if(!Ue.open)return;let Me=Se?.stations??[];if(Me.length===0){Ae.hidden=!0,Ae.replaceChildren();return}Ae.hidden=!1;let He=u("div","");He.style.display="flex",He.style.flexWrap="wrap",He.style.gap="6px",He.style.maxHeight="112px",He.style.overflowY="auto";for(let Ze of Me){let et=u("span","wb2-chip mono",Ze.files.length>1?`${Ze.files.length} files · ${Ze.z_levels_hint}Z`:`${Ze.z_levels_hint}Z`),St=u("button","wb-mini-btn",u("strong","",Ze.name),et);St.type="button",St.title=`${Ze.json_path}
${Ze.files.join(`
`)}`,St.style.display="inline-flex",St.style.alignItems="center",St.style.gap="6px",St.onclick=async()=>{if(await Gt()&&!(!Ue.open||e.aborted)){St.disabled=!0;try{await go(Ze.files,Ze.name,Ze.z_names),Ue.close()}catch(Jt){N(Jt.message||g("error"),!0),St.disabled=!1}}},He.append(St)}let st=u("div","wb2-lp-sec-label",g("stationPresetsTitle"));Ae.replaceChildren(st,He)}catch{Ae.hidden=!0}},ss=async()=>{if(Z.demo){q=[],m.replaceChildren(Oe(g("noAssets")));return}try{let Se=await Z.request("atelier/dmm/list",{query:{q:p.value.trim(),limit:500},wrap:"files",signal:e});if(!Ue.open)return;if(q=Se,!Se.length){m.replaceChildren(Oe(g("noMatchingTypes")));return}dn(),!R&&Se[0]&&(m.querySelector("button.file-choice")?.classList.add("current"),jr(Se[0].path))}catch(Se){q=[],m.replaceChildren(Oe(Se.message||g("error")))}};p.oninput=()=>{clearTimeout(X),X=window.setTimeout(()=>{ss()},150)},D.onclick=async()=>{if(R&&await Gt()&&!(!Ue.open||e.aborted)){D.disabled=!0;try{await Ii(R,Number(I.value)||1),Ue.close()}catch(Se){N(Se.message||g("error"),!0),D.disabled=!1}}},at.onchange=async()=>{let Se=at.files?.[0];if(Se)try{let Me=JSON.parse(await Se.text());if(Me.format!=="dmrun-world-doc-v2")throw new Error(g("invalid_draft"));if(!await Gt()||!Ue.open||e.aborted)return;let He=O&&Me.path?ne.byPath(Me.path):void 0;if(He){if(await Xi(He),s!==He.doc)return;for(let Ze of ia(Me))if(!await cn(Ze))throw new Error(`Z${Ze}: ${g("error")}`);s.applyDraftSnapshot(Me)}else{let Ze=await es(Me);if(e.aborted)return;Di(Ze),ft()}let st=s.totalChangedTiles;Ve(),N(`${g("resume")} (${st})`),Ue.close()}catch(Me){N(Me.message||g("invalid_draft"),!0)}},Ue.addEventListener("close",()=>clearTimeout(X),{once:!0}),Ao(),ss()}function vo(){let p=$r(64,1,512),m=$r(64,1,512),S=$r(1,1,16),I=te("/turf/open/space"),D=te("/area/space"),R=te("");R.placeholder="maps/custom_station.dmm",I.className=D.className=R.className="mono";let X=Nt(g("browse"),async()=>{let K=R.value.trim().split(/[\\/]/).at(-1)||"custom_station.dmm",Ae=at=>/\.dmm$/i.test(at)?at:`${at}.dmm`,_e=await Fa({kind:"save_file",extensions:["dmm"],default_name:Ae(K),title:g("newMapTitle")},e);if(_e===null){N(g("pickerUnavailable"),!0);return}if(!(_e.cancelled||!_e.path)){if(_e.in_workspace&&_e.relative_path)R.value=Ae(_e.relative_path);else if(await ei(g("switchWorkspaceForSave").replace("{path}",_e.path),{signal:e})){if(e.aborted)return;let at=await Ar(Ae(_e.path));await Gi(!0),at.relative_path&&(R.value=Ae(at.relative_path)),N(g("workspaceSwitched").replace("{path}",at.workspace_root))}}}),q=zt(g("newMapTitle"),Yi(g("createAndOpen"),[cs(tt(g("width"),p),tt(g("height"),m)),tt(g("zLevelsCount"),S),cs(tt(g("turfDefault"),I),tt(g("areaDefault"),D)),!Z.demo&&!ue&&tt(g("saveToWorkspace"),yt(R,X))],async()=>{if(!await Gt()||!q.open||e.aborted)return;let K=Math.max(1,Math.min(512,Math.floor(p.valueAsNumber||32))),Ae=Math.max(1,Math.min(512,Math.floor(m.valueAsNumber||32))),_e=Math.max(1,Math.min(16,Math.floor(S.valueAsNumber||1))),at=I.value.trim()||"/turf/open/space",Ui=D.value.trim()||"/area/space",kt=ue?"":ls(R.value);kt&&!Z.demo&&!ue?(await Z.request("atelier/dmm/create",{method:"POST",body:{path:kt,width:K,height:Ae,z_levels:_e,turf:at,area:Ui,tgm:!0},signal:e}),await Ii(kt,1)):(Di(dt.createBlank(K,Ae,_e,at,Ui)),ft()),q.close()}),Nt(g("demoStation"),async()=>{await Gt()&&(!q.open||e.aborted||(Di(dt.createStarterStation()),ft(),q.close()))}));q.classList.add("wb-dialog")}function Br(p){let m=o,S=o.doc,I=te("","checkbox");I.checked=x,I.onchange=()=>{x=I.checked};let D=te("","checkbox");D.checked=k,D.onchange=()=>{k=D.checked};let R=null,X=ue||S.isLiveSnapshot?u("div","wb-ro-export-note",S.isLiveSnapshot?ke()?"当前为实机拉回的虚拟快照，仅支持导出 .dmm 或通过「推送到实机」写入运行内存，不会覆盖服务器原图。":"This is a virtual live snapshot. Export as .dmm or push edits to live VM memory; workspace files on disk are never overwritten.":ke()?"当前服务器工作区已开启「生产服只读保护」，禁止直接写盘覆盖仓库地图。请点击下方「导出 .dmm」下载本地，或使用「推送到实机」修改运行内存。":"Production Read-Only Workspace protection is enabled. Direct disk saves are disabled to keep the server git repo clean; export .dmm locally or Push to Live."):null;if(!Z.demo&&!ue&&!S.isLiveSnapshot&&(!S.path||!S.sha256||S.isMerged)){let K=te(S.suggestedSavePath||`_maps/${yr(S)}.dmm`);K.className="mono",K.placeholder="_maps/merged_station.dmm";let Ae=te("","checkbox"),_e=kt=>/\.dmm$/i.test(kt)?kt:`${kt}.dmm`,at=Nt(g("browse"),async()=>{let kt=K.value.trim().split(/[\\/]/).at(-1)||`${yr(S)}.dmm`,Dt=await Fa({kind:"save_file",extensions:["dmm"],default_name:_e(kt),title:g("saveMergedWorkspace")},e);if(Dt===null){N(g("pickerUnavailable"),!0);return}if(!(Dt.cancelled||!Dt.path)){if(Dt.in_workspace&&Dt.relative_path)K.value=_e(Dt.relative_path);else if(await ei(g("switchWorkspaceForSave").replace("{path}",Dt.path),{signal:e})){if(e.aborted)return;let Ue=await Ar(_e(Dt.path));await Gi(!0),Ue.relative_path&&(K.value=_e(Ue.relative_path)),N(g("workspaceSwitched").replace("{path}",Ue.workspace_root))}}}),Ui=Nt(g("saveMergedBtn"),async()=>{let kt=ls(K.value);if(!kt){N(g("saveMergedPathHint"),!0);return}let Dt=_e(kt);await bo(S);let Ue=S.tilesNow(),jr=S.serializeTgm(),Rt=await Z.request("atelier/dmm/save-merged",{method:"POST",body:{path:Dt,content:jr,overwrite:Ae.checked},signal:e});e.aborted||(S.path=Rt.path,S.sha256=Rt.sha256,S.zSources=void 0,S.displayTitle=void 0,S.suggestedSavePath=Rt.path,S.markSaved(Rt.sha256,Ue),m.touched=!0,ne.keep(m),O&&ne.remember(),Pe(),ve.refresh(),(Fe??j?.live)?.documentChanged(),U(!0),N(g("saveMergedSuccess").replace("{path}",Rt.path).replace("{z}",String(Rt.z_levels.length))),q.close())},"primary");R=u("div","stack",tt(g("saveMergedWorkspace"),yt(K,at)),u("label","check",Ae,g("saveMergedOverwrite")),yt(Ui),u("hr","wb2-hr")),R.style.gap="8px"}let q=zt(g("export"),p?u("div","wb-feedback",p):null,X,R,u("label","check",I,g("sanitizeOnSave")),u("label","check",D,g("pruneKeysOnSave")),yt(Nt(g("exportDmm"),async()=>{await Bd(S),q.close()},R?"":"primary"),Nt(g("exportDraft"),()=>{Sd(S),q.close()})));q.classList.add("wb-dialog")}function yo(){let p=window.__dmrunLiveMapping;if(p?.open){p.open({doc:s,camera:W});return}Fe?Fe.toggleBar():j?.live.openMenu()}function ft(){let p=Le.getBoundingClientRect(),m=p.width||640,S=p.height||480;W.x=s.width/2+.5,W.y=s.height/2+.5;let I=Math.min(m*.92/s.width,S*.92/s.height);W.zoom=Math.max(4,Math.min(64,I)),xt(),U(!0)}function Vr(p,m,S){let I=Le.getBoundingClientRect(),D=Math.max(4,Math.min(192,W.zoom*p));if(D!==W.zoom){if(m!==void 0&&S!==void 0&&I.width>0&&I.height>0){let R=m-(I.left+I.width/2),X=S-(I.top+I.height/2),q=W.x+R/W.zoom,K=W.y-X/W.zoom;W.zoom=D,W.x=q-R/D,W.y=K+X/D}else W.zoom=D;xt(),U(!1)}}function Qe(p){d=p,Xe.dataset.tool=p,z=!1,Tn.hidden=p!=="connect",p==="connect"&&Ci(),Pe(),U(!1)}function ns(){if(d==="paste"&&_){_=Sl(_,l),U(!1),Pe();return}if(L){L=L.map(S=>Jn(S,l)),Pe(),U(!1);return}let p=ot(v,"dir")??l?.types[v.path]?.dir??2,m={1:4,4:2,2:8,8:1,5:6,6:10,10:9,9:5}[p]??2;v={...le(v),vars:[...v.vars.filter(S=>S.key!=="dir"),{key:"dir",value:String(m)}]},Pe(),U(!1)}function Or(p){if(d==="paste"&&_){_=p==="h"?Ml(_,l):Tl(_,l),U(!1),Pe();return}if(L){L=L.map(m=>p==="h"?Qr(m,l):ea(m,l)),Pe(),U(!1);return}v=p==="h"?Qr(v,l):ea(v,l),Pe(),U(!1)}function jn(p,m){return s.contains(p,m)?L?s.setTileStack(p,m,L):s.paintPrefab(p,m,v,h||rs?"replace_same":"add",l,c):!1}let rs=!1;function as(p,m){w={x:p,y:m},E=!0,ve.setTile(w),Ne.selectTile(w),U(!1)}function Vd(p,m){let S=[B("/turf/open/space"),B("/area/space")],I=s.getStack(p,m);return!I||S.some(D=>We(D,c))?!1:s.setTileStack(p,m,[...I.filter(D=>D.kind!=="turf"&&D.kind!=="area"&&We(D,c,l?.types[D.path])),...S])}function Od(p,m){if(!Wt||L)return!1;let S=s.getStack(p,m);if(!S)return!1;let I=v.kind==="turf"||v.kind==="area"?S.findIndex(X=>X.kind===v.kind):br(Wt,p,m),D=S[I];if(!D||We(D,c,l?.types[D.path]))return!1;let R=X=>X.kind==="turf"||X.kind==="area";return R(D)!==R(v)?!1:s.setTileStack(p,m,S.map((X,q)=>le(q===I?v:X)))}function wo(p,m,S){if(s.contains(p,m)){if(S){let I=Lt(s.getStack(p,m));if(!I)return;L=I,N(`${g("stamp")} (${p}, ${m})`)}else{let I=s.pickTopVisible(p,m,c,l);if(!I)return;L=null,v=I,re.revealPath(I.path)}d==="erase"||d==="inspect"||d==="pan"||d==="paste"||d==="connect"?Qe("brush"):Pe(),U(!1)}}function Ve(){Dr(),Pe(),ve.refresh(),(Fe??j?.live)?.documentChanged(),Y(),U(!0)}let H=null,Kt=new Map,qt=null;function xo(){Hn(),qt=M=null,Kt.clear(),Po()}function Hn(){H&&["brush","erase_free","move","move_area"].includes(H.kind)&&s.commitBatch(),H=null}function jd(p,m){let S={pointerId:p.pointerId,startX:m.x,startY:m.y,lastX:m.x,lastY:m.y,startClientX:p.clientX,startClientY:p.clientY,startCamX:W.x,startCamY:W.y,moved:!1};if(d==="select"){H={...S,kind:"move_area",area:y};return}if(!Wt||!s.contains(m.x,m.y))return;let I=vt?.chosen,D=I?.x===m.x&&I.y===m.y&&ko(m,I.index)?I.index:br(Wt,m.x,m.y);Wt.act.selectTile(m.x,m.y,D),ko(m,D)&&(H={...S,kind:"move",grabbed:{...m,z:s.z,index:D},lastAt:So(p)})}function ko({x:p,y:m},S){let I=s.getStack(p,m)?.[S],D=I&&l?.types[I.path];return!!(I&&I.kind!=="area"&&mt(I,c,D)&&!We(I,c,D))}function Hd(p,m,S){let I=So(m),D=p.lastAt,R=p.nudge??{x:0,y:0};if(p.lastAt=I,m.shiftKey){if(p.nudgeFrom??={x:D.x-R.x/32,y:D.y-R.y/32},p.nudge={x:Math.round((I.x-p.nudgeFrom.x)*32),y:Math.round((I.y-p.nudgeFrom.y)*32)},p.nudge.x===R.x&&p.nudge.y===R.y)return}else{if(p.nudgeFrom=void 0,!s.contains(S.x,S.y)||S.x===p.lastX&&S.y===p.lastY)return;[p.lastX,p.lastY]=[S.x,S.y]}s.abortBatch(),s.beginBatch("move");let X=Rc(s,p.grabbed,{x:p.lastX,y:p.lastY});X&&(p.nudge&&zc(s,X,p.nudge,l),Wt.act.selectTile(X.x,X.y,X.index),Ve())}function So(p){return{x:W.x+p.clientX/W.zoom,y:W.y-p.clientY/W.zoom}}function $d(p,m){let S=p.area,I=Bc(s,S,{x:m.x-p.startX,y:m.y-p.startY});I.x===(p.shift?.x??0)&&I.y===(p.shift?.y??0)||(p.shift=I,s.abortBatch(),s.beginBatch("move_area"),Vc(s,S,I,s.z,c,l),y={...S,x:S.x+I.x,y:S.y+I.y},as(y.x,y.y),Ve())}function Nd(p){s.abortBatch(),p.area&&(y=p.area),p.grabbed&&Wt.act.selectTile(p.grabbed.x,p.grabbed.y,p.grabbed.index),Ve()}function Mo(p,m){let S=pt.screenToTile(p,m,W),I=Le.getBoundingClientRect();if(S.x===1&&S.y===1&&I.width>0&&I.height>0&&Math.hypot(W.x-1,W.y-1)>1.5){let D=(p-(I.left+I.width/2))/W.zoom,R=(I.top+I.height/2-m)/W.zoom;return{x:Math.floor(W.x+D+.5),y:Math.floor(W.y+R+.5)}}return S}Le.addEventListener("contextmenu",p=>p.preventDefault(),{signal:e}),Le.addEventListener("wheel",p=>{p.preventDefault();let m=Math.pow(1.0018,-p.deltaY);Vr(m,p.clientX,p.clientY)},{passive:!1,signal:e}),Le.addEventListener("pointerdown",p=>{if(Ee(),Kt.set(p.pointerId,p),Kt.size===2){Hn();let[D,R]=Array.from(Kt.values());qt={dist:Math.hypot(D.clientX-R.clientX,D.clientY-R.clientY)||1,zoom:W.zoom,midX:(D.clientX+R.clientX)/2,midY:(D.clientY+R.clientY)/2};return}Le.setPointerCapture(p.pointerId);let m=Mo(p.clientX,p.clientY);if(M=s.contains(m.x,m.y)?m:null,p.button===1||p.button===2||p.button===0&&($||d==="pan")){H={pointerId:p.pointerId,kind:"pan",startX:m.x,startY:m.y,lastX:m.x,lastY:m.y,startClientX:p.clientX,startClientY:p.clientY,startCamX:W.x,startCamY:W.y,moved:!1};return}if(p.button!==0)return;if(j?.held==="replace"){Od(m.x,m.y)&&Ve(),as(m.x,m.y);return}if(j?.held==="delete"&&p.altKey){Vd(m.x,m.y)&&Ve();return}if(rs=!!(j?.strong&&p.altKey),C||z||j?.held==="pick"||p.altKey&&!rs){z=!1,wo(m.x,m.y,p.shiftKey),ui();return}if(A||j?.held==="delete"){p.ctrlKey||p.metaKey?H={pointerId:p.pointerId,kind:"erase_rect",startX:m.x,startY:m.y,lastX:m.x,lastY:m.y,startClientX:p.clientX,startClientY:p.clientY,startCamX:W.x,startCamY:W.y,moved:!1}:(s.beginBatch("quick_erase"),s.eraseTopVisible(m.x,m.y,c,l)&&Ve(),H={pointerId:p.pointerId,kind:"erase_free",startX:m.x,startY:m.y,lastX:m.x,lastY:m.y,startClientX:p.clientX,startClientY:p.clientY,startCamX:W.x,startCamY:W.y,moved:!1}),U(!1);return}if(d==="inspect"){s.contains(m.x,m.y)&&(w={x:m.x,y:m.y},E=!0,ve.setTile(w),Ne.selectTile(w),U(!1));return}let S=y&&m.x>=y.x&&m.x<y.x+y.width&&m.y>=y.y&&m.y<y.y+y.height;if(O&&(d==="move"||d==="select"&&S)){jd(p,m);return}if(d==="connect"){H={pointerId:p.pointerId,kind:"connect",startX:m.x,startY:m.y,lastX:m.x,lastY:m.y,startClientX:p.clientX,startClientY:p.clientY,startCamX:W.x,startCamY:W.y,moved:!1,connectPoints:s.contains(m.x,m.y)?[{x:m.x,y:m.y}]:[]},U(!1);return}if(d==="paste"){_&&s.contains(m.x,m.y)&&(w={x:m.x,y:m.y},E=!0,ve.setTile(w),Ne.selectTile(w),s.pasteBlock(m.x,m.y,_,T,l)>0&&Ve());return}if(d==="fill"){if(!s.contains(m.x,m.y))return;w={x:m.x,y:m.y},E=!0,ve.setTile(w),Ne.selectTile(w);let D=s.getStack(m.x,m.y);if(!D)return;let R=L?"turf":v.kind,X=R==="area"?D.find(K=>K.kind==="area")?.path:D.find(K=>K.kind==="turf")?.path,q=Ll(s,m.x,m.y,K=>K?(R==="area"?K.find(_e=>_e.kind==="area")?.path:K.find(_e=>_e.kind==="turf")?.path)===X:!1);if(q.length>0){s.beginBatch("fill");let K=0;for(let Ae of q)jn(Ae.x,Ae.y)&&K++;s.commitBatch(),K>0&&Ve()}return}if(d==="select"){H={pointerId:p.pointerId,kind:"select",startX:m.x,startY:m.y,lastX:m.x,lastY:m.y,startClientX:p.clientX,startClientY:p.clientY,startCamX:W.x,startCamY:W.y,moved:!1},y={x:m.x,y:m.y,width:1,height:1},U(!1);return}if(d==="erase"){H={pointerId:p.pointerId,kind:"erase_rect",startX:m.x,startY:m.y,lastX:m.x,lastY:m.y,startClientX:p.clientX,startClientY:p.clientY,startCamX:W.x,startCamY:W.y,moved:!1},U(!1);return}let I=d==="line"||d==="brush"&&p.shiftKey?"line":d==="rect"||d==="brush"&&(p.ctrlKey||p.metaKey)?"rect":d==="rect_outline"?"rect_outline":"brush";I==="brush"&&(s.beginBatch("paint"),s.contains(m.x,m.y)&&(w={x:m.x,y:m.y},E=!0,ve.setTile(w),Ne.selectTile(w)),jn(m.x,m.y)&&Ve()),H={pointerId:p.pointerId,kind:I,startX:m.x,startY:m.y,lastX:m.x,lastY:m.y,startClientX:p.clientX,startClientY:p.clientY,startCamX:W.x,startCamY:W.y,moved:!1},U(!1)},{signal:e}),Le.addEventListener("pointermove",p=>{if(Kt.has(p.pointerId)&&Kt.set(p.pointerId,p),qt&&Kt.size===2){let[D,R]=Array.from(Kt.values()),X=Math.hypot(D.clientX-R.clientX,D.clientY-R.clientY)||1,q=(D.clientX+R.clientX)/2,K=(D.clientY+R.clientY)/2,Ae=Math.max(4,Math.min(192,qt.zoom*(X/qt.dist))),_e=q-qt.midX,at=K-qt.midY;W.zoom=Ae,W.x-=_e/W.zoom,W.y+=at/W.zoom,qt.midX=q,qt.midY=K,xt(),U(!1);return}let m=Mo(p.clientX,p.clientY),S=s.contains(m.x,m.y)?m:null,I=M?.x!==S?.x||M?.y!==S?.y;if(M=S,!H||H.pointerId!==p.pointerId){I&&(xt(),U(!1));return}if(Math.hypot(p.clientX-H.startClientX,p.clientY-H.startClientY)>4&&(H.moved=!0),H.kind==="pan"){W.x=H.startCamX-(p.clientX-H.startClientX)/W.zoom,W.y=H.startCamY+(p.clientY-H.startClientY)/W.zoom,U(!1);return}if(H.kind==="move"){Hd(H,p,m);return}if(!(m.x===H.lastX&&m.y===H.lastY)){if(H.kind==="move_area"){[H.lastX,H.lastY]=[m.x,m.y],$d(H,m);return}if(H.kind==="brush"){let D=Qn(H.lastX,H.lastY,m.x,m.y),R=!1;for(let X of D)jn(X.x,X.y)&&(R=!0);H.lastX=m.x,H.lastY=m.y,R?Ve():U(!1);return}if(H.kind==="erase_free"){let D=Qn(H.lastX,H.lastY,m.x,m.y),R=!1;for(let X of D)s.eraseTopVisible(X.x,X.y,c,l)&&(R=!0);H.lastX=m.x,H.lastY=m.y,R?Ve():U(!1);return}if(H.lastX=m.x,H.lastY=m.y,H.kind==="connect"){if(H.connectHorizFirst===void 0&&(m.x!==H.startX||m.y!==H.startY)&&(H.connectHorizFirst=Math.abs(m.x-H.startX)>=Math.abs(m.y-H.startY)),p.shiftKey)H.connectPoints=zs(H.startX,H.startY,m.x,m.y,H.connectHorizFirst).filter(D=>s.contains(D.x,D.y));else{let D=H.connectPoints?.length?H.connectPoints:[{x:H.startX,y:H.startY}];H.connectPoints=cc(D,m.x,m.y).filter(R=>s.contains(R.x,R.y))}xt(),U(!1);return}if(H.kind==="select"){let D=Math.max(1,Math.min(H.startX,H.lastX)),R=Math.min(s.width,Math.max(H.startX,H.lastX)),X=Math.max(1,Math.min(H.startY,H.lastY)),q=Math.min(s.height,Math.max(H.startY,H.lastY));y={x:D,y:X,width:R-D+1,height:q-X+1}}xt(),U(!1)}},{signal:e});let To=(p,m)=>{if(Kt.delete(p.pointerId),Kt.size<2&&(qt=null),!H||H.pointerId!==p.pointerId)return;let S=H;if(Hn(),m){Pe(),U(!1);return}if(S.kind==="move_area"&&!S.shift&&(S.kind="select",y={x:S.startX,y:S.startY,width:1,height:1}),S.kind==="pan"){p.button===2&&!S.moved&&d==="paste"?Qe("brush"):p.button===2&&!S.moved&&s.contains(S.startX,S.startY)&&j?.menuAt({x:S.startX,y:S.startY},p.clientX,p.clientY);return}if(S.kind==="brush"||S.kind==="erase_free"||S.kind==="move"||S.kind==="move_area"){Pe(),U(!0);return}if(S.kind==="line"){let I=Qn(S.startX,S.startY,S.lastX,S.lastY);s.beginBatch("line");let D=0;for(let R of I)jn(R.x,R.y)&&D++;s.commitBatch(),s.contains(S.lastX,S.lastY)&&(w={x:S.lastX,y:S.lastY},E=!0,ve.setTile(w),Ne.selectTile(w)),D>0?Ve():U(!1);return}if(S.kind==="connect"){let I=S.connectPoints?.length?S.connectPoints:[{x:S.startX,y:S.startY}],D=jt();mc(s,I,D,l)>0?(w={x:I[I.length-1].x,y:I[I.length-1].y},E=!0,ve.setTile(w),Ne.selectTile(w),Ve()):U(!1);return}if(S.kind==="rect"||S.kind==="rect_outline"){let I=ta(S.startX,S.startY,S.lastX,S.lastY,S.kind==="rect");s.beginBatch(S.kind);let D=0;for(let R of I)jn(R.x,R.y)&&D++;s.commitBatch(),s.contains(S.lastX,S.lastY)&&(w={x:S.lastX,y:S.lastY},E=!0,ve.setTile(w),Ne.selectTile(w)),D>0?Ve():U(!1);return}if(S.kind==="erase_rect"){let I=s.eraseRect(S.startX,S.startY,S.lastX,S.lastY,c,l);s.contains(S.lastX,S.lastY)&&(w={x:S.lastX,y:S.lastY},E=!0,ve.setTile(w),Ne.selectTile(w)),I>0?Ve():U(!1);return}if(S.kind==="select"&&y){let I=y.x,D=y.y,R=y.x+y.width-1,X=y.y+y.height-1;_=s.copyRegion(I,D,R,X),w={x:I,y:D},E=!0,ve.setTile(w),Ne.selectTile(w),Pe(),pe==="prefabs"&&Ei(),N(Lo(_)),U(!1)}};function Lo({width:p,height:m}){return O?fd(O.keys,p,m):g("clipboardReady").replace("{w}",String(p)).replace("{h}",String(m))}Le.addEventListener("pointerup",p=>To(p,!1),{signal:e}),Le.addEventListener("pointercancel",p=>To(p,!0),{signal:e}),Le.addEventListener("pointerleave",()=>{H||(M=null,xt(),U(!1))},{signal:e}),window.addEventListener("keydown",p=>{if(O&&(!O.onMap||Xe.inert||document.querySelector("dialog[open]")))return;let m=p.ctrlKey||p.metaKey;if((H?.kind==="move"||H?.kind==="move_area")&&p.key!=="Shift"&&p.key!=="Escape"&&Hn(),m&&p.key.toLowerCase()==="s"){p.preventDefault(),ts();return}if(m&&p.key.toLowerCase()==="f"){p.preventDefault(),ht.open(v.path);return}if(m&&p.key.toLowerCase()==="o"){p.preventDefault(),is();return}if(!(bf(p.target)&&!/^F\d+$/.test(p.key))&&!j?.keydown(p)){if(p.key==="Alt"){!C&&!j?.strong&&(C=!0,ui(),U(!1));return}if(p.code==="Space"){p.preventDefault(),$||($=!0,Xe.classList.add("wb2-panning"));return}if(!m&&p.key.toLowerCase()==="x"&&!p.repeat){A=!0,ui(),U(!1);return}if(m){let S=p.key.toLowerCase();if(S==="z"&&!p.shiftKey)p.preventDefault(),s.undo()&&Ve();else if(S==="y"||S==="z"&&p.shiftKey)p.preventDefault(),s.redo()&&Ve();else if(S==="c")p.preventDefault(),y?(_=s.copyRegion(y.x,y.y,y.x+y.width-1,y.y+y.height-1),N(Lo(_)),Pe()):w&&(_=s.copyRegion(w.x,w.y,w.x,w.y),Pe());else if(S==="x"){if(p.preventDefault(),y){let I=y.x,D=y.y,R=I+y.width-1,X=D+y.height-1;_=s.copyRegion(I,D,R,X),s.eraseRect(I,D,R,X,c,l),Ve()}}else S==="v"&&_&&(p.preventDefault(),Qe("paste"));return}if(p.key>="1"&&p.key<="9"){p.preventDefault(),Ge.selectSlot(Number(p.key)-1);return}if(p.key==="["){p.preventDefault(),Ge.stepPage(-1);return}if(p.key==="]"){p.preventDefault(),Ge.stepPage(1);return}switch(p.key.toLowerCase()){case"b":Qe("brush");break;case"l":Qe("line");break;case"c":Qe("connect");break;case"r":d==="paste"||p.shiftKey?ns():Qe("rect");break;case"f":Qe("fill");break;case"e":Qe("erase");break;case"s":Qe("select");break;case"v":_&&Qe("paste");break;case"i":Qe("inspect");break;case"m":O&&Qe("move");break;case"p":{let S=M??w;S&&wo(S.x,S.y,p.shiftKey);break}case"q":ns();break;case"h":Or("h");break;case"j":Or("v");break;case"g":f=!f,Pe(),U(!1);break;case"0":ft();break;case"delete":case"backspace":y&&(p.preventDefault(),s.eraseRect(y.x,y.y,y.x+y.width-1,y.y+y.height-1,c,l)>0&&Ve());break;case"escape":if(z)z=!1,ui();else if(H){let S=H;(S.kind==="move"||S.kind==="move_area")&&Nd(S),Hn()}else ht.isOpen?ht.close():At.hidden?d==="paste"?Qe("brush"):y?y=null:Xe.classList.contains("wb-focus")&&G.click():(At.hidden=!0,Yt.setAttribute("aria-pressed","false"));U(!1);break}}},{signal:e}),window.addEventListener("keyup",p=>{j?.keyup(p),p.key==="Alt"?(C=!1,ui(),U(!1)):p.code==="Space"?($=!1,Xe.classList.remove("wb2-panning")):p.key.toLowerCase()==="x"&&(A=!1,ui(),U(!1))},{signal:e}),window.addEventListener("blur",Po,{signal:e});function Po(){C=!1,A=!1,$=!1,j?.release(),Xe.classList.remove("wb2-panning"),ui(),U(!1)}function Fd(){if(!M&&!H)return{hover:null,ghost:null};if((C||z||j?.held==="pick")&&M)return{hover:{x:M.x,y:M.y,color:"pick"},ghost:{points:[M],valid:!0,mode:"pick"}};if(H){if(H.kind==="line"){let p=Qn(H.startX,H.startY,H.lastX,H.lastY);return{hover:M?{x:M.x,y:M.y,color:"hover"}:null,ghost:{points:p,valid:!0,mode:"line",prefabs:L??[v]}}}if(H.kind==="connect"){let p=H.connectPoints?.length?H.connectPoints:[{x:H.startX,y:H.startY}],m=jt(),S=Vs(p,m,l),I=S.length?[S[Math.floor(S.length/2)]]:void 0;return{hover:M?{x:M.x,y:M.y,color:"hover"}:null,ghost:{points:p,valid:!0,mode:"line",prefabs:I}}}if(H.kind==="rect"||H.kind==="rect_outline"){let p=ta(H.startX,H.startY,H.lastX,H.lastY,H.kind==="rect");return{hover:M?{x:M.x,y:M.y,color:"hover"}:null,ghost:{points:p,valid:!0,mode:"rect",prefabs:L??[v]}}}if(H.kind==="erase_rect"){let p=ta(H.startX,H.startY,H.lastX,H.lastY,!0);return{hover:M?{x:M.x,y:M.y,color:"delete"}:null,ghost:{points:p,valid:!0,mode:"erase"}}}if(H.kind==="select")return{hover:M?{x:M.x,y:M.y,color:"select"}:null,ghost:null}}if(!M)return{hover:null,ghost:null};if(A||j?.held==="delete"||d==="erase")return{hover:{x:M.x,y:M.y,color:"delete"},ghost:{points:[M],valid:!0,mode:"erase"}};if(d==="paste"&&_)return{hover:{x:M.x,y:M.y,color:"hover"},ghost:{points:[M],valid:!0,mode:"paste",block:{width:_.width,height:_.height,tiles:_.tiles}}};if(d==="connect"){let p=jt(),m=Vs([M],p,l);return{hover:{x:M.x,y:M.y,color:"hover"},ghost:{points:[M],valid:!0,mode:"place",prefabs:m.length?[m[0]]:void 0}}}return d==="brush"||d==="line"||d==="rect"||d==="rect_outline"?{hover:{x:M.x,y:M.y,color:"hover"},ghost:{points:[M],valid:!0,mode:"place",prefabs:L??[v]}}:{hover:{x:M.x,y:M.y,color:d==="inspect"?"select":"hover"},ghost:null}}function Zd(){let p=document.documentElement.dataset.theme==="light",{hover:m,ghost:S}=Fd(),I=y??(w?{x:w.x,y:w.y,width:1,height:1}:null),D=pt.render(s,{camera:W,filter:c,grid:f,lightTheme:p,neutral:!!O,multiZPreview:b&&s.zLevels.length>1,selection:I,hover:m,ghost:S,marks:j?.live.marks()});j?.live.cameraMoved(),D&&!he&&!It.parentElement?.hidden&&pt.renderMinimap(It,s,W,D.cssW,D.cssH,!!O),xt()}function ui(){if(j){let p=C||z||j.held==="pick"?"pick":A||j.held==="delete"?"erase":"";p?Xe.dataset.mod=p:delete Xe.dataset.mod,j.status();return}C?(ci.hidden=!1,ci.className="wb2-mod-pill is-pick",ci.textContent=`ALT · ${g("eyedropper")}`,Xe.dataset.mod="pick"):A?(ci.hidden=!1,ci.className="wb2-mod-pill is-erase",ci.textContent=`X · ${g("quickErase")}`,Xe.dataset.mod="erase"):(ci.hidden=!0,delete Xe.dataset.mod)}function zi(p,m){p.textContent!==m&&(p.textContent=m)}function xt(){j?.status();let p=M??w;zi(lo,p?`X ${p.x}  Y ${p.y}  Z ${s.z}`:`${s.width}×${s.height} Z${s.z}`),zi(Dn,`${Math.round(W.zoom/32*100)}%`),zi(Rn,pt.backend.toUpperCase());let m=pt.backend==="webgl2"?g("backendWebgl2Tip"):g("backendCanvas2dTip");if(Rn.title!==m&&(Rn.title=m),d==="connect"){let D=jt(),R=D.kind==="pipe"?` · L${D.pipingLayer}`:"";zi(Cr,`CONNECT(${D.kind.toUpperCase()}) · ${D.basePath}${R}`)}else if(L)zi(Cr,`${g("stamp")} (${L.length} atoms)`);else{let D=ot(v,"dir")??l?.types[v.path]?.dir??2,R=ff[D]??"";zi(Cr,`${v.path}${R?` ${R}`:""} · ${h?"SMART":"ADD"}`)}let S=s.totalChangedTiles;zi(Ya,S>0?`${S} Δ`:g("editedBadge")+": 0"),Ya.classList.toggle("has-edits",S>0);let I=rt.getStats();zi(co,`${I.sheetsLoaded} DMI · ${I.spritesCached} spr${I.pending?` · ${I.pending}…`:""}`)}function Pe(){let p=s.dirty;document.documentElement.dataset.worldDirty=Xe.dataset.dirty=String(p);let m=s.displayTitle?s.displayTitle:s.path?s.path.split(/[\\/]/).at(-1):g("untitled");Zi.textContent=m,Zi.title=s.path??s.displayTitle??g("untitled"),kr.textContent=`${s.width}×${s.height}`;let S=s.zLevels.map(R=>`${R}:${s.zNames?.get(R)??""}`),I=Array.from(Ht.options).map(R=>`${R.value}:${R.dataset.zname??""}`);S.join(",")!==I.join(",")&&Ht.replaceChildren(...s.zLevels.map(R=>{let X=s.zNames?.get(R),q=new Option(X?`Z${R} · ${X}`:`Z${R}`,String(R));return X&&(q.dataset.zname=X),q})),Ht.value=String(s.z),Ct.hidden=s.zLevels.length<=1,Ct.setAttribute("aria-pressed",String(b)),Et.disabled=!s.canUndo,Ut.disabled=!s.canRedo;for(let[R,X]of Ti)X.setAttribute("aria-pressed",String(R===d)),R==="paste"&&(X.disabled=!_);Pi.setAttribute("aria-pressed",String(h)),_i.setAttribute("aria-pressed",String(f)),rn.setAttribute("aria-pressed",String(c.areaTint)),li.hidden=!_,li.textContent=T==="replace"?g("pasteModeReplace"):g("pasteModeOverlay");let D=ue||s.isLiveSnapshot;s.isLiveSnapshot?(it.hidden=!1,it.classList.add("is-snapshot"),it.textContent=ke()?"实机快照 · 仅导出":"LIVE SNAPSHOT · EXPORT ONLY",it.title=ke()?`来源：实机 Z${s.liveZ??1} 起点 (${s.liveOriginX}, ${s.liveOriginY})，不会污染服务器磁盘`:`Virtual snapshot from live Z${s.liveZ??1} origin (${s.liveOriginX}, ${s.liveOriginY}); export-only`):ue?(it.hidden=!1,it.classList.remove("is-snapshot"),it.textContent=ke()?"只读保护 · 仅导出":"READ-ONLY · EXPORT ONLY",it.title=ke()?"生产服工作区只读保护已启用：禁止覆盖服务器磁盘地图，仅支持导出 .dmm 与实时推送":"Workspace read-only guard active: disk writes blocked, export .dmm or push live edits"):it.hidden=!0,Sr.textContent=D?g("exportDmm"):g("saveMap"),$t.title=D?`${g("exportDmm")} (Ctrl+S)`:`${g("saveMap")} (Ctrl+S)`,Mt.hidden=!!Z.demo||ue,$t.classList.toggle("is-dirty",p),Fe&&(V.setAttribute("aria-pressed",String(Fe.isOpen||Ne.active)),V.classList.toggle("is-live-ready",Ne.ready),V.classList.toggle("is-live-booting",Ne.phase==="booting")),_r.hidden=!Ne.ready,ui(),xt(),j?.sync()}let _o=new ResizeObserver(()=>U(!0));_o.observe(Le),window.addEventListener("resize",()=>U(!0),{signal:e}),Le.addEventListener("webglcontextrestored",()=>U(!0),{signal:e});let Co=new MutationObserver(()=>U(!1));Co.observe(document.documentElement,{attributes:!0,attributeFilter:["data-theme"]});let Wd=()=>{let p=(m,S)=>{let I=m.querySelector("span");I&&(I.textContent=S)};p(Ct,g("multiZPreview")),Ct.title=g("multiZPreviewTip"),Mt.title=g("switchWorkspace"),Mt.setAttribute("aria-label",g("switchWorkspace")),p(ni,g("openMap")),ni.title=`${g("openMap")} (Ctrl+O)`,p(ri,g("new")),p(Wi,g("exportDmm")),O||p(V,g("liveMode")),G.title=g("expand"),oe.title=g("toggleLeft"),Be.title=g("toggleRight"),p(Pi,g("smartReplace")),Pi.title=g("smartReplaceTip"),p(_i,g("grid")),_i.title=`${g("grid")} (G)`,p(rn,g("areaTint")),p(Yt,g("layerFilter")),p(an,g("globalSearch")),an.title=`${g("globalSearch")} (Ctrl+F)`,p(Mn,g("lintMap")),Et.title=`${g("undo")} (Ctrl+Z)`,Ut.title=`${g("redo")} (Ctrl+Y)`,Li.title=`${g("rotate")} (Q / R)`,si.title=`${g("mirrorH")} (H)`,oi.title=`${g("mirrorV")} (J)`,sn.title=`${g("fit")} (0)`,Ln.textContent=g("tabTypes"),Pn.textContent=g("tabPrefabs"),_n.replaceChildren(g("tabLint"),on),An.textContent=g("tabInspector"),In.replaceChildren(g("tabLiveVv"),_r),l?(Je.textContent=g("dmeReady").replace("{n}",String(l.type_count??Object.keys(l.types).length)).replace("{ms}",String(l.parse_ms??0)),Je.title=`${l.dme||".dme"} · ${g("reindexDme")}`):Z.demo&&(Je.textContent=g("dmeFallback")),Ci(),pe==="lint"&&ln(),Fe?.refreshLocale(),Pe(),j?.relabel()};window.addEventListener("dmrun-studio-lang-changed",Wd,{signal:e}),e.addEventListener("abort",()=>{ne.active&&Ja(),O&&ne.remember(),clearTimeout(Ke),cancelAnimationFrame(_t),_o.disconnect(),Co.disconnect(),pt.dispose(),rt.dispose()},{once:!0}),j=Wt&&md(Wt),O&&i?Ri(o):(w={x:Math.ceil(s.width/2),y:Math.ceil(s.height/2)},E=!1),Ai(),ve.setTile(w),Ne.selectTile(w),Pe(),Fe&&Qc()&&Fe.toggleBar();let $n=O||t||s.dirty?void 0:ne.drafts.ids().find(p=>!ne.list.some(m=>m.id===p&&m.doc)),Eo=$n===void 0?void 0:ne.drafts.read($n);Eo&&$n!==void 0&&pn(async()=>{if(await ei(g("draftRecovered"),{signal:e})){if(e.aborted)return;let p=await es(Eo);if(e.aborted)return;Ri(ne.restore($n,p)),ft(),p.path&&N(`${p.path} (${s.width}×${s.height} · Z${s.z})`),Ve()}else e.aborted||ne.drafts.drop($n)}),Gi(!1),Z.demo||Z.request("studio/info",{signal:e}).then(p=>{if(e.aborted)return;let m=!!p?.info?.workspace_readonly;m!==ue&&(ue=m,Pe())}).catch(()=>{}),t&&!Z.demo?pn(()=>Ii(t.path,t.z,{centerX:t.x+t.width/2,centerY:t.y+t.height/2,zoom:32})):ae||di||(a&&!ne.active?pn(async()=>{await Xi(a),!(e.aborted||ne.active||di&&di!==a)&&(Ri(ne.add(dt.createStarterStation(),!0)),ft())}):!i||!o.camera?requestAnimationFrame(()=>ft()):requestAnimationFrame(()=>U(!0)))}function kd(r,e,t,i,n,a){let o=0,s=0,l=null,c=!1;r.addEventListener("pointerdown",h=>{if(h.button!==0||(l=r.closest(".wb2"),!l))return;c=!0,o=h.clientX;let f=n===1?r.previousElementSibling:r.nextElementSibling;s=f?f.getBoundingClientRect().width:260,r.setPointerCapture(h.pointerId),r.classList.add("is-dragging")},{signal:a}),r.addEventListener("pointermove",h=>{if(!c||!l)return;let f=(h.clientX-o)*n,b=Math.max(t,Math.min(i,Math.round(s+f)));l.style.setProperty(e,`${b}px`)},{signal:a});let d=()=>{c=!1,r.classList.remove("is-dragging")};r.addEventListener("pointerup",d,{signal:a}),r.addEventListener("pointercancel",d,{signal:a})}un.mount=Td;typeof window<"u"&&(window.__dmrunWorld={mount:Td});})();
//! Built-in procedural 32x32 pixel-art sprite library for DMRun World Studio 2.0.
//! Provides original, zero-dependency, lazy-initialized SS13-style pixel art
//! whenever no workspace `.dme`/`.dmi` asset is loaded (or a sheet fails to load).
