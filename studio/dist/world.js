"use strict";(()=>{function La(a){let e=a.trim();if(/^[a-z][a-z0-9+.-]+:\/\//i.test(e)&&!/^[a-z]:/i.test(e))return e;let t=e.replaceAll("\\","/").replace(/^\/\/\?\/UNC\//i,"//").replace(/^\/\/\?\/(?=[a-z]:\/)/i,"");return(t.startsWith("//")?"/":"")+t.replace(/\/{2,}/g,"/")}var nn=document.currentScript,{action:Nt,addMessages:Rp,api:Y,area:zp,badge:Bp,btn:$p,buildApiUrl:Op,buildAtelierImageUrl:Vp,copy:Hp,disclosure:jp,el:p,field:pt,form:Rn,grid:Ca,HttpError:Np,imports:Fp,input:le,modal:Ut,mono:ii,muted:We,numeric:Mr,panel:Zp,poll:Wp,row:Tt,run:rn,scoped:Up,segment:Xp,select:$t,stack:Yp,t:R,toast:j,toggle:Gp,withBridgeToken:qp,withBrowse:Kp}=nn.services;function Pi(a,e={}){return e.signal?.aborted?Promise.resolve(!1):new Promise(t=>{let i=!1,n=h=>{i||(i=!0,t(h))},r=p("button","",e.cancelLabel||R("cancel"));r.type="button",r.dataset.confirmCancel="true";let o=p("button",e.danger?"danger":"primary",e.confirmLabel||R("confirm"));o.type="button",o.dataset.confirmOk="true";let s=p("p","confirm-modal-msg",a),c=p("div","row confirm-modal-actions",r,o),l=Ut(e.title||"confirm",s,c);l.classList.add("confirm-modal"),l.dataset.confirmModal="true";let d=()=>{n(!1),l.open&&l.close()};e.signal?.addEventListener("abort",d,{once:!0}),r.onclick=()=>{n(!1),l.close()},o.onclick=()=>{n(!0),l.close()},l.addEventListener("cancel",()=>n(!1),{once:!0}),l.addEventListener("close",()=>{e.signal?.removeEventListener("abort",d),n(!1)},{once:!0}),(e.danger?r:o).focus()})}function Ws(a){if(!a||a.length>1024)return;let e=/^list\s*\(([^()]*)\)$/i.exec(a.trim());if(!e)return;let t=e[1].split(",");if(![9,12,16,20].includes(t.length)||t.some(n=>!n.trim()))return;let i=t.map(Number);if(i.every(Number.isFinite))return i.length<=12?[i[0],i[1],i[2],0,i[3],i[4],i[5],0,i[6],i[7],i[8],0,0,0,0,1,i[9]??0,i[10]??0,i[11]??0,0]:(i.length===16&&i.push(0,0,0,0),i)}function Us(a,e){for(let t=0;t<a.length;t+=4){let i=a[t],n=a[t+1],r=a[t+2],o=a[t+3];for(let s=0;s<4;s++)a[t+s]=i*e[s]+n*e[s+4]+r*e[s+8]+o*e[s+12]+255*e[s+16]}}var Xs=[2,1,4,8],_a=[2,1,4,8,6,10,5,9];function Ys(a,e,t,i){return a+i*e+t}function Gs(a,e,t,i){return{x:a%e*t,y:Math.floor(a/e)*i,width:t,height:i}}var Ec="__builtin__/",Ot="__builtin__/turfs",$e="__builtin__/objs",$i="__builtin__/pipes",zn="__builtin__/mobs";var qs={black:"#1a1e24",white:"#e8eef5",red:"#e05252",crimson:"#dc2646",green:"#3dd67a",lime:"#5ce668",blue:"#4a9eff",cyan:"#4cc9f0",aqua:"#4cc9f0",yellow:"#f2c94c",gold:"#f2c94c",orange:"#f2943c",amber:"#e6a832",purple:"#a66cff",violet:"#a66cff",pink:"#f279b8",magenta:"#e65cd0",teal:"#2ca6a4",gray:"#8a96a6",grey:"#8a96a6",silver:"#b8c4d2",brown:"#9e6d47"},Ks={NORTH:1,SOUTH:2,EAST:4,WEST:8,NORTHEAST:5,SOUTHEAST:6,NORTHWEST:9,SOUTHWEST:10},Ac=new Set([1,2,4,5,6,8,9,10]),no=["space","floor_iron","floor_dark","floor_white","floor_plating","floor_engine","floor_hazard","floor_catwalk",...Array.from({length:16},(a,e)=>`wall-${e}`),...Array.from({length:16},(a,e)=>`rwall-${e}`)],ro=["grille","window","window_reinforced","window_spawner","lattice","catwalk","airlock","airlock_command","airlock_engineering","airlock_medical","airlock_security","airlock_external","airlock_glass","airlock_command_glass","airlock_engineering_glass","airlock_medical_glass","airlock_security_glass","airlock_external_glass","firedoor","computer","computer_comms","computer_crew","computer_sec","computer_eng","chair","chair_office",...Array.from({length:16},(a,e)=>`table-${e}`),"light","closet","closet_command","closet_engineering","closet_medical","closet_security","crate","apc","airalarm","firealarm","vending","bed","smes","power_terminal","vent_pump","vent_scrubber","disposal_bin","decal_hazard","decal_blue","decal_teal","decal_red","decal_amber","landmark","landmark_start","spawner"],ao=["human","human_command","human_medical","human_eng","human_sec"],Ic=new Set(no),Dc=new Set(ro),Rc=new Set(ao),an=new Map;function li(a){return typeof a=="string"&&a.startsWith(Ec)}function so(a,e){return li(a)?a===Ot?Ic.has(e)||e.startsWith("space:"):a===$e?Dc.has(e):a===$i?e.startsWith("cable:")||e.startsWith("pipe:")||e.startsWith("disposal:"):a===zn?Rc.has(e):!1:!1}function oo(a){if(a===Ot)return[...no];if(a===$e)return[...ro];if(a===zn)return[...ao];if(a===$i)return["cable:4-8:#f2c94c","pipe:supply:smart:4","pipe:scrubbers:smart:2","disposal:segment"]}function lo(a){let e=(a||"").toLowerCase();if(e){if(e==="/turf/closed/wall"||e.startsWith("/turf/closed/wall/")||/^\/turf\/.*\/wall(\/|$)/.test(e)){let i=e.includes("r_wall")||e.includes("reinforced")||e.includes("plastitanium")||e.includes("titanium")||e.includes("vault")?"rwall":"wall";return{kind:"turf",smoothing_flags:1,base_icon_state:i,icon_state:`${i}-0`,smoothing_groups:["builtin_wall"],can_smooth_with:["builtin_wall","builtin_wall_neighbor"]}}if(/^\/obj\/machinery\/door\/(airlock|firedoor)(\/|$)/.test(e)||/^\/obj\/structure\/window\/(reinforced\/)?fulltile(\/|$)/.test(e)||/^\/obj\/effect\/spawner\/structure\/window(\/|$)/.test(e))return{kind:"obj",smoothing_groups:["builtin_wall_neighbor"]};if(/^\/obj\/structure\/table(\/|$)/.test(e))return{kind:"obj",smoothing_flags:1,base_icon_state:"table",icon_state:"table-0",smoothing_groups:["builtin_table"],can_smooth_with:["builtin_table"]}}}function co(a){if(!a)return null;let e=a.trim();return!e||e==="null"?null:e.length>=2&&(e.startsWith('"')&&e.endsWith('"')||e.startsWith("'")&&e.endsWith("'"))?e.slice(1,-1).replace(/\\(["'\\])/g,"$1"):e}function oi(a){if(!a)return;let e=a.trim();if(!e||e==="null")return;let t=Number(e);return Number.isFinite(t)?t:void 0}function zc(a){if(!a)return;let e=a.trim(),t=e.toUpperCase();if(t in Ks)return Ks[t];let i=Number(e);return Number.isInteger(i)&&Ac.has(i)?i:void 0}function uo(a){return a<0?0:a>1?1:a}function Bc(a){return a<0?0:a>255?255:Math.round(a)}function Bn(a){if(!a)return null;let e=co(a);if(!e)return null;let t=e.trim().toLowerCase();if(!t||t==="null"||t==="none")return null;if(t in qs)return Bn(qs[t]);if(t.startsWith("#")){let i=t.slice(1);if(i.length===3&&/^[0-9a-f]{3}$/.test(i))return[parseInt(i[0],16)*17,parseInt(i[1],16)*17,parseInt(i[2],16)*17];if((i.length===6||i.length===8)&&/^[0-9a-f]+$/.test(i))return[parseInt(i.slice(0,2),16),parseInt(i.slice(2,4),16),parseInt(i.slice(4,6),16)]}return null}function Aa(a,e,t){let i=n=>Bc(n).toString(16).padStart(2,"0");return`#${i(a)}${i(e)}${i(t)}`}function Js(a,e){let t=Bn(a);return t?Aa(t[0],t[1],t[2]):e}function po(a,e){let t=Bn(a)??[180,180,180];return Aa(t[0]*e,t[1]*e,t[2]*e)}function ho(a,e){let t=Bn(a)??[180,180,180];return Aa(t[0]+(255-t[0])*e,t[1]+(255-t[1])*e,t[2]+(255-t[2])*e)}function $c(a,e){let t=e!==void 0&&Number.isFinite(e)?uo(e/255):1,i=Bn(a);return i?[i[0]/255,i[1]/255,i[2]/255,t]:[1,1,1,t]}function Tr(a){if(/\/directional\/north(\/|$)/.test(a))return 1;if(/\/directional\/south(\/|$)/.test(a))return 2;if(/\/directional\/east(\/|$)/.test(a))return 4;if(/\/directional\/west(\/|$)/.test(a))return 8}function Xt(a){return a===1||a===2||a===4||a===8?a:a&2?2:a&1?1:a&4?4:a&8?8:2}function fo(a){let e=(a.path||"").trim();if(!e)return;let t=e.toLowerCase();if(a.kind==="area"||t==="/area"||t.startsWith("/area/"))return;let i=null,n,r,o,s,c,l=0,d=0,h=0,f=0,v=0,x;if(a.vars&&a.vars.length>0)for(let g=0;g<a.vars.length;g++){let{key:T,value:L}=a.vars[g];switch(T){case"icon_state":i=co(L);break;case"dir":{let y=zc(L);y!==void 0&&(n=y);break}case"color":r=L.trim()==="null"?null:L;break;case"alpha":{let y=oi(L);y!==void 0&&(o=y);break}case"layer":{let y=oi(L);y!==void 0&&(s=y);break}case"plane":{let y=oi(L);y!==void 0&&(c=y);break}case"pixel_x":{let y=oi(L);y!==void 0&&(l=y);break}case"pixel_y":{let y=oi(L);y!==void 0&&(d=y);break}case"pixel_w":{let y=oi(L);y!==void 0&&(h=y);break}case"pixel_z":{let y=oi(L);y!==void 0&&(f=y);break}case"invisibility":{let y=oi(L);y!==void 0&&(v=y);break}case"piping_layer":{let y=oi(L);y!==void 0&&Number.isInteger(y)&&y>=1&&y<=5&&(x=y);break}default:break}}let k=o!==void 0&&Number.isFinite(o)?uo(o/255):1,P=(g,T,L,y,w=!1)=>({icon:g,state:T,dir:y??n??Tr(t)??2,color:w?[1,1,1,k]:$c(r,o),layer:s??L,plane:c??0,pixelX:l+h,pixelY:d+f,invisibility:v,gagsConfig:null,gagsColors:null});if(a.kind==="turf"||t==="/turf"||t.startsWith("/turf/")){if(t.includes("space")||t.includes("openspace")||t.includes("open_space")){let g=i&&i.trim()?`space:${i.trim()}`:"space";return P(Ot,g,2,2)}if(t.includes("/closed/")||t.includes("wall")){let g=t.includes("r_wall")||t.includes("reinforced")||t.includes("plastitanium")||t.includes("titanium")||t.includes("vault");return P(Ot,g?"rwall-0":"wall-0",2,2)}return t.includes("plating")?P(Ot,"floor_plating",2,2):t.includes("catwalk")?P(Ot,"floor_catwalk",2,2):t.includes("hazard")?P(Ot,"floor_hazard",2,2):t.includes("engine")?P(Ot,"floor_engine",2,2):t.includes("white")||t.includes("medical")||t.includes("sterile")||t.includes("freezer")?P(Ot,"floor_white",2,2):t.includes("dark")||t.includes("blue")||t.includes("command")||t.includes("bridge")?P(Ot,"floor_dark",2,2):P(Ot,"floor_iron",2,2)}if(a.kind==="mob"||t==="/mob"||t.startsWith("/mob/")){let g="human";return t.includes("captain")||t.includes("command")||t.includes("hop")?g="human_command":t.includes("medical")||t.includes("doctor")||t.includes("cmo")?g="human_medical":t.includes("engineer")||t.includes("atmos")||t.includes("ce")?g="human_eng":(t.includes("security")||t.includes("officer")||t.includes("warden"))&&(g="human_sec"),P(zn,g,4)}if(t.includes("/effect/spawner/structure/window"))return P($e,"window_spawner",3.2,2);if(t.includes("/effect/turf_decal")||t.includes("/effect/decal")){let g="decal_hazard";return t.includes("blue")||t.includes("command")?g="decal_blue":t.includes("green")||t.includes("teal")||t.includes("medical")?g="decal_teal":t.includes("red")||t.includes("sec")?g="decal_red":(t.includes("yellow")||t.includes("amber")||t.includes("delivery"))&&(g="decal_amber"),P($e,g,2.04)}if(t.includes("/effect/landmark")){let g=t.includes("start")||t.includes("latejoin")||t.includes("spawn");return P($e,g?"landmark_start":"landmark",10,2)}if(t.includes("/effect/spawner")||t.includes("/effect/mapping_helpers")||t.includes("/effect/abstract"))return P($e,"spawner",10,2);if(/\/(cable|wire|wiring)(\/|$)/.test(t)){let g=i&&/^[0-9]+(?:-[0-9]+)*$/.test(i.trim())?i.trim():"4-8",T="#f2c94c";t.includes("/red")?T="#e05252":t.includes("/blue")?T="#4a9eff":t.includes("/green")?T="#3dd67a":t.includes("/orange")?T="#f2943c":t.includes("/cyan")?T="#4cc9f0":t.includes("/white")?T="#dce6f2":t.includes("/pink")&&(T="#f279b8");let L=Js(r,T);return P($i,`cable:${g}:${L}`,2.44,2,!0)}if(/\/(disposalpipe|disposal_pipe|disposal_pipes|disposals?\/pipe)/.test(t)){let g="segment";return t.includes("junction")?g="junction":t.includes("trunk")&&(g="trunk"),P($i,`disposal:${g}`,2.35)}if(t.includes("vent_pump"))return P($e,"vent_pump",2.46);if(t.includes("vent_scrubber"))return P($e,"vent_scrubber",2.46);if(/\/(atmospherics\/pipe|atmospherics\/components|pipes?)(\/|$)/.test(t)){let g=/(?:\/layer_?|[_-]l)([1-5])(?=\/|$)/i.exec(t),T=x??(g?Number(g[1]):t.includes("supply")?4:t.includes("scrub")?2:3),L="general";t.includes("supply")?L="supply":t.includes("scrub")?L="scrubbers":t.includes("fuel")||t.includes("orange")?L="orange":t.includes("yellow")?L="yellow":t.includes("cyan")?L="cyan":t.includes("blue")?L="blue":t.includes("red")?L="red":t.includes("green")?L="green":(t.includes("violet")||t.includes("purple"))&&(L="purple"),r&&(L=Js(r,"#74b88a"));let y="smart";return t.includes("/smart/")||(t.includes("manifold4w")?y="manifold4w":t.includes("manifold")?y="manifold":y="simple"),P($i,`pipe:${L}:${y}:${T}`,2.4+T*.004,n??2,!!r)}if(t.includes("firedoor")||t.includes("firelock"))return P($e,"firedoor",3.12);if(t.includes("airlock")||t.includes("/door")){let g=t.includes("glass"),T="airlock";return t.includes("external")||t.includes("highsecurity")||t.includes("vault")?T="airlock_external":t.includes("command")||t.includes("bridge")?T="airlock_command":t.includes("engineering")||t.includes("atmos")?T="airlock_engineering":t.includes("medical")||t.includes("virology")||t.includes("medbay")?T="airlock_medical":(t.includes("security")||t.includes("brig"))&&(T="airlock_security"),g&&(T+="_glass"),P($e,T,3.1)}if(t.includes("grille"))return P($e,"grille",2.9,2);if(t.includes("window")){let g=t.includes("reinforced")||t.includes("plastitanium")||t.includes("fulltile");return P($e,g?"window_reinforced":"window",3.2,2)}if(t.includes("lattice/catwalk"))return P($e,"catwalk",2.2,2);if(t.includes("lattice"))return P($e,"lattice",2.2,2);if(t.includes("computer")||t.includes("console")){let g="computer";return t.includes("communications")||t.includes("comms")?g="computer_comms":t.includes("crew")||t.includes("med_data")||t.includes("medical")?g="computer_crew":t.includes("security")||t.includes("sec_data")||t.includes("brig")?g="computer_sec":(t.includes("power")||t.includes("atmos")||t.includes("engine")||t.includes("solar"))&&(g="computer_eng"),P($e,g,3.05)}if(t.includes("chair")||t.includes("stool")){let g=t.includes("office")||t.includes("comfy")||t.includes("captain");return P($e,g?"chair_office":"chair",3.02)}if(t.includes("/table"))return P($e,"table-0",3,2);if(/\/machinery\/light(\/|$)/.test(t)||t.endsWith("/light"))return P($e,"light",3.3);if(t.includes("/closet/crate")||t.includes("/crate"))return P($e,"crate",3.04,2);if(t.includes("/closet")||t.includes("/locker")){let g="closet";return t.includes("command")||t.includes("captain")?g="closet_command":t.includes("engineering")||t.includes("atmos")?g="closet_engineering":t.includes("medical")||t.includes("medbay")||t.includes("doctor")?g="closet_medical":(t.includes("security")||t.includes("warden")||t.includes("hos"))&&(g="closet_security"),P($e,g,3.06,2)}if(t.includes("/power/apc")||t.endsWith("/apc"))return P($e,"apc",3.3,n??Tr(t)??1);if(t.includes("/power/smes")||t.endsWith("/smes"))return P($e,"smes",3.06,2);if(t.includes("/power/terminal"))return P($e,"power_terminal",2.45);if(t.includes("airalarm"))return P($e,"airalarm",3.3,n??Tr(t)??1);if(t.includes("firealarm"))return P($e,"firealarm",3.3,n??Tr(t)??1);if(t.includes("vending"))return P($e,"vending",3.06,2);if(t.includes("/bed"))return P($e,"bed",3.01,2);if(t.includes("/machinery/disposal"))return P($e,"disposal_bin",3.05,2)}function Ie(a,e=1){let t=(s,c,l,d,h)=>{if(l<=0||d<=0)return;a.fillStyle=h;let f=Math.round(s),v=Math.round(c),x=Math.round(l),k=Math.round(d);e===1?a.fillRect(f,v,x,k):e===4?a.fillRect(32-v-k,f,k,x):e===2?a.fillRect(32-f-x,32-v-k,x,k):a.fillRect(v,32-f-x,k,x)},i=(s,c,l)=>t(s,c,1,1,l),n=(s,c,l,d)=>t(s,c,l,1,d),r=(s,c,l,d)=>t(s,c,1,l,d);return{px:i,rect:t,hline:n,vline:r,box:(s,c,l,d,h)=>{n(s,c,l,h),n(s,c+d-1,l,h),r(s,c,d,h),r(s+l-1,c,d,h)}}}function Oc(a){let e=2166136261;for(let t=0;t<a.length;t++)e=Math.imul(e^a.charCodeAt(t),16777619);return e>>>0}function Vc(a){let e=a>>>0;return()=>{e=e+1831565813>>>0;let t=Math.imul(e^e>>>15,1|e);return t=t+Math.imul(t^t>>>7,61|t)^t,((t^t>>>14)>>>0)/4294967296}}function Hc(a,e){let t=Ie(a);t.rect(0,0,32,32,"#080d18");let i=Vc(Oc(e||"space")^2654435769);for(let o=0;o<14;o++){let s=Math.floor(i()*32),c=Math.floor(i()*32);t.px(s,c,o%2===0?"#0d1526":"#101b30")}let n=["#e8f2ff","#9fe3ff","#ffd694","#b8ccf2","#6ec5eb"],r=7;for(let o=0;o<r;o++){let s=2+Math.floor(i()*28),c=2+Math.floor(i()*28),l=n[Math.floor(i()*n.length)];if(t.px(s,c,l),o===0){let d="rgba(180, 224, 255, 0.38)";t.px(s-1,c,d),t.px(s+1,c,d),t.px(s,c-1,d),t.px(s,c+1,d),t.px(s,c,"#ffffff")}}}function jc(a){let e=Ie(a);e.rect(0,0,32,32,"#5b6470");for(let t=0;t<2;t++)for(let i=0;i<2;i++){let n=i*16,r=t*16,o=(i+t)%2===0?"#616b78":"#5c6673";e.rect(n+1,r+1,15,15,o),e.hline(n+1,r+1,14,"#727e8e"),e.vline(n+1,r+1,14,"#6c7787"),e.hline(n+2,r+15,14,"#4f5865"),e.vline(n+15,r+2,14,"#4f5865"),e.hline(n+4,r+5,6,"#677280"),e.hline(n+7,r+10,5,"#677280"),e.hline(n,r,16,"#3b434f"),e.vline(n,r,16,"#3b434f"),e.px(n+3,r+3,"#464f5c"),e.px(n+13,r+3,"#464f5c"),e.px(n+3,r+13,"#464f5c"),e.px(n+13,r+13,"#464f5c")}}function Nc(a){let e=Ie(a);e.rect(0,0,32,32,"#3a4556");for(let t=0;t<2;t++)for(let i=0;i<2;i++){let n=i*16,r=t*16;e.rect(n+1,r+1,15,15,(i+t)%2===0?"#3c485a":"#374252"),e.hline(n+1,r+1,14,"#4a586e"),e.vline(n+1,r+1,14,"#455267"),e.hline(n+2,r+15,14,"#2f3847"),e.vline(n+15,r+2,14,"#2f3847"),e.hline(n,r,16,"#232a36"),e.vline(n,r,16,"#232a36")}e.hline(2,15,12,"#4d6d96"),e.hline(18,15,12,"#4d6d96"),e.vline(15,2,12,"#4d6d96"),e.vline(15,18,12,"#4d6d96"),e.rect(15,15,2,2,"#6389b8")}function Fc(a){let e=Ie(a);e.rect(0,0,32,32,"#cfd8e0");for(let t=0;t<2;t++)for(let i=0;i<2;i++){let n=i*16,r=t*16;e.rect(n+1,r+1,15,15,(i+t)%2===0?"#d5dfe7":"#cdd7e0"),e.hline(n+1,r+1,14,"#e6eef4"),e.vline(n+1,r+1,14,"#e0e9f0"),e.hline(n+2,r+15,14,"#b8c5d1"),e.vline(n+15,r+2,14,"#b8c5d1"),e.hline(n,r,16,"#9aaab8"),e.vline(n,r,16,"#9aaab8")}e.rect(15,15,2,2,"#879dae"),e.px(0,0,"#879dae")}function Zc(a){let e=Ie(a);e.rect(0,0,32,32,"#3c434d"),e.box(0,0,32,32,"#252a32"),e.hline(1,1,30,"#4c5562"),e.vline(1,1,30,"#48515d"),e.hline(1,30,30,"#2f353e"),e.vline(30,1,30,"#2f353e"),e.hline(2,16,28,"#292f38"),e.hline(2,17,28,"#47505c"),e.vline(16,2,28,"#292f38"),e.vline(17,2,28,"#47505c");for(let i=4;i<28;i++)i>13&&i<19||(e.px(i,i,"#2c323b"),e.px(i+1,i,"#48515e"));let t=[[3,3],[27,3],[3,27],[27,27],[13,3],[19,3],[13,27],[19,27],[3,13],[3,19],[27,13],[27,19]];for(let[i,n]of t)e.px(i,n,"#22272f"),e.px(i+1,n+1,"#596370")}function Wc(a){let e=Ie(a);e.rect(0,0,32,32,"#3d444f"),e.box(0,0,32,32,"#252a32");for(let t=1;t<7;t++)for(let i=1;i<31;i++){let n=i+t>>2&1;e.px(i,t,n===0?"#d9a226":"#242830"),e.px(i,31-t,n===0?"#d9a226":"#242830")}e.hline(1,7,30,"#232830"),e.hline(1,24,30,"#232830"),e.rect(2,8,28,16,"#49525f"),e.hline(2,8,28,"#5d6878"),e.hline(2,23,28,"#38404b"),e.px(4,10,"#2c323c"),e.px(27,10,"#2c323c"),e.px(4,21,"#2c323c"),e.px(27,21,"#2c323c")}function Uc(a){let e=Ie(a);e.rect(0,0,32,32,"#363d47"),e.box(0,0,32,32,"#22272e");for(let t=4;t<=26;t+=6)for(let i=4;i<=24;i+=8)e.rect(i,t,5,3,"#1f242c"),e.hline(i,t+3,5,"#505a68");e.rect(1,1,5,2,"#d49b28"),e.rect(26,1,5,2,"#d49b28"),e.rect(1,29,5,2,"#d49b28"),e.rect(26,29,5,2,"#d49b28")}function Qs(a,e){let t=Ie(a);e||t.rect(0,0,32,32,"#19202a"),t.box(0,0,32,32,"#2c3440"),t.box(1,1,30,30,"#647080"),t.hline(1,1,30,"#8391a3"),t.vline(1,1,30,"#7a8799");for(let i=5;i<28;i+=4)t.vline(i,2,28,"#4c5766"),t.vline(i+1,2,28,"#768394");for(let i=5;i<28;i+=4)t.hline(2,i,28,"#4c5766"),t.hline(2,i+1,28,"#768394");t.rect(2,15,28,2,"#5b6778"),t.rect(15,2,2,28,"#5b6778");for(let[i,n]of[[2,2],[28,2],[2,28],[28,28]])t.rect(i,n,2,2,"#98a6b8")}function Xc(a,e,t){let i=Ie(a),n=(e&1)!==0,r=(e&2)!==0,o=(e&4)!==0,s=(e&8)!==0;if(!t){i.rect(0,0,32,32,"#7e8b9b");let L=n?0:4,y=r?32:24,w=s?0:4,_=o?32:28;if(i.rect(w,L,_-w,y-L,"#7e8b9b"),_-w>=12&&y-L>=12&&(i.box(w+3,L+3,_-w-6,y-L-6,"#6d7a8a"),i.hline(w+4,L+4,_-w-8,"#8c99aa")),i.hline(w,12,_-w,"#738090"),i.vline(16,L,y-L,"#738090"),s||(i.rect(0,0,2,32,"#242b36"),i.rect(2,n?0:2,2,r?32-(n?0:2):28-(n?0:2),"#98a6b8")),o||(i.rect(30,0,2,32,"#242b36"),i.rect(28,n?0:2,2,r?32-(n?0:2):28-(n?0:2),"#546070")),n||(i.rect(0,0,32,2,"#242b36"),i.rect(s?0:2,2,(o?32:30)-(s?0:2),2,"#a4b3c4"),i.hline(s?0:3,4,(o?32:29)-(s?0:3),"#8b98a8")),!r){let M=s?0:2,C=(o?32:30)-M;i.hline(M,23,C,"#627082"),i.rect(M,24,C,6,"#546070");for(let E=6;E<=26;E+=6)E>M+1&&E<M+C-2&&(i.vline(E,24,6,"#465160"),i.vline(E+1,24,6,"#5e6b7c"));i.rect(0,30,32,2,"#242b36"),s||i.rect(0,24,2,8,"#242b36"),o||i.rect(30,24,2,8,"#242b36")}!n&&!s&&(i.px(5,5,"#4a5564"),i.px(6,6,"#9aa8ba")),!n&&!o&&(i.px(26,5,"#4a5564"),i.px(25,6,"#9aa8ba")),!r&&!s&&(i.px(5,20,"#4a5564"),i.px(6,21,"#9aa8ba")),!r&&!o&&(i.px(26,20,"#4a5564"),i.px(25,21,"#9aa8ba"));return}i.rect(0,0,32,32,"#8e99a8");let c=n?0:4,l=r?32:24,d=s?0:4,h=o?32:28,f=Math.max(4,d+2),v=Math.max(4,c+1),x=Math.min(28,h-2),k=Math.min(24,l-2),P=x-f,g=k-v;if(P>=8&&g>=8){i.rect(f,v,P,g,"#626d7d"),i.box(f,v,P,g,"#333c4a");let L=Math.max(P,g)-2;for(let _=0;_<L;_++){let M=f+1+Math.floor(_*(P-3)/Math.max(1,L-1)),C=v+1+Math.floor(_*(g-3)/Math.max(1,L-1)),E=k-2-Math.floor(_*(g-3)/Math.max(1,L-1));i.rect(M,C,2,2,"#394352"),i.px(M,C,"#9aa6b5"),i.rect(M,E,2,2,"#394352"),i.px(M,E,"#9aa6b5")}let y=Math.floor((f+x)/2)-2,w=Math.floor((v+k)/2)-2;i.rect(y,w,4,4,"#7a8696"),i.box(y,w,4,4,"#2f3745"),i.px(y+1,w+1,"#b4c0cf")}if(n&&(i.rect(13,0,6,v+1,"#6f7b8c"),i.vline(13,0,v+1,"#333c4a"),i.vline(18,0,v+1,"#333c4a"),i.vline(14,0,v,"#a6b3c2")),r&&(i.rect(13,k-1,6,33-k,"#6f7b8c"),i.vline(13,k-1,33-k,"#333c4a"),i.vline(18,k-1,33-k,"#333c4a"),i.vline(14,k,32-k,"#a6b3c2")),s&&(i.rect(0,11,f+1,6,"#6f7b8c"),i.hline(0,11,f+1,"#333c4a"),i.hline(0,16,f+1,"#333c4a"),i.hline(0,12,f,"#a6b3c2")),o&&(i.rect(x-1,11,33-x,6,"#6f7b8c"),i.hline(x-1,11,33-x,"#333c4a"),i.hline(x-1,16,33-x,"#333c4a"),i.hline(x,12,32-x,"#a6b3c2")),s||(i.rect(0,0,2,32,"#1c222b"),i.rect(2,n?0:2,2,r?32-(n?0:2):28-(n?0:2),"#aebacc"),i.vline(4,n?0:4,(r?32:24)-(n?0:4),"#465060")),o||(i.rect(30,0,2,32,"#1c222b"),i.rect(28,n?0:2,2,r?32-(n?0:2):28-(n?0:2),"#586475"),i.vline(27,n?0:4,(r?32:24)-(n?0:4),"#38414f")),n||(i.rect(0,0,32,2,"#1c222b"),i.rect(s?0:2,2,(o?32:30)-(s?0:2),2,"#b8c4d4"),i.hline(s?0:4,4,(o?32:28)-(s?0:4),"#465060")),!r){let L=s?0:2,y=(o?32:30)-L;i.hline(L,23,y,"#333c4a"),i.rect(L,24,y,6,"#495364"),i.hline(L,24,y,"#6b788a");for(let w=8;w<=24;w+=8)w>L+1&&w<L+y-2&&(i.vline(w,24,6,"#28303b"),i.vline(w+1,24,6,"#657285"));i.rect(0,30,32,2,"#1c222b"),s||i.rect(0,24,2,8,"#1c222b"),o||i.rect(30,24,2,8,"#1c222b")}let T=[[3,3],[27,3],[3,21],[27,21]];for(let[L,y]of T)i.rect(L,y,2,2,"#28303d"),i.px(L,y,"#c6d2e0")}function mo(a){let e=Ie(a);e.box(1,1,30,30,"#2f3844"),e.box(2,2,28,28,"#7c8896");for(let t=7;t<=25;t+=6)e.vline(t,2,28,"#333d4a"),e.vline(t+1,2,28,"#8a96a6"),e.hline(2,t,28,"#333d4a"),e.hline(2,t+1,28,"#8a96a6");for(let t=7;t<=25;t+=6)for(let i=7;i<=25;i+=6)e.px(i+1,t+1,"#bcc8d6")}function Yc(a){let e=Ie(a);e.rect(0,14,32,4,"#38424f"),e.hline(0,15,32,"#7e8c9e"),e.hline(0,17,32,"#242a33"),e.rect(14,0,4,32,"#38424f"),e.vline(15,0,32,"#7e8c9e"),e.vline(17,0,32,"#242a33");for(let t=3;t<14;t++)e.px(t,t,"#5c6878"),e.px(31-t,t,"#5c6878"),e.px(t,31-t,"#5c6878"),e.px(31-t,31-t,"#5c6878");e.rect(13,13,6,6,"#4d5866"),e.box(13,13,6,6,"#242a33"),e.px(15,15,"#a4b2c4")}function Ea(a,e,t=!1){t&&mo(a);let i=Ie(a),n=e?"rgba(110, 210, 245, 0.52)":"rgba(130, 224, 252, 0.44)";i.rect(2,2,28,28,n),i.box(3,3,26,26,"rgba(165, 238, 255, 0.55)");for(let r=0;r<9;r++)i.px(6+r,14-r,"rgba(245, 253, 255, 0.78)"),i.px(7+r,14-r,"rgba(245, 253, 255, 0.42)");for(let r=0;r<6;r++)i.px(16+r,24-r,"rgba(235, 250, 255, 0.62)");for(let r=0;r<4;r++)i.px(11+r,20-r,"rgba(255, 255, 255, 0.48)");if(e){i.box(0,0,32,32,"#242c38"),i.box(1,1,30,30,"#68778a"),i.hline(1,1,30,"#97a6b8"),i.vline(1,1,30,"#8c9bad"),i.box(2,2,28,28,"#364150");for(let[r,o]of[[1,1],[27,1],[1,27],[27,27]])i.rect(r,o,4,4,"#586678"),i.box(r,o,4,4,"#242c38"),i.px(r+1,o+1,"#aebcc9")}else i.box(0,0,32,32,"#354556"),i.box(1,1,30,30,"#8ad6f2")}var eo={airlock:{panel:"#7a8796",panelHi:"#9aa7b8",panelLo:"#566170",stripe:"#495463",led:"#3de678"},airlock_command:{panel:"#2d64b8",panelHi:"#4884de",panelLo:"#1e4582",stripe:"#e0b84c",led:"#3de678"},airlock_engineering:{panel:"#d49b28",panelHi:"#edb947",panelLo:"#966b14",stripe:"#2d333d",led:"#3de678"},airlock_medical:{panel:"#dce6ee",panelHi:"#f2f7fa",panelLo:"#b2c2d0",stripe:"#2ca6a4",led:"#3de678",medicalCross:!0},airlock_security:{panel:"#b83238",panelHi:"#da4d54",panelLo:"#7d1d22",stripe:"#2d333d",led:"#ffaa33"},airlock_external:{panel:"#3f4754",panelHi:"#5c6676",panelLo:"#2a303a",stripe:"#e6b32e",led:"#ff5c5c",hazard:!0}};function Gc(a,e,t){let i=e.endsWith("_glass"),n=i?e.slice(0,-6):e,r=eo[n]??eo.airlock,s=Ie(a,t===4||t===8?4:1);if(s.rect(0,0,32,32,"#222933"),s.rect(1,1,30,30,"#4b5564"),s.rect(1,1,4,30,"#626e7f"),s.vline(1,1,30,"#8391a3"),s.rect(27,1,4,30,"#4d5866"),s.vline(30,1,30,"#2f3742"),s.rect(5,1,22,3,"#363f4c"),s.rect(5,28,22,3,"#363f4c"),s.rect(5,4,10,24,r.panel),s.rect(17,4,10,24,r.panel),s.hline(5,4,10,r.panelHi),s.vline(5,4,24,r.panelHi),s.hline(17,4,10,r.panelHi),s.vline(17,4,24,r.panelHi),s.hline(5,27,10,r.panelLo),s.vline(14,4,24,r.panelLo),s.hline(17,27,10,r.panelLo),s.vline(26,4,24,r.panelLo),r.hazard)for(let c=5;c<=8;c++)for(let l=6;l<=25;l++){if(l===15||l===16)continue;let d=l+c>>2&1;s.px(l,c,d===0?"#e6b32e":"#1e232b"),s.px(l,31-c,d===0?"#e6b32e":"#1e232b")}else s.rect(6,6,8,3,r.stripe),s.rect(18,6,8,3,r.stripe),s.rect(6,23,8,3,r.stripe),s.rect(18,23,8,3,r.stripe);i?(s.rect(7,10,6,12,"rgba(110, 212, 245, 0.72)"),s.rect(19,10,6,12,"rgba(110, 212, 245, 0.72)"),s.box(6,9,8,14,"#2b3542"),s.box(18,9,8,14,"#2b3542"),s.px(8,12,"#e8faff"),s.px(9,11,"#e8faff"),s.px(20,12,"#e8faff"),s.px(21,11,"#e8faff")):r.medicalCross?(s.rect(11,14,10,4,"#2ca6a4"),s.rect(14,11,4,10,"#2ca6a4")):(s.box(7,11,6,10,r.panelLo),s.box(19,11,6,10,r.panelLo)),s.rect(15,3,2,26,"#1a2029"),s.rect(15,13,2,6,r.led),s.px(15,14,"#d6ffe4"),s.rect(2,14,2,4,r.led),s.rect(28,14,2,4,r.led)}function qc(a,e){let i=Ie(a,e===4||e===8?4:1);i.box(0,0,32,32,"#24191b"),i.rect(1,1,30,5,"#b83832"),i.rect(1,26,30,5,"#b83832"),i.rect(1,1,4,30,"#992c27"),i.rect(27,1,4,30,"#992c27"),i.rect(5,6,22,4,"#5d6672"),i.rect(5,22,22,4,"#5d6672"),i.hline(5,6,22,"#e6b32e"),i.hline(5,25,22,"#e6b32e"),i.rect(2,14,2,4,"#ff6b35"),i.rect(28,14,2,4,"#ff6b35")}var to={computer:{bg:"#10323c",fg:"#46d8d0",hi:"#a8fff8",led:"#3de678"},computer_comms:{bg:"#0e2f56",fg:"#48c9ff",hi:"#b8f0ff",led:"#48c9ff"},computer_crew:{bg:"#0d3824",fg:"#3df288",hi:"#b5ffd4",led:"#3df288"},computer_sec:{bg:"#42141a",fg:"#ff5c66",hi:"#ffb8bd",led:"#ff5c66"},computer_eng:{bg:"#3b290c",fg:"#ffc845",hi:"#fff0b3",led:"#ffc845"}};function Kc(a,e,t){let i=Ie(a),n=Xt(t),r=to[e]??to.computer;if(i.rect(4,26,24,4,"rgba(8, 12, 20, 0.42)"),n===2){i.rect(4,3,24,25,"#1d232c"),i.rect(5,4,22,5,"#8390a1"),i.hline(5,4,22,"#a3b0c2"),i.rect(5,9,22,12,"#39424f"),i.rect(6,10,20,10,"#19202a"),i.rect(7,11,18,8,r.bg),e==="computer_crew"?(i.hline(8,15,3,r.fg),i.px(11,14,r.hi),i.px(12,12,r.hi),i.px(13,16,r.fg),i.px(14,15,r.fg),i.hline(15,15,4,r.fg),i.px(19,13,r.hi),i.px(20,16,r.fg),i.hline(21,15,3,r.fg),i.hline(8,12,4,"#24a85a"),i.hline(8,17,10,"#24a85a")):e==="computer_comms"?(i.hline(8,12,16,r.hi),i.hline(8,14,11,r.fg),i.hline(8,16,14,r.fg),i.rect(21,14,3,4,r.hi)):(i.hline(8,12,12,r.hi),i.hline(8,14,15,r.fg),i.hline(8,16,9,r.fg),i.hline(8,18,13,r.fg)),i.rect(5,21,22,6,"#677485"),i.hline(5,21,22,"#8794a6");for(let o=7;o<=21;o+=2)i.px(o,23,"#2b333f"),i.px(o,25,"#2b333f");i.px(24,23,r.led),i.px(24,25,"#ff5c5c")}else if(n===1){i.rect(4,3,24,25,"#1d232c"),i.rect(5,4,22,3,r.fg),i.rect(5,7,22,20,"#6c7888"),i.hline(5,7,22,"#92a0b2"),i.rect(7,10,18,13,"#546070");for(let o=12;o<=20;o+=2)i.hline(9,o,14,"#2b333f");i.rect(5,24,22,3,"#495463")}else if(n===4){i.rect(4,4,24,24,"#1d232c"),i.rect(5,5,13,22,"#738091"),i.hline(5,5,13,"#99a7b8"),i.vline(5,5,22,"#8c99ab");for(let o=9;o<=21;o+=3)i.hline(7,o,7,"#4b5666");i.rect(18,7,5,18,"#252d38"),i.rect(19,9,4,14,r.bg),i.vline(20,10,12,r.fg),i.vline(21,11,8,r.hi),i.rect(23,8,4,16,"#667384");for(let o=10;o<=21;o+=2)i.px(25,o,"#2b333f");i.px(25,23,r.led)}else{i.rect(4,4,24,24,"#1d232c"),i.rect(14,5,13,22,"#738091"),i.hline(14,5,13,"#99a7b8");for(let o=9;o<=21;o+=3)i.hline(18,o,7,"#4b5666");i.rect(9,7,5,18,"#252d38"),i.rect(9,9,4,14,r.bg),i.vline(11,10,12,r.fg),i.vline(10,11,8,r.hi),i.rect(5,8,4,16,"#667384");for(let o=10;o<=21;o+=2)i.px(6,o,"#2b333f");i.px(6,23,r.led)}}function Jc(a,e,t){let i=Ie(a),n=Xt(t),r=e?"#35537a":"#515f70",o=e?"#4b71a3":"#6c7c91",s=e?"#233956":"#3a4554",c=e?"#2a313c":"#8896a8",l="#1a2029";i.rect(8,24,16,4,"rgba(8, 12, 20, 0.38)"),e?(i.rect(8,22,3,3,"#272e38"),i.rect(21,22,3,3,"#272e38"),i.rect(14,24,4,3,"#272e38"),i.rect(10,21,12,2,"#4b5563")):(i.rect(9,21,2,6,"#626e7e"),i.rect(21,21,2,6,"#626e7e"),i.px(9,26,l),i.px(21,26,l)),i.rect(8,11,16,12,l),i.rect(9,12,14,10,r),i.hline(9,12,14,o),i.hline(9,21,14,s),e&&(n===1||n===2?(i.rect(6,12,3,10,l),i.rect(7,13,1,8,"#4b5769"),i.rect(23,12,3,10,l),i.rect(24,13,1,8,"#4b5769")):(i.rect(10,9,12,3,l),i.rect(11,10,10,1,"#4b5769"),i.rect(10,21,12,3,l),i.rect(11,22,10,1,"#4b5769"))),n===1?(i.rect(8,18,16,6,l),i.rect(9,19,14,4,s),i.hline(9,19,14,o),i.hline(10,22,12,c)):n===2?(i.rect(8,5,16,8,l),i.rect(9,6,14,6,r),i.hline(9,6,14,o),i.hline(9,11,14,s),e&&i.rect(12,4,8,3,o)):n===4?(i.rect(6,7,6,16,l),i.rect(7,8,4,14,r),i.vline(7,8,14,o),i.vline(10,8,14,s)):(i.rect(20,7,6,16,l),i.rect(21,8,4,14,r),i.vline(21,8,14,o),i.vline(24,8,14,s))}function Qc(a,e){let t=Ie(a),i=(e&1)!==0,n=(e&2)!==0,r=(e&4)!==0,o=(e&8)!==0,s=o?0:2,c=r?32:30,l=i?0:3,d=n?32:25;n||(t.rect(s+1,28,c-s-2,3,"rgba(8, 12, 20, 0.36)"),o||(t.rect(s+1,25,3,5,"#242c36"),t.vline(s+2,25,4,"#6f7d8f")),r||(t.rect(c-4,25,3,5,"#242c36"),t.vline(c-3,25,4,"#6f7d8f"))),t.rect(s,l,c-s,d-l,"#99a7b7"),t.hline(s+3,Math.min(d-4,l+5),Math.max(0,c-s-6),"#a6b4c4"),t.hline(s+4,Math.min(d-3,l+11),Math.max(0,c-s-9),"#8f9dad"),i||(t.hline(s,l,c-s,"#242c36"),t.hline(o?0:s+1,l+1,(r?32:c-1)-(o?0:s+1),"#c4d0de")),o||(t.vline(s,l,d-l,"#242c36"),t.vline(s+1,i?0:l+1,(n?32:d-1)-(i?0:l+1),"#b5c2d1")),r||(t.vline(c-1,l,d-l,"#242c36"),t.vline(c-2,i?0:l+1,(n?32:d-1)-(i?0:l+1),"#758394")),n||(t.hline(s+(o?0:1),d-3,c-s-(o?0:1)-(r?0:1),"#728091"),t.rect(s,d-2,c-s,2,"#596575"),t.hline(s,d,c-s,"#242c36"),o||t.vline(s,d-2,3,"#242c36"),r||t.vline(c-1,d-2,3,"#242c36"))}function ed(a,e){let t=Ie(a,Xt(e));t.rect(6,2,20,8,"rgba(255, 244, 184, 0.22)"),t.rect(8,3,16,5,"rgba(255, 248, 204, 0.34)"),t.rect(7,0,18,5,"#252c36"),t.rect(8,0,3,4,"#677586"),t.rect(21,0,3,4,"#677586"),t.rect(10,1,12,3,"#fff4b8"),t.hline(11,2,10,"#ffffff")}function td(a,e){let t=Ie(a,Xt(e));t.rect(7,1,18,14,"#1d232c"),t.rect(8,2,16,12,"#808d9e"),t.hline(8,2,16,"#a6b3c4"),t.hline(8,13,16,"#576373"),t.rect(10,4,12,5,"#1d2733"),t.rect(11,5,2,2,"#3de678"),t.rect(15,5,2,2,"#4ab8ff"),t.rect(19,5,2,2,"#ffd24a"),t.rect(10,10,8,2,"#394452"),t.rect(19,10,3,2,"#3de678")}function id(a,e){let t=Ie(a,Xt(e));t.rect(9,1,14,11,"#1d232c"),t.rect(10,2,12,9,"#9aa8b8"),t.rect(11,4,10,4,"#153242"),t.hline(12,5,8,"#4cc9f0"),t.px(12,9,"#3de678"),t.px(15,9,"#4cc9f0")}function nd(a,e){let t=Ie(a,Xt(e));t.rect(10,1,12,11,"#261518"),t.rect(11,2,10,9,"#c4353c"),t.rect(13,4,6,5,"#e6eef5"),t.hline(14,6,4,"#c4353c"),t.px(18,3,"#ffd24a")}function rd(a,e){let t=Ie(a),i="#7b8899",n="#9aa7b8",r="#556170",o="#475261",s="#3de678";e==="closet_medical"?(i="#dce6ee",n="#f2f7fa",r="#adbcc9",o="#2ca6a4"):e==="closet_command"?(i="#2f5da8",n="#487ed1",r="#1f3f75",o="#e0b84c"):e==="closet_engineering"?(i="#c99224",n="#e8b446",r="#8c6211",o="#2f3540"):e==="closet_security"&&(i="#ad3036",n="#d44a50",r="#731c20",o="#2d333d",s="#ffaa33"),t.rect(5,27,22,3,"rgba(8, 12, 20, 0.42)"),t.rect(6,3,20,26,"#1b212a"),t.rect(7,4,18,24,i),t.hline(7,4,18,n),t.vline(7,4,24,n),t.hline(7,27,18,r),t.vline(24,4,24,r),t.hline(10,7,12,r),t.hline(10,9,12,r),t.hline(10,11,12,r),t.rect(7,14,18,3,o),t.vline(21,5,22,r),t.rect(19,18,2,5,"#dce6f2"),t.px(19,18,"#ffffff"),t.rect(10,19,2,2,s)}function ad(a){let e=Ie(a);e.rect(4,26,24,3,"rgba(8, 12, 20, 0.42)"),e.rect(4,6,24,22,"#1c222b"),e.rect(5,7,22,20,"#6d7a8a"),e.hline(5,7,22,"#92a0b2"),e.rect(7,10,18,14,"#546070"),e.hline(7,14,18,"#3e4856"),e.hline(7,19,18,"#3e4856"),e.rect(13,12,6,3,"#d9a226")}function sd(a){let e=Ie(a);e.rect(4,27,24,3,"rgba(8, 12, 20, 0.42)"),e.rect(5,2,22,27,"#1a2029"),e.rect(6,3,20,25,"#3b5678"),e.hline(6,3,20,"#5e82ad"),e.rect(8,5,16,3,"#4cc9f0"),e.hline(9,6,14,"#d4f7ff"),e.rect(7,9,13,12,"#152536"),e.box(7,9,13,12,"#24364a");let t=[["#ff5c66","#ffd24a","#4cc9f0","#3de678"],["#4cc9f0","#ff9442","#e8eef5","#ff5c66"],["#3de678","#ffd24a","#a66cff","#4cc9f0"]];for(let i=0;i<3;i++){let n=10+i*4;e.hline(8,n+2,11,"#4e6278");for(let r=0;r<4;r++)e.rect(8+r*3,n,2,2,t[i][r])}e.rect(21,9,4,12,"#263447"),e.px(22,11,"#3de678"),e.px(22,13,"#ffd24a"),e.rect(22,16,2,3,"#8a99ad"),e.rect(8,23,12,4,"#1c2430"),e.hline(9,24,10,"#4e5d70")}function od(a){let e=Ie(a);e.rect(5,27,22,3,"rgba(8, 12, 20, 0.36)"),e.rect(5,3,22,25,"#1e252e"),e.rect(6,4,20,23,"#8a96a6"),e.hline(6,4,20,"#aebbc9"),e.rect(7,6,18,20,"#e6eef5"),e.rect(9,7,14,5,"#ffffff"),e.hline(9,11,14,"#c0cedb"),e.box(8,6,16,6,"#c8d5e2"),e.rect(7,13,18,13,"#2f7e9c"),e.hline(7,13,18,"#d4e2ec"),e.hline(7,14,18,"#47a3c4"),e.hline(7,24,18,"#215c73"),e.vline(24,14,12,"#215c73"),e.rect(6,25,20,2,"#6c7888")}function ld(a){let e=Ie(a);e.rect(3,27,26,3,"rgba(8, 12, 20, 0.44)"),e.rect(3,3,26,25,"#1a2029"),e.rect(4,4,24,23,"#546070"),e.hline(4,4,24,"#7a8899");for(let t=6;t<=14;t+=3)e.rect(t,7,2,16,"#c97a2b"),e.vline(t,7,16,"#eb9d49");e.rect(18,7,8,16,"#1a222c"),e.rect(20,9,4,3,"#3de678"),e.rect(20,13,4,3,"#ffd24a"),e.rect(20,17,4,3,"#ff9442"),e.rect(6,24,20,2,"#d9a226")}function cd(a,e){let t=Ie(a,Xt(e));t.rect(9,10,14,14,"#1c222b"),t.rect(10,11,12,12,"#6a7686"),t.rect(12,13,8,8,"#c97a2b"),t.rect(14,15,4,4,"#f2c94c"),t.rect(14,4,4,7,"#8a96a6")}function io(a,e){let t=Ie(a),i=e?"#ef476f":"#4cc9f0",n=e?"#8c1d38":"#1d6e8a";t.rect(7,7,18,18,"#1e252e"),t.rect(8,8,16,16,"#788596"),t.box(8,8,16,16,i),t.rect(10,10,12,12,"#242c38");for(let r=11;r<=20;r+=3)t.hline(11,r,10,"#5e6b7c"),t.hline(11,r+1,10,n);t.px(9,9,"#e8f8ff")}function dd(a){let e=Ie(a);e.rect(5,26,22,3,"rgba(8, 12, 20, 0.4)"),e.rect(6,5,20,22,"#1c222b"),e.rect(7,6,18,20,"#687a8c"),e.hline(7,6,18,"#8da2b8"),e.rect(9,9,14,7,"#1e2630"),e.hline(10,10,12,"#3a4859"),e.rect(10,19,12,4,"#d9a226"),e.hline(11,21,10,"#242930"),e.rect(20,7,2,2,"#3de678")}function ud(a,e,t){let i=Ie(a),n=e.split("-").map(d=>Number(d.trim())).filter(d=>Number.isInteger(d)&&d>=0&&d<=10),r=n.length>0?n:[4,8],o="#1b2029",s=po(t,.68),c=ho(t,.45),l=(d,h)=>{let f=Math.floor(d/2),v=15-f;i.rect(v,v,d,d,h);for(let x=0;x<r.length;x++){let k=r[x];if(k===0)i.rect(v-1,v-1,d+2,d+2,h);else if(k===1)i.rect(v,0,d,15+f+1,h);else if(k===2)i.rect(v,v,d,32-v,h);else if(k===4)i.rect(v,v,32-v,d,h);else if(k===8)i.rect(0,v,15+f+1,d,h);else{let P=k&4?1:-1,g=k&2?1:-1;for(let T=0;T<=16;T++)i.rect(15+P*T-f,15+g*T-f,d,d,h)}}};l(5,o),l(3,s),l(2,t),l(1,c)}function pd(a){if(a.startsWith("#"))return a;switch(a){case"supply":return"#4cc9f0";case"scrubbers":return"#ef476f";case"orange":return"#f59e0b";case"yellow":return"#f2c94c";case"cyan":return"#38d9e8";case"blue":return"#4a9eff";case"red":return"#e85454";case"green":return"#4ad982";case"purple":return"#a66cff";default:return"#74b88a"}}function hd(a,e){return a==="manifold4w"?15:a==="manifold"?15&~Xt(e):e===5||e===6||e===9||e===10?e:e===4||e===8?12:3}function fd(a,e,t,i,n){let r=Ie(a),o=pd(e),s="#18202b",c=po(o,.58),l=ho(o,.48),h=(Math.max(1,Math.min(5,i))-3)*6,f=15+h,v=15+h,x=hd(t,n),k=(x&1)!==0,P=(x&2)!==0,g=(x&4)!==0,T=(x&8)!==0,L=(y,w,_=0)=>{let M=f-Math.floor(y/2)+_,C=v-Math.floor(y/2)+_;r.rect(M,C,y,y,w),k&&r.rect(M,0,y,C+y,w),P&&r.rect(M,C,y,32-C,w),T&&r.rect(0,C,M+y,y,w),g&&r.rect(M,C,32-M,y,w)};L(6,s),L(4,c),L(3,o),L(1,l,0),k&&v>4&&r.rect(f-3,2,6,2,c),P&&v<27&&r.rect(f-3,28,6,2,c),T&&f>4&&r.rect(2,v-3,2,6,c),g&&f<27&&r.rect(28,v-3,2,6,c)}function md(a,e){if(a==="junction")switch(Xt(e)){case 1:return 7;case 2:return 11;case 4:return 14;case 8:return 13}return e===5||e===6||e===9||e===10?e:e===4||e===8?12:3}function bd(a,e,t){let i=Ie(a),n=md(e,t),r=(n&1)!==0,o=(n&2)!==0,s=(n&4)!==0,c=(n&8)!==0,l=(f,v,x=0)=>{let k=16-Math.floor(f/2)+x;i.rect(k,k,f,f,v),r&&i.rect(k,0,f,k+f,v),o&&i.rect(k,k,f,32-k,v),c&&i.rect(0,k,k+f,f,v),s&&i.rect(k,k,32-k,f,v)};l(9,"#22272f"),l(7,"#505863"),l(5,"#6f7885"),l(2,"#929cab",-1);let d=f=>{i.rect(11,f,10,3,"#252a33"),i.rect(12,f+1,8,1,"#9a7254"),i.px(12,f+1,"#c49c7c"),i.px(19,f+1,"#634834")},h=f=>{i.rect(f,11,3,10,"#252a33"),i.rect(f+1,12,1,8,"#9a7254"),i.px(f+1,12,"#c49c7c"),i.px(f+1,19,"#634834")};r&&d(3),o&&d(26),c&&h(3),s&&h(26),e==="trunk"&&(i.rect(10,10,12,12,"#22272f"),i.rect(11,11,10,10,"#8a664b"),i.rect(13,13,6,6,"#363e4a"),i.px(12,12,"#c49c7c"),i.px(19,12,"#c49c7c"),i.px(12,19,"#c49c7c"),i.px(19,19,"#c49c7c"))}function gd(a,e,t){let i=Ie(a),n=Xt(t),r="#7e8c9c",o="#9aa8ba",s="#566270";e==="human_command"?(r="#2c5aa0",o="#4478c9",s="#1c3b6b"):e==="human_medical"?(r="#d8e4ed",o="#f0f7fc",s="#a8b8c7"):e==="human_eng"?(r="#d49b28",o="#f0bc4d",s="#8f6514"):e==="human_sec"&&(r="#b33036",o="#d94c52",s="#751b1f");let c="#f0c4a0",l="#d4a17d",d="#4a3222",h="#694934",f="#181d26";i.rect(10,27,12,3,"rgba(8, 12, 20, 0.42)"),i.rect(11,3,10,9,f),i.rect(12,4,8,7,c),i.hline(12,10,8,l),n===2?(i.rect(12,4,8,3,d),i.hline(13,4,5,h),i.px(12,7,d),i.px(19,7,d),i.px(14,8,"#1b2430"),i.px(17,8,"#1b2430")):n===1?(i.rect(12,4,8,6,d),i.hline(13,4,6,h)):n===4?(i.rect(12,4,8,3,d),i.rect(12,6,3,4,d),i.px(18,8,"#1b2430")):(i.rect(12,4,8,3,d),i.rect(17,6,3,4,d),i.px(13,8,"#1b2430")),i.rect(10,11,12,10,f),i.rect(11,12,10,8,r),i.hline(11,12,10,o),i.vline(11,12,8,o),i.vline(20,12,8,s),i.rect(14,12,4,2,"#dbe6f2"),n===2&&i.rect(17,14,2,2,"#ffd24a"),i.rect(8,12,3,8,f),i.rect(9,13,1,5,r),i.px(9,18,c),i.rect(21,12,3,8,f),i.rect(22,13,1,5,s),i.px(22,18,c),i.rect(11,19,10,2,"#2c333f"),i.rect(15,19,2,2,"#e0b84c"),i.rect(11,21,10,5,f),i.rect(12,21,3,4,r),i.rect(17,21,3,4,s),i.vline(15,21,5,f),i.vline(16,21,5,f),i.rect(11,25,5,4,f),i.rect(12,26,3,2,"#2f3745"),i.px(12,26,"#546072"),i.rect(16,25,5,4,f),i.rect(17,26,3,2,"#2f3745"),i.px(17,26,"#546072")}function vd(a,e,t){let i=Ie(a,Xt(t));if(e==="decal_hazard"){for(let r=1;r<=5;r++)for(let o=0;o<32;o++){let s=o+r>>2&1;i.px(o,r,s===0?"rgba(230, 179, 46, 0.90)":"rgba(28, 32, 40, 0.85)")}i.hline(0,6,32,"rgba(20, 24, 30, 0.72)");return}let n="rgba(230, 179, 46, 0.85)";e==="decal_blue"?n="rgba(64, 140, 232, 0.85)":e==="decal_teal"?n="rgba(44, 178, 176, 0.85)":e==="decal_red"&&(n="rgba(218, 66, 74, 0.85)"),i.rect(0,1,32,4,n),i.hline(0,5,32,"rgba(20, 26, 36, 0.45)")}function yd(a,e){let t=Ie(a),i=e==="landmark_start",n=i?"#3df288":e==="spawner"?"#c078ff":"#4cc9f0";t.rect(4,4,24,24,"rgba(14, 24, 40, 0.74)"),t.box(4,4,24,24,n),t.rect(2,2,4,1,n),t.rect(2,2,1,4,n),t.rect(26,2,4,1,n),t.rect(29,2,1,4,n),t.rect(2,29,4,1,n),t.rect(2,26,1,4,n),t.rect(26,29,4,1,n),t.rect(29,26,1,4,n),i?(t.hline(12,10,8,"#e6fff0"),t.rect(11,11,2,4,"#e6fff0"),t.hline(12,15,8,"#e6fff0"),t.rect(19,16,2,4,"#e6fff0"),t.hline(12,20,8,"#e6fff0")):(t.hline(9,16,4,n),t.hline(19,16,4,n),t.vline(16,9,4,n),t.vline(16,19,4,n),t.rect(14,14,4,4,"#eef6ff"))}function we(a){if(typeof document>"u"||typeof document.createElement!="function")return;let e=document.createElement("canvas");e.width=32,e.height=32;let t=null;try{t=e.getContext("2d")}catch{return}if(t)return t.imageSmoothingEnabled=!1,a(t),{source:e,sx:0,sy:0,sw:32,sh:32,width:32,height:32,u0:0,v0:0,u1:1,v1:1}}function xd(a,e,t){if(a===Ot){if(e==="space"||e.startsWith("space:"))return we(n=>Hc(n,e));if(e==="floor_iron")return we(jc);if(e==="floor_dark")return we(Nc);if(e==="floor_white")return we(Fc);if(e==="floor_plating")return we(Zc);if(e==="floor_hazard")return we(Wc);if(e==="floor_engine")return we(Uc);if(e==="floor_catwalk")return we(n=>Qs(n,!1));let i=/^(r?wall)-(\d+)$/.exec(e);if(i){let n=i[1]==="rwall",r=Number(i[2])&15;return we(o=>Xc(o,r,n))}return}if(a===$e){if(e==="grille")return we(mo);if(e==="lattice")return we(Yc);if(e==="catwalk")return we(n=>Qs(n,!0));if(e==="window")return we(n=>Ea(n,!1,!1));if(e==="window_reinforced")return we(n=>Ea(n,!0,!1));if(e==="window_spawner")return we(n=>Ea(n,!0,!0));if(e==="firedoor")return we(n=>qc(n,t));if(e.startsWith("airlock"))return we(n=>Gc(n,e,t));if(e.startsWith("computer"))return we(n=>Kc(n,e,t));if(e==="chair"||e==="chair_office")return we(n=>Jc(n,e==="chair_office",t));let i=/^table-(\d+)$/.exec(e);if(i){let n=Number(i[1])&15;return we(r=>Qc(r,n))}return e==="light"?we(n=>ed(n,t)):e==="apc"?we(n=>td(n,t)):e==="airalarm"?we(n=>id(n,t)):e==="firealarm"?we(n=>nd(n,t)):e==="crate"?we(ad):e.startsWith("closet")?we(n=>rd(n,e)):e==="vending"?we(sd):e==="bed"?we(od):e==="smes"?we(ld):e==="power_terminal"?we(n=>cd(n,t)):e==="vent_pump"?we(n=>io(n,!1)):e==="vent_scrubber"?we(n=>io(n,!0)):e==="disposal_bin"?we(dd):e.startsWith("decal_")?we(n=>vd(n,e,t)):e==="landmark"||e==="landmark_start"||e==="spawner"?we(n=>yd(n,e)):void 0}if(a===$i){if(e.startsWith("cable:")){let i=e.slice(6),n=i.lastIndexOf(":"),r=n>=0?i.slice(0,n):i,o=n>=0?i.slice(n+1):"#f2c94c";return we(s=>ud(s,r,o))}if(e.startsWith("pipe:")){let i=e.split(":"),n=i[1]||"general",r=i[2]||"smart",o=Number(i[3])||2;return we(s=>fd(s,n,r,o,t))}if(e.startsWith("disposal:")){let i=e.slice(9)||"segment";return we(n=>bd(n,i,t))}return}if(a===zn)return e.startsWith("human")?we(i=>gd(i,e,t)):void 0}function wd(a,e){return a===Ot?!1:a===zn?!0:a===$i?!e.startsWith("cable:"):a===$e?e.startsWith("airlock")||e==="firedoor"||e.startsWith("computer")||e==="chair"||e==="chair_office"||e==="light"||e==="apc"||e==="airalarm"||e==="firealarm"||e==="power_terminal"||e.startsWith("decal_"):!1}function bo(a){if(!li(a.icon))return;let e=wd(a.icon,a.state)?a.dir:2,t=`${a.icon}\0${a.state}\0${e}`;if(an.has(t))return an.get(t)??void 0;let i=xd(a.icon,a.state,e);if(i){if(an.size>=1024){let n=an.keys().next().value;n!==void 0&&an.delete(n)}an.set(t,i)}return i}var kd=typeof document<"u"?document.currentScript?.services?.api:void 0,Ia=512,So=48*1024*1024,Sd=8*1024*1024,Md=2048,Da=2048,go=6,vo=16384,_r=1024,Td=25,Pd=32,Ld={black:[0,0,0],white:[255,255,255],red:[255,0,0],green:[0,128,0],blue:[0,0,255],cyan:[0,255,255],aqua:[0,255,255],yellow:[255,255,0],orange:[255,165,0],purple:[128,0,128],pink:[255,192,203],gray:[128,128,128],grey:[128,128,128],silver:[192,192,192],gold:[255,215,0],teal:[0,128,128],lime:[0,255,0],maroon:[128,0,0],navy:[0,0,128],olive:[128,128,0],fuchsia:[255,0,255],magenta:[255,0,255],brown:[165,42,42],darkred:[139,0,0],darkgreen:[0,100,0],darkblue:[0,0,139],darkgray:[169,169,169],darkgrey:[169,169,169],lightgray:[211,211,211],lightgrey:[211,211,211],lightblue:[173,216,230],lightgreen:[144,238,144],indigo:[75,0,130],violet:[238,130,238],coral:[255,127,80],crimson:[220,20,60],turquoise:[64,224,208],tan:[210,180,140],beige:[245,245,220]},yo={NORTH:1,SOUTH:2,EAST:4,WEST:8,NORTHEAST:5,SOUTHEAST:6,NORTHWEST:9,SOUTHWEST:10},Mo=new Set(_a);function ci(a){return a<0?0:a>1?1:a}function $n(a){let e=a.trim();return!e||e==="null"?null:e.length>=2&&(e.startsWith('"')&&e.endsWith('"')||e.startsWith("'")&&e.endsWith("'"))?e.slice(1,-1).replace(/\\(["'\\])/g,"$1"):e}function Pr(a){if(!a)return"";let e=$n(a)??"";return e=e.trim().replace(/\\/g,"/").replace(/^\.\//,"").replace(/^\/+/,""),!e||e.length>512||/[\0-\x1f\x7f:%?#]/.test(e)||e.split("/").some(i=>!i||i==="."||i==="..")?"":e}function Li(a){let e=a.trim();if(!e||e==="null")return;let t=Number(e);return Number.isFinite(t)?t:void 0}function Cd(a){let e=a.trim();if(!e)return;let t=e.toUpperCase();if(t in yo)return yo[t];let i=Number(e);if(Number.isInteger(i)&&Mo.has(i))return i}function _d(a){let e=a.path||"";return a.kind==="area"||e.startsWith("/area")?1:a.kind==="turf"||e.startsWith("/turf")?2:a.kind==="mob"||e.startsWith("/mob")?4:/\/(effect\/decal|effect\/turf_decal)(\/|$)/i.test(e)?2.04:/\/(disposalpipe|disposal_pipe|disposal_pipes|disposals?\/pipe)/i.test(e)?2.35:/\/(atmospherics\/pipe|atmospherics\/components|pipe|pipes)(\/|$)/i.test(e)?2.4:/\/(cable|wire|wiring)(\/|$)/i.test(e)?2.44:/\/(effect\/mapping_helpers|effect\/spawner|effect\/abstract|effect\/landmark|effect\/trigger|effect\/light_emitter)(\/|$)/i.test(e)?10:3}function xo(a,e){let t=e!==void 0&&Number.isFinite(e)?ci(e/255):1;if(a==null)return[1,1,1,t];let i=$n(String(a));if(!i)return[1,1,1,t];let n=i.trim().toLowerCase();if(!n||n==="null"||n==="none")return[1,1,1,t];if(n.startsWith("#")){let s=n.slice(1);if(s.length===3&&/^[0-9a-f]{3}$/.test(s)){let c=parseInt(s[0],16)/15,l=parseInt(s[1],16)/15,d=parseInt(s[2],16)/15;return[c,l,d,t]}if(s.length===4&&/^[0-9a-f]{4}$/.test(s)){let c=parseInt(s[0],16)/15,l=parseInt(s[1],16)/15,d=parseInt(s[2],16)/15,h=parseInt(s[3],16)/15;return[c,l,d,ci(h*t)]}if(s.length===6&&/^[0-9a-f]{6}$/.test(s)){let c=parseInt(s.slice(0,2),16)/255,l=parseInt(s.slice(2,4),16)/255,d=parseInt(s.slice(4,6),16)/255;return[c,l,d,t]}if(s.length===8&&/^[0-9a-f]{8}$/.test(s)){let c=parseInt(s.slice(0,2),16)/255,l=parseInt(s.slice(2,4),16)/255,d=parseInt(s.slice(4,6),16)/255,h=parseInt(s.slice(6,8),16)/255;return[c,l,d,ci(h*t)]}return[1,1,1,t]}let r=Ld[n];if(r)return[r[0]/255,r[1]/255,r[2]/255,t];let o=/^rgba?\(\s*([+-]?\d+(?:\.\d+)?)\s*,\s*([+-]?\d+(?:\.\d+)?)\s*,\s*([+-]?\d+(?:\.\d+)?)(?:\s*,\s*([+-]?\d+(?:\.\d+)?))?\s*\)$/.exec(n);if(o){let s=ci(Number(o[1])/255),c=ci(Number(o[2])/255),l=ci(Number(o[3])/255),d=1;if(o[4]!==void 0){let h=Number(o[4]);d=h>1?ci(h/255):ci(h)}return[s,c,l,ci(d*t)]}return[1,1,1,t]}function sn(a,e){if(!a||!e)return;let t=a.types;if(!t)return;let i=e.trim();if(!i)return;let n=t[i];if(n)return n;for(;;){let r=i.lastIndexOf("/");if(r<=0)break;i=i.slice(0,r);let o=t[i];if(o)return o}}function Ed(a){return typeof ImageBitmap<"u"&&a instanceof ImageBitmap}function ni(a){if(Ed(a))try{a.close()}catch{}else typeof HTMLImageElement<"u"&&a instanceof HTMLImageElement&&a.removeAttribute("src")}function Ra(a,e="image/png"){let t=a.includes(",")?a.slice(a.indexOf(",")+1):a,i=atob(t),n=new Uint8Array(i.length);for(let r=0;r<i.length;r++)n[r]=i.charCodeAt(r);return new Blob([n],{type:e})}async function Lr(a,e){if(e.throwIfAborted(),typeof createImageBitmap=="function"){let n=await createImageBitmap(a);return e.aborted&&(n.close(),e.throwIfAborted()),n}let t=URL.createObjectURL(a),i=new Image;try{return i.src=t,await i.decode(),e.throwIfAborted(),i}finally{URL.revokeObjectURL(t)}}function Cr(a){return typeof HTMLImageElement<"u"&&a instanceof HTMLImageElement?{w:a.naturalWidth||a.width,h:a.naturalHeight||a.height}:{w:a.width,h:a.height}}function Ad(a,e){if(a===1)return 0;if(a===4){let t=Xs.indexOf(e);return t>=0?t:e&2?0:e&1?1:e&4?2:e&8?3:0}if(a===8){let t=_a.indexOf(e);return t>=0?t:0}return 0}function wo(a){if(!a||!Array.isArray(a.states))return!1;let{width:e,height:t,cols:i,rows:n,sheet_width:r,sheet_height:o}=a;return!(![e,t,i,n,r,o].every(s=>Number.isSafeInteger(s)&&s>0)||e>_r||t>_r||r>vo||o>vo||r*o>So||i*e>r||n*t>o)}function ko(a){let e=new Map,t=[],i=new Set;for(let n of a){i.has(n.name)||(i.add(n.name),t.push(n.name));let r=e.get(n.name);(!r||r.movement&&!n.movement)&&e.set(n.name,n)}return{map:e,names:t}}var Er=class{constructor(e,t){this._onInvalidate=e;this.apiClient=t??kd}_onInvalidate;index;controller=new AbortController;apiClient;spritesCached=0;gagsCached=0;sheetPixels=0;gagsPixels=0;lastSheet;sheets=new Map;failedSheets=new Set;queuedSheets=new Set;viewportKey="";evictedSheets=new Set;evictedGags=new Set;sheetQueue=[];activeSheetLoads=0;bundleEndpointUnsupported=!1;gagsCache=new Map;gagsQueued=new Map;gagsInFlight=new Set;gagsFlushTimer;spriteResolveUnsupported=!1;watchers=new Set;evictionListeners=new Set;notifyScheduled=!1;setIndex(e){this.index=e,this.evictedSheets.clear(),this.evictedGags.clear(),this.scheduleNotify()}beginViewport(e){this.viewportKey!==e&&(this.viewportKey=e,this.evictedSheets.clear(),this.evictedGags.clear())}getIndex(){return this.index}resolveVisual(e){let t=sn(this.index,e.path),i=Pr(t?.icon),n=t?.icon_state??"",r=t?.icon_state!==void 0&&t?.icon_state!==null,o=t?.dir&&Mo.has(t.dir)?t.dir:2,s=t?.color,c=t?.alpha,l=t?.layer??_d(e),d=t?.plane??0,h=t?.pixel_x??0,f=t?.pixel_y??0,v=t?.pixel_w??0,x=t?.pixel_z??0,k=t?.invisibility??0,P=t?.greyscale_config,g=t?.greyscale_colors;if(e.vars&&e.vars.length>0)for(let _ of e.vars){let M=_.key,C=_.value;switch(M){case"icon":i=Pr(C);break;case"icon_state":{n=$n(C)??"",r=!0;break}case"dir":{let E=Cd(C);E!==void 0&&(o=E);break}case"color":s=C.trim()==="null"?null:C;break;case"alpha":{let E=Li(C);E!==void 0&&(c=E);break}case"layer":{let E=Li(C);E!==void 0&&(l=E);break}case"plane":{let E=Li(C);E!==void 0&&(d=E);break}case"pixel_x":{let E=Li(C);E!==void 0&&(h=E);break}case"pixel_y":{let E=Li(C);E!==void 0&&(f=E);break}case"pixel_w":{let E=Li(C);E!==void 0&&(v=E);break}case"pixel_z":{let E=Li(C);E!==void 0&&(x=E);break}case"invisibility":{let E=Li(C);E!==void 0&&(k=E);break}case"greyscale_config":P=$n(C);break;case"greyscale_colors":g=$n(C);break;default:break}}!r&&t?.base_icon_state&&(n=t.base_icon_state);let T=P&&P.trim()&&P.trim()!=="null"?P.trim():null,L=g&&g.trim()&&g.trim()!=="null"?g.trim():null,y=Ws(s),w=!!(i&&!li(i)&&this.failedSheets.has(i));if((!i||w)&&!T){let _=fo(e);if(!_)return;_.plane=d,t?.layer!=null&&(_.layer=l),_.pixelX=h+v,_.pixelY=f+x,_.matrix=y;let M=xo(s,c);return t?.color&&!e.vars?.some(C=>C.key==="color")?_.color=M:_.color[3]=M[3],_}return{icon:i,state:n,dir:o,color:xo(s,c),matrix:y,layer:l,plane:d,pixelX:h+v,pixelY:f+x,invisibility:k,gagsConfig:T,gagsColors:L}}getSprite(e){if(this.controller.signal.aborted)return;if(li(e.icon))return bo(e);if(e.gagsConfig){let n=`${e.icon}\0${e.gagsConfig}\0${e.gagsColors??""}\0${e.state}\0${e.dir}`;if(this.gagsCache.has(n)){let r=this.gagsCache.get(n);if(r)return this.touchGagsLru(n,r),r}else this.enqueueGags({key:n,config:e.gagsConfig,colors:e.gagsColors??"",icon:e.icon,state:e.state,dir:e.dir})}let t=e.icon;if(!t)return;let i=this.sheets.get(t);if(!i){this.enqueueSheet(t);return}return i!==this.lastSheet&&(this.sheets.delete(t),this.sheets.set(t,i),this.lastSheet=i),this.extractSpriteFromSheet(i,e.state,e.dir)}hasSheetState(e,t){if(li(e))return so(e,t);let i=Pr(e);if(!i)return!1;let n=this.sheets.get(i);if(!n){this.enqueueSheet(i);return}return n.stateMap.has(t)}getTypeThumbnail(e,t=2){let r={kind:sn(this.index,e)?.kind??(e.startsWith("/turf")?"turf":e.startsWith("/area")?"area":e.startsWith("/mob")?"mob":"obj"),path:e,vars:t!==2?[{key:"dir",value:String(t)}]:[]},o=this.resolveVisual(r);if(o)return this.getSprite(o)}getSheetStates(e){if(li(e))return oo(e);let t=Pr(e);if(!t)return;let i=this.sheets.get(t);if(!i){this.enqueueSheet(t);return}return i.stateNames}getStats(){return{sheetsLoaded:this.sheets.size,spritesCached:this.spritesCached,gagsCached:this.gagsCached,pending:this.activeSheetLoads+this.sheetQueue.length+this.gagsQueued.size+this.gagsInFlight.size}}watch(e){return this.watchers.add(e),()=>{this.watchers.delete(e)}}onEvict(e){return this.evictionListeners.add(e),()=>{this.evictionListeners.delete(e)}}dispose(){this.controller.abort(),this.gagsFlushTimer!==void 0&&(clearTimeout(this.gagsFlushTimer),this.gagsFlushTimer=void 0),this.sheetQueue.length=0,this.queuedSheets.clear(),this.evictedSheets.clear(),this.evictedGags.clear(),this.failedSheets.clear(),this.gagsQueued.clear(),this.gagsInFlight.clear();for(let e of this.sheets.values())this.notifyEvict(e.image),ni(e.image);this.sheets.clear(),this.lastSheet=void 0,this.sheetPixels=this.gagsPixels=this.spritesCached=this.gagsCached=0;for(let e of this.gagsCache.values())e&&(this.notifyEvict(e.source),ni(e.source));this.gagsCache.clear(),this.watchers.clear(),this.evictionListeners.clear()}notifyEvict(e){for(let t of this.evictionListeners)try{t(e)}catch{}}scheduleNotify(){this.notifyScheduled||this.controller.signal.aborted||(this.notifyScheduled=!0,queueMicrotask(()=>{if(this.notifyScheduled=!1,!this.controller.signal.aborted){this._onInvalidate();for(let e of this.watchers)try{e()}catch{}}}))}extractSpriteFromSheet(e,t,i){let n=`${t}\0${i}`;if(e.sprites.has(n))return e.sprites.get(n)??void 0;e.sprites.size>=Md&&(e.sprites.delete(e.sprites.keys().next().value),this.spritesCached--),this.spritesCached++;let r=e.stateMap.get(t);if(!r&&t&&(r=e.stateMap.get(`${t}-0`)),!r&&t){let x=t.toLowerCase();for(let[k,P]of e.stateMap)if(k.toLowerCase()===x){r=P;break}}if(!r&&t===""&&e.meta.states.length===1&&(r=e.meta.states[0]),!r||r.frames<1){e.sprites.set(n,null);return}let o=r.dirs===8||r.dirs===4?r.dirs:1,s=Ad(o,i),c=Ys(r.first_slot,o,s,0),l=e.meta.cols*e.meta.rows;if(!Number.isSafeInteger(c)||c<0||c>=l){e.sprites.set(n,null);return}let d=Gs(c,e.meta.cols,e.meta.width,e.meta.height),h=e.meta.sheet_width,f=e.meta.sheet_height,v={source:e.image,sx:d.x,sy:d.y,sw:d.width,sh:d.height,width:e.meta.width,height:e.meta.height,u0:d.x/h,v0:d.y/f,u1:(d.x+d.width)/h,v1:(d.y+d.height)/f};return e.sprites.set(n,v),v}enqueueSheet(e){this.controller.signal.aborted||this.sheets.has(e)||this.failedSheets.has(e)||this.queuedSheets.has(e)||this.queuedSheets.size>=Ia||this.evictedSheets.size>=Ia||this.evictedSheets.has(e)||(this.queuedSheets.add(e),this.activeSheetLoads<go?this.loadSheet(e):this.sheetQueue.push(e))}async loadSheet(e){this.activeSheetLoads++;let{signal:t}=this.controller;try{let i=await this.fetchSheetMetaAndImage(e,t);if(t.throwIfAborted(),!i){this.failedSheets.add(e),this.scheduleNotify();return}this.insertSheetLru(i),this.scheduleNotify()}catch{t.aborted||(this.failedSheets.add(e),this.scheduleNotify())}finally{if(this.queuedSheets.delete(e),this.activeSheetLoads--,!t.aborted&&this.sheetQueue.length>0&&this.activeSheetLoads<go){let i=this.sheetQueue.shift();this.loadSheet(i)}}}insertSheetLru(e){this.lastSheet=e;let t=e.meta.sheet_width*e.meta.sheet_height,i=this.sheets.get(e.path);for(i&&(this.sheets.delete(e.path),this.spritesCached-=i.sprites.size,this.sheetPixels-=i.meta.sheet_width*i.meta.sheet_height,this.notifyEvict(i.image),ni(i.image));this.sheets.size>=Ia||this.sheetPixels+t>So;){let n=this.sheets.keys().next().value;if(n===void 0)break;let r=this.sheets.get(n);this.sheets.delete(n),this.evictedSheets.add(n),r&&(this.spritesCached-=r.sprites.size,this.sheetPixels-=r.meta.sheet_width*r.meta.sheet_height,this.notifyEvict(r.image),ni(r.image))}this.sheetPixels+=t,this.sheets.set(e.path,e)}async fetchSheetMetaAndImage(e,t){if(!this.bundleEndpointUnsupported)try{let l=await this.apiRequest("atelier/dmi/bundle",{query:{path:e},signal:t});t.throwIfAborted();let d=l.meta??(l.states?{path:l.path??e,width:l.width??32,height:l.height??32,sheet_width:l.sheet_width??32,sheet_height:l.sheet_height??32,cols:l.cols??1,rows:l.rows??1,states:l.states}:void 0),h=l.png_base64??l.image_base64??l.data_url;if(wo(d)&&typeof h=="string"&&h.length>0){let f=Ra(h,"image/png"),v=await Lr(f,t),x=Cr(v);if(x.w===d.sheet_width&&x.h===d.sheet_height){let{map:k,names:P}=ko(d.states);return{path:e,meta:d,image:v,stateMap:k,stateNames:P,sprites:new Map}}ni(v)}}catch(l){if(t.aborted)throw l;let d=l?.status;(d===404||d===405||d===501)&&(this.bundleEndpointUnsupported=!0)}let[i,n]=await Promise.all([this.apiRequest("atelier/dmi/meta",{query:{path:e},signal:t,wrap:"meta"}),this.fetchImageBlob(e,t)]);if(t.throwIfAborted(),!wo(i))return;let r=await Lr(n,t),o=Cr(r);if(o.w!==i.sheet_width||o.h!==i.sheet_height){ni(r);return}let{map:s,names:c}=ko(i.states);return{path:e,meta:i,image:r,stateMap:s,stateNames:c,sprites:new Map}}async apiRequest(e,t={}){if(this.apiClient)return this.apiClient.request(e,t);let i=new URLSearchParams;if(t.query)for(let[l,d]of Object.entries(t.query))d!==void 0&&i.set(l,String(d));let n=e.startsWith("/api/v1/")?e:`/api/v1/${e.replace(/^\/+/,"")}`,r=i.toString()?`${n}?${i.toString()}`:n,o=await fetch(r,{method:t.method??"GET",signal:t.signal,cache:"no-store",credentials:"same-origin",headers:{Accept:"application/json",...t.body?{"Content-Type":"application/json"}:{}},body:t.body?JSON.stringify(t.body):void 0});if(!o.ok){let l=new Error(`HTTP ${o.status}`);throw l.status=o.status,l}let s=await o.json(),c=s?.data??s;return t.wrap&&c&&typeof c=="object"&&t.wrap in c?c[t.wrap]:c}async fetchImageBlob(e,t){let i=this.apiClient?.token??"",n=this.apiClient?.bridgeToken??"",r=await fetch("/api/v1/atelier/dmi/image?path="+encodeURIComponent(e),{signal:t,cache:"no-store",redirect:"error",credentials:"same-origin",headers:{Accept:"image/png",...i?{Authorization:"Bearer "+i}:{},...n?{"X-DMRun-Token":n}:{}}});if(t.throwIfAborted(),r.status===401&&this.apiClient?.onUnauthorized(),!r.ok){let s=new Error(`HTTP ${r.status}`);throw s.status=r.status,s}let o=r.headers.get("content-type")??"";if(o&&!o.startsWith("image/png"))throw new Error("unexpected content-type for dmi/image");return r.blob()}touchGagsLru(e,t){this.gagsCache.delete(e),this.gagsCache.set(e,t)}insertGagsLru(e,t){if(this.controller.signal.aborted){t&&ni(t.source);return}t&&(t.sw>_r||t.sh>_r)&&(ni(t.source),t=null);let i=t?t.sw*t.sh:0,n=this.gagsCache.get(e);for(n&&(this.gagsCache.delete(e),this.gagsCached--,this.gagsPixels-=n.sw*n.sh,this.notifyEvict(n.source),ni(n.source));this.gagsCache.size>=Da||this.gagsPixels+i>Sd;){let r=this.gagsCache.keys().next().value;if(r===void 0)break;let o=this.gagsCache.get(r);this.gagsCache.delete(r),this.evictedGags.add(r),o&&(this.gagsCached--,this.gagsPixels-=o.sw*o.sh,this.notifyEvict(o.source),ni(o.source))}t&&this.gagsCached++,this.gagsPixels+=i,this.gagsCache.set(e,t)}enqueueGags(e){this.controller.signal.aborted||this.spriteResolveUnsupported||this.gagsCache.has(e.key)||this.gagsQueued.has(e.key)||this.gagsInFlight.has(e.key)||this.gagsQueued.size>=Da||this.evictedGags.size>=Da||this.evictedGags.has(e.key)||(this.gagsQueued.set(e.key,e),this.scheduleGags())}scheduleGags(){!this.controller.signal.aborted&&this.gagsQueued.size&&!this.gagsInFlight.size&&this.gagsFlushTimer===void 0&&(this.gagsFlushTimer=setTimeout(()=>{this.gagsFlushTimer=void 0,this.flushGagsQueue()},Td))}async flushGagsQueue(){if(this.controller.signal.aborted||this.gagsQueued.size===0)return;let e=[];for(let[i,n]of this.gagsQueued)if(e.push(n),this.gagsQueued.delete(i),this.gagsInFlight.add(i),e.length>=Pd)break;let{signal:t}=this.controller;try{let i=await this.apiRequest("atelier/sprite/resolve",{method:"POST",body:{items:e.map(s=>({id:s.key,greyscale_config:s.config,greyscale_colors:s.colors||void 0,icon:s.icon||void 0,icon_state:s.state,dir:s.dir}))},signal:t});t.throwIfAborted();let n=Array.isArray(i)?i:i.results??i.items??i.sprites??[],r=new Map;for(let s=0;s<n.length;s++){let c=n[s],l=c.id??c.key??e[s]?.key;l&&r.set(l,c)}let o=!1;await Promise.all(e.map(async s=>{let c=r.get(s.key),l=c?.png_base64??c?.image_base64??c?.data_url;if(!l){this.insertGagsLru(s.key,null);return}try{let d=Ra(l,"image/png"),h=await Lr(d,t),f=Cr(h),v=c?.width||f.w,x=c?.height||f.h,k={source:h,sx:0,sy:0,sw:f.w,sh:f.h,width:v,height:x,u0:0,v0:0,u1:1,v1:1};this.insertGagsLru(s.key,k),o=!0}catch{this.insertGagsLru(s.key,null)}})),o&&this.scheduleNotify()}catch(i){if(!t.aborted){let n=i?.status;if(n===404||n===405||n===501){this.spriteResolveUnsupported=!0,this.gagsQueued.clear();let r=!1;for(let o of e){if(t.aborted)break;if(!o.config.toLowerCase().endsWith(".json")){this.insertGagsLru(o.key,null);continue}try{let s=o.colors.match(/#[0-9a-fA-F]{3,8}/g)??[],c=await this.apiRequest("atelier/gags/render",{method:"POST",body:{config_path:o.config,icon_state:o.state||void 0,icon_path:o.icon||void 0,colors:s,dir:o.dir,frame:0},signal:t});if(c?.png_base64){let l=Ra(c.png_base64,"image/png"),d=await Lr(l,t),h=Cr(d);this.insertGagsLru(o.key,{source:d,sx:0,sy:0,sw:h.w,sh:h.h,width:c.width||h.w,height:c.height||h.h,u0:0,v0:0,u1:1,v1:1}),r=!0;continue}}catch{}this.insertGagsLru(o.key,null)}r&&this.scheduleNotify()}else for(let r of e)this.insertGagsLru(r.key,null)}}finally{for(let i of e)this.gagsInFlight.delete(i.key);this.scheduleGags()}}};var To=["area","turf","cables","pipes","disposals","decals","objects","mobs","helpers"],Id=/\/(effect\/mapping_helpers|effect\/spawner|effect\/abstract|effect\/landmark|effect\/trigger|effect\/light_emitter)(\/|$)/i,Dd=/\/(effect\/decal|effect\/turf_decal)(\/|$)/i,Rd=/\/(cable|wire|wiring)(\/|$)/i,zd=/\/(disposalpipe|disposal_pipe|disposal_pipes|disposals?\/pipe)/i,Bd=/\/(atmospherics\/pipe|atmospherics\/components|pipe|pipes)(\/|$)/i,$d=/(?:\/layer_?|[_-]l)([1-5])(?=\/|$)/i;function Oi(a={}){return{area:!0,turf:!0,cables:!0,pipes:!0,disposals:!0,decals:!0,objects:!0,mobs:!0,helpers:!1,...a}}function Vi(a={}){return{area:!1,turf:!1,cables:!1,pipes:!1,disposals:!1,decals:!1,objects:!1,mobs:!1,helpers:!1,...a}}function Hi(){return{1:!0,2:!0,3:!0,4:!0,5:!0}}function Po(){return{visible:Oi(),locked:Vi(),pipeLayers:Hi(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]}}var Od={all:{visible:Oi({helpers:!0}),locked:Vi(),pipeLayers:Hi(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]},structure:{visible:Oi({area:!1,turf:!0,cables:!1,pipes:!1,disposals:!1,decals:!1,objects:!0,mobs:!1,helpers:!1}),locked:Vi(),pipeLayers:Hi(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]},atmos:{visible:Oi({area:!1,turf:!0,cables:!1,pipes:!0,disposals:!0,decals:!1,objects:!1,mobs:!1,helpers:!1}),locked:Vi(),pipeLayers:Hi(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]},power:{visible:Oi({area:!1,turf:!0,cables:!0,pipes:!1,disposals:!1,decals:!1,objects:!1,mobs:!1,helpers:!1}),locked:Vi(),pipeLayers:Hi(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]},areas:{visible:Oi({area:!0,turf:!0,cables:!1,pipes:!1,disposals:!1,decals:!1,objects:!1,mobs:!1,helpers:!1}),locked:Vi(),pipeLayers:Hi(),areaTint:!0,areaLabels:!0,includePaths:[],excludePaths:[]},playview:{visible:Oi({area:!1,turf:!0,cables:!0,pipes:!0,disposals:!0,decals:!0,objects:!0,mobs:!0,helpers:!1}),locked:Vi(),pipeLayers:Hi(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]}};function Vd(a){return{visible:{...a.visible},locked:{...a.locked},pipeLayers:{...a.pipeLayers},areaTint:a.areaTint,areaLabels:a.areaLabels,includePaths:[...a.includePaths],excludePaths:[...a.excludePaths]}}function Lo(a,e){let t=Vd(Od[a]);return e&&(t.locked={...e.locked}),t}function Co(a,e){if(a.vars?.length)for(let t=a.vars.length-1;t>=0;t--){let i=a.vars[t];if(i.key===e){let n=Number(i.value.trim());return Number.isFinite(n)?n:void 0}}}function di(a,e){let t=a.path||"";return a.kind==="area"||t==="/area"||t.startsWith("/area/")?"area":a.kind==="turf"||t==="/turf"||t.startsWith("/turf/")?"turf":a.kind==="mob"||t==="/mob"||t.startsWith("/mob/")?"mobs":Id.test(t)?"helpers":Dd.test(t)?"decals":Rd.test(t)?"cables":zd.test(t)?"disposals":Bd.test(t)?"pipes":(Co(a,"invisibility")??e?.invisibility??0)>=100?"helpers":"objects"}function On(a,e){let t=Co(a,"piping_layer");if(t!==void 0&&Number.isInteger(t)&&t>=1&&t<=5)return t;let i=e?.piping_layer;if(typeof i=="number"&&Number.isInteger(i)&&i>=1&&i<=5)return i;let n=$d.exec(a.path||"");if(n){let r=Number(n[1]);if(r>=1&&r<=5)return r}}function mt(a,e,t){let i=di(a,t);if(!e.visible[i])return!1;if(i==="pipes"){let o=On(a,t);if(o!==void 0&&o>=1&&o<=5&&e.pipeLayers[o]===!1)return!1}let n=e.includePaths&&e.includePaths.length>0,r=e.excludePaths&&e.excludePaths.length>0;if(n||r){let o=(a.path||"").toLowerCase();if(n){let s=!1,c=!1;for(let l of e.includePaths){let d=l.trim().toLowerCase();if(d&&(s=!0,o.includes(d))){c=!0;break}}if(s&&!c)return!1}if(r)for(let s of e.excludePaths){let c=s.trim().toLowerCase();if(c&&o.includes(c))return!1}}return!0}function dt(a,e,t){let i=di(a,t);return!!e.locked[i]}function _o(a){let e=2166136261;for(let t=0;t<a.length;t++)e=Math.imul(e^a.charCodeAt(t),16777619);return(e>>>0)%360}function Vn(a,e=.35){return`hsla(${_o(a)}, 78%, 55%, ${e})`}function on(a,e=.35){let t=_o(a)/60,i=.78,n=.55,r=(1-Math.abs(2*n-1))*i,o=r*(1-Math.abs(t%2-1)),s=n-r/2,c=0,l=0,d=0;return t<1?(c=r,l=o):t<2?(c=o,l=r):t<3?(l=r,d=o):t<4?(l=o,d=r):t<5?(c=o,d=r):(c=r,d=o),[c+s,l+s,d+s,e]}function Ar(a,e=""){let t=e.toLowerCase();switch(a){case"turf":return t.includes("space")||t.includes("openspace")||t.includes("open_space")?[.05,.08,.14,.35]:t.includes("wall")?[.36,.42,.52,1]:t.includes("plating")?[.28,.32,.38,1]:t.includes("floor")||t.includes("carpet")?[.46,.5,.56,1]:t.includes("lava")?[.85,.32,.12,1]:t.includes("water")||t.includes("chasm")?[.14,.3,.52,1]:[.3,.35,.42,1];case"cables":return[.98,.75,.25,.85];case"pipes":return[.25,.82,.96,.85];case"disposals":return[.68,.52,.38,.85];case"decals":return[.55,.62,.7,.45];case"mobs":return[.42,.92,.58,.92];case"helpers":return[.86,.45,.96,.68];case"area":return on(e,.28);default:return t.includes("window")||t.includes("grille")?[.42,.76,.94,.78]:t.includes("door")||t.includes("airlock")?[.74,.66,.44,.92]:t.includes("table")||t.includes("rack")||t.includes("chair")?[.56,.64,.72,.88]:t.includes("machinery")||t.includes("computer")?[.34,.68,.88,.9]:[.64,.7,.78,.82]}}function Hd(a){return a==="/area"||a.startsWith("/area/")?"area":a==="/turf"||a.startsWith("/turf/")?"turf":a==="/obj"||a.startsWith("/obj/")?"obj":a==="/mob"||a.startsWith("/mob/")?"mob":"unknown"}var jd=9,Oa=10,Nd=13,Fd=32,ji=34,Zd=39,za=40,Ba=41,Hn=42,Eo=44,Ci=47,Wd=59,Ao=61,Ud=92,jn=123,$a=125;function Io(a){return a===Fd||a===jd||a===Oa||a===Nd||a===12||a===11}function ui(a,e){let t=a.length;for(;e<t;){let i=a.charCodeAt(e);if(Io(i)){e++;continue}if(i===Ci&&e+1<t){let n=a.charCodeAt(e+1);if(n===Ci){for(e+=2;e<t&&a.charCodeAt(e)!==Oa;)e++;continue}if(n===Hn){for(e+=2;e+1<t&&!(a.charCodeAt(e)===Hn&&a.charCodeAt(e+1)===Ci);)e++;e=Math.min(t,e+2);continue}}break}return e}function Do(a,e,t){let i=a.length,n=e+1;for(;n<i;){let r=a.charCodeAt(n);if(r===Ud){n+=2;continue}if(r===t)return n+1;n++}return i}function Xd(a,e){let t=a.length,i=[],n=e,r=n,o=0,s=0;for(;n<t;){let l=a.charCodeAt(n);if(l===jn&&n+1<t&&a.charCodeAt(n+1)===ji){for(n+=2;n+1<t&&!(a.charCodeAt(n)===ji&&a.charCodeAt(n+1)===$a);)n++;n=Math.min(t,n+2);continue}if(l===ji||l===Zd){n=Do(a,n,l);continue}if(l===Ci&&n+1<t){let d=a.charCodeAt(n+1);if(d===Ci){for(n+=2;n<t&&a.charCodeAt(n)!==Oa;)n++;continue}if(d===Hn){for(n+=2;n+1<t&&!(a.charCodeAt(n)===Hn&&a.charCodeAt(n+1)===Ci);)n++;n=Math.min(t,n+2);continue}}if(l===za){o++,n++;continue}if(l===Ba){o>0&&o--,n++;continue}if(l===jn){s++,n++;continue}if(l===$a){if(s===0&&o===0){i.push(a.slice(r,n)),n++;break}s>0&&s--,n++;continue}if(l===Wd&&o===0&&s===0){i.push(a.slice(r,n)),n++,r=n;continue}n++}let c=[];for(let l of i){let d=l.trim();if(!d)continue;let h=d.indexOf("=");if(h<0)continue;let f=d.slice(0,h).trim(),v=d.slice(h+1).trim();f&&c.push({key:f,value:v})}return{vars:c,end:n}}function Yd(a,e){let t=a.length,i=[],n=e;for(;n<t;){for(n=ui(a,n);n<t&&a.charCodeAt(n)===Eo;)n++,n=ui(a,n);if(n>=t)break;if(a.charCodeAt(n)===Ba){n++;break}let r=n;for(;n<t;){let c=a.charCodeAt(n);if(Io(c)||c===jn||c===Eo||c===Ba)break;if(c===Ci&&n+1<t){let l=a.charCodeAt(n+1);if(l===Ci||l===Hn)break}n++}let o=a.slice(r,n).trim(),s=[];if(n=ui(a,n),n<t&&a.charCodeAt(n)===jn){let c=Xd(a,n+1);s=c.vars,n=c.end}o?i.push({kind:Hd(o),path:o,vars:s}):n===r&&n++}return{stack:i,end:n}}function Gd(a){let e=a.length,t=a.charCodeAt(0)===65279?1:0,i=new Map,n=[],r=new Set,o=0,s=!1;for(;t<e&&(t=ui(a,t),!(t>=e));){let l=a.charCodeAt(t);if(l===ji){let d=Do(a,t,ji),h=a.slice(t+1,Math.max(t+1,d-1));if(h.length>0&&o===0&&(o=h.length),t=ui(a,d),t<e&&a.charCodeAt(t)===Ao&&(t=ui(a,t+1)),t<e&&a.charCodeAt(t)===za){let f=t,v=Yd(a,t+1);t=v.end,!s&&a.slice(f,t).includes(`
`)&&(s=!0),h.length>0&&i.set(h,v.stack)}continue}if(l===za){let d=t+1,h=a.indexOf(")",d);if(h<0)break;let f=a.slice(d,h).split(","),v=Number.parseInt(f[0]?.trim()??"",10),x=Number.parseInt(f[1]?.trim()??"",10),k=Number.parseInt(f[2]?.trim()??"",10);if(t=ui(a,h+1),t<e&&a.charCodeAt(t)===Ao&&(t=ui(a,t+1)),t<e&&a.charCodeAt(t)===jn&&(t=ui(a,t+1)),t>=e||a.charCodeAt(t)!==ji){t++;continue}let P=t+1,g=P;for(;g<e&&!(a.charCodeAt(g)===ji&&(g+1>=e||a.charCodeAt(g+1)===$a));)g++;let T=a.slice(P,g);if(t=Math.min(e,g+2),Number.isFinite(v)&&Number.isFinite(x)&&Number.isFinite(k)&&v>=1&&x>=1&&k>=1){let L=[];for(let y of T.split(/\r?\n/)){let w=y.trim();w.length>0&&L.push(w)}L.length>0&&(n.push({x0:v,y0:x,z0:k,rows:L}),r.add(k))}continue}t++}if(i.size===0||n.length===0||o===0)throw new Error("Invalid or empty .dmm file");let c=Array.from(r).sort((l,d)=>l-d);return{dict:i,blocks:n,zLevels:c,keyLen:o,tgm:s}}var Nn=4096*4096;function ln(a,e,t){if(![a,e,t].every(i=>Number.isSafeInteger(i)&&i>0)||a>4096||e>4096||a*e*t>Nn)throw new Error(`DMM dimensions ${a}x${e}x${t} exceed browser limit`)}function qd(a,e,t,i=Nn){let{dict:n,blocks:r,zLevels:o,keyLen:s,tgm:c}=a,l=1,d=1;for(let v of r)if(v.z0===t){d=Math.max(d,v.y0+v.rows.length-1);for(let x of v.rows){let k=Math.floor(x.length/s);k>0&&(l=Math.max(l,v.x0+k-1))}}if(ln(l,d,1),l*d>i)throw new Error("DMM exceeds browser tile budget");let h=new Array(l*d).fill(null),f=Object.create(null);for(let v of r){if(v.z0!==t)continue;let x=v.rows.length;for(let k=0;k<x;k++){let P=v.rows[k],g=v.y0+(x-1-k);if(g<1||g>d)continue;let T=Math.floor(P.length/s),L=(g-1)*l;for(let y=0;y<T;y++){let w=v.x0+y;if(w<1||w>l)continue;let _=P.slice(y*s,(y+1)*s),M=n.get(_);M&&(h[L+(w-1)]=_,_ in f||(f[_]=M))}}}return{path:e,sha256:"",tgm:c,width:l,height:d,z:t,z_levels:o,x:1,y:1,keys:h,dictionary:f}}function Ir(a,e,t=Nn){let i=Gd(a),n=new Map;for(let r of i.blocks){let o=n.get(r.z0);o?o.push(r):n.set(r.z0,[r])}return i.zLevels.map(r=>{let o=qd({...i,blocks:n.get(r)},e,r,t);return t-=o.keys.length,o})}var Kd=200,Jd={1:4,4:2,2:8,8:1,5:6,6:10,10:9,9:5};var Qd={1:1,2:2,4:8,8:4,5:9,9:5,6:10,10:6},eu={1:2,2:1,4:4,8:8,5:6,6:5,9:10,10:9};function bt(a){return a==="/area"||a.startsWith("/area/")?"area":a==="/turf"||a.startsWith("/turf/")?"turf":a==="/obj"||a.startsWith("/obj/")?"obj":a==="/mob"||a.startsWith("/mob/")?"mob":"unknown"}function $(a,e=[]){return{kind:bt(a),path:a,vars:e.map(t=>({key:t.key,value:t.value}))}}function me(a){return{kind:a.kind||bt(a.path),path:a.path,vars:a.vars.length?a.vars.map(e=>({key:e.key,value:e.value})):[]}}function _t(a){return a===null?null:a.map(me)}function zr(a,e){for(let t=0;t<a.vars.length;t++)if(a.vars[t].key===e)return a.vars[t].value}function st(a,e,t){let i=me(a),n=i.vars.findIndex(r=>r.key===e);return t===null?n>=0&&i.vars.splice(n,1):n>=0?i.vars[n].value=t:i.vars.push({key:e,value:t}),i}function ut(a,e){let t=zr(a,e);if(t===void 0)return;let i=t.trim();if(!/^-?\d+(?:\.\d+)?$/.test(i))return;let n=Number(i);return Number.isFinite(n)?n:void 0}function Dr(a){let e=Object.is(a,-0)?0:a;return Number.isInteger(e),String(e)}function pi(a,e){return a?.types[e]}function Va(a,e,t,i){let n=me(a),r=ut(n,"dir");if(r!==void 0&&e[r]!==void 0)n=st(n,"dir",String(e[r]));else if(r===void 0&&i&&(n.kind==="obj"||n.kind==="mob")){let d=pi(i,n.path)?.dir;if(d!==void 0&&e[d]!==void 0){let h=e[d];h!==d&&(n=st(n,"dir",String(h)))}}let o=ut(n,"pixel_x"),s=ut(n,"pixel_y");if(o!==void 0||s!==void 0){let[d,h]=t(o??0,s??0);n=st(n,"pixel_x",d===0?null:Dr(d)),n=st(n,"pixel_y",h===0?null:Dr(h))}let c=ut(n,"pixel_w"),l=ut(n,"pixel_z");if(c!==void 0||l!==void 0){let[d,h]=t(c??0,l??0);n=st(n,"pixel_w",d===0?null:Dr(d)),n=st(n,"pixel_z",h===0?null:Dr(h))}return n}function Fn(a,e){return Va(a,Jd,(t,i)=>[i,-t],e)}function Br(a,e){return Va(a,Qd,(t,i)=>[-t,i],e)}function $r(a,e){return Va(a,eu,(t,i)=>[t,-i],e)}function $o(a,e){let t=a.height,i=a.width,n=new Array(t*i).fill(null);for(let r=0;r<a.height;r++)for(let o=0;o<a.width;o++){let s=a.tiles[r*a.width+o],c=r,l=a.width-1-o;n[l*t+c]=s?s.map(d=>Fn(d,e)):null}return{width:t,height:i,tiles:n,label:a.label}}function Oo(a,e){let t=new Array(a.width*a.height).fill(null);for(let i=0;i<a.height;i++)for(let n=0;n<a.width;n++){let r=a.tiles[i*a.width+n],o=a.width-1-n;t[i*a.width+o]=r?r.map(s=>Br(s,e)):null}return{width:a.width,height:a.height,tiles:t,label:a.label}}function Vo(a,e){let t=new Array(a.width*a.height).fill(null);for(let i=0;i<a.height;i++)for(let n=0;n<a.width;n++){let r=a.tiles[i*a.width+n],o=a.height-1-i;t[o*a.width+n]=r?r.map(s=>$r(s,e)):null}return{width:a.width,height:a.height,tiles:t,label:a.label}}function Ni(a){if(a===null)return"NULL";let e="";for(let t=0;t<a.length;t++){let i=a[t];if(t>0&&(e+=""),e+=i.kind+""+i.path,i.vars.length)for(let n=0;n<i.vars.length;n++)e+=""+i.vars[n].key+"="+i.vars[n].value}return e}function Rr(a,e){if(a===e)return!0;if(a===null||e===null||a.length!==e.length)return!1;for(let t=0;t<a.length;t++){let i=a[t],n=e[t];if(i.path!==n.path||i.kind!==n.kind||i.vars.length!==n.vars.length)return!1;for(let r=0;r<i.vars.length;r++)if(i.vars[r].key!==n.vars[r].key||i.vars[r].value!==n.vars[r].value)return!1}return!0}function Ro(a,e){let t=a.path,i=pi(e,t),n=ut(a,"dir")??i?.dir??2;return a.kind==="turf"?"turf":a.kind==="area"?"area":/^\/obj\/structure\/cable(?:\/|$)/.test(t)?"cable":/^\/obj\/machinery\/atmospherics\/(?:pipe|components|unary|binary|trinary)(?:\/|$)/.test(t)?`pipe:${On(a,i)??ut(a,"piping_layer")??i?.piping_layer??2}`:/^\/obj\/structure\/disposalpipe(?:\/|$)/.test(t)?"disposalpipe":/^\/obj\/machinery\/door\/firedoor(?:\/|$)/.test(t)?"firedoor":/^\/obj\/machinery\/door(?:\/|$)/.test(t)?"door":/^\/obj\/(?:structure\/window|effect\/spawner\/structure\/window)(?:\/|$)/.test(t)?/fulltile|reinforced\/full|spawner\/structure\/window/.test(t)?"window:full":`window:${n}`:/^\/obj\/structure\/grille(?:\/|$)/.test(t)?"grille":/^\/obj\/structure\/lattice(?:\/|$)/.test(t)?"lattice":/^\/obj\/machinery\/light(?:\/|$)/.test(t)?`light:${n}`:/^\/obj\/machinery\/power\/apc(?:\/|$)/.test(t)?"apc":/^\/obj\/structure\/table(?:\/|$)/.test(t)?"table":/^\/obj\/structure\/chair(?:\/|$)/.test(t)?"chair":/^\/obj\/machinery\/computer(?:\/|$)/.test(t)?"computer":/^\/obj\/structure\/closet(?:\/|$)/.test(t)?"closet":/^\/obj\/effect\/turf_decal(?:\/|$)/.test(t)?`decal:${t}:${n}`:`exact:${t}:${n}`}function Zn(a,e,t,i){let n=[],r=a,o=e,s=Math.abs(t-a),c=Math.abs(i-e),l=a<t?1:-1,d=e<i?1:-1,h=s-c;for(;n.push({x:r,y:o}),!(r===t&&o===i);){let f=2*h;f>-c&&(h-=c,r+=l),f<s&&(h+=s,o+=d)}return n}function Or(a,e,t,i,n){let r=Math.min(a,t),o=Math.max(a,t),s=Math.min(e,i),c=Math.max(e,i),l=[];for(let d=s;d<=c;d++)for(let h=r;h<=o;h++)(n||h===r||h===o||d===s||d===c)&&l.push({x:h,y:d});return l}function Ho(a,e,t,i,n=65536){if(!a.contains(e,t))return[];if(!i(a.getStack(e,t)))return[];let r=a.width*a.height,o=new Uint8Array(r),s=new Int32Array(Math.min(r,n+1)),c=new Int32Array(Math.min(r,n+1)),l=[],d=0,h=0,f=a.tileIndex(e,t);for(o[f]=1,s[h]=e,c[h]=t,h++;d<h&&l.length<n;){let v=s[d],x=c[d];d++,l.push({x:v,y:x});let k=[[v+1,x],[v-1,x],[v,x+1],[v,x-1]];for(let P=0;P<4;P++){let g=k[P][0],T=k[P][1];if(!a.contains(g,T))continue;let L=a.tileIndex(g,T);o[L]||i(a.getStack(g,T))&&(o[L]=1,h<s.length&&(s[h]=g,c[h]=T,h++))}}return l}function jo(a){return a.replace(/(?:[._-]?z\d+|_level\d+)$/i,"")||a}function zo(a){let t=(a[0]??"merged").split(/[\\/]/).at(-1)?.replace(/\.dmm$/i,"")??"merged",i=jo(t);return a.length>1?`${i} (${a.length} files)`:t}function Bo(a,e){let t=(a[0]??"").replace(/\\/g,"/"),i=t.lastIndexOf("/"),n=i>=0?t.slice(0,i):"_maps",o=(e?e.trim().replace(/[^\w.-]+/g,"_").replace(/^_+|_+$/g,""):jo((i>=0?t.slice(i+1):t).replace(/\.dmm$/i,"")||"station"))||"station",s=o.endsWith("_merged")?"":"_merged";return`${n}/${o}${s}.dmm`}var ht=class a{path=null;sha256=null;tgm=!0;width;height;z;zLevels;zSources;zNames;displayTitle;suggestedSavePath;isLiveSnapshot=!1;liveZ;liveOriginX=1;liveOriginY=1;revision=1;savedRevision=1;diffTiles;lintHighlights=new Map;searchHighlights=new Set;player;layers=new Map;originals=new Map;diffByZ=new Map;dirtyIndices=new Set;dirtyAll=!0;undoStack=[];redoStack=[];activeBatch=null;constructor(e,t,i=1,n=[i]){this.width=Math.max(1,Math.floor(e)),this.height=Math.max(1,Math.floor(t)),this.z=i,this.zLevels=n.length?[...n]:[i],this.diffTiles=new Set,this.diffByZ.set(i,this.diffTiles)}static createBlank(e=32,t=32,i=1,n="/turf/open/floor/iron",r="/area/space"){let o=Array.from({length:Math.max(1,Math.min(32,i))},(h,f)=>f+1),s=new a(e,t,1,o),c=[$(n),$(r)],l=s.width*s.height;ln(s.width,s.height,o.length);let d=new Array(l).fill(c);for(let h of o)s.layers.set(h,d),s.originals.set(h,d),s.diffByZ.set(h,new Set);return s.diffTiles=s.diffByZ.get(1),s.dirtyAll=!0,s}static createLiveSnapshot(e){let t=Math.max(1,Math.floor(e.width)),i=Math.max(1,Math.floor(e.height));ln(t,i,1);let n=new a(t,i,1,[1]);n.path=null,n.sha256=null,n.isLiveSnapshot=!0,n.liveZ=Math.max(1,Math.floor(e.liveZ)),n.liveOriginX=Math.max(1,Math.floor(e.liveOriginX??1)),n.liveOriginY=Math.max(1,Math.floor(e.liveOriginY??1)),n.displayTitle=e.title,n.zNames=new Map([[1,e.zLabel||`Live Z${n.liveZ}`]]);let r=t*i,o=[$("/turf/open/space"),$("/area/space")],s=new Array(r),c=new Array(r);for(let l=0;l<r;l++){let d=e.tiles[l],h=d&&d.length>0?d.map(me):o;s[l]=h,c[l]=h}return n.layers.set(1,s),n.originals.set(1,c),n.diffByZ.set(1,new Set),n.diffTiles=n.diffByZ.get(1),n.dirtyAll=!0,n}static createStarterStation(){let i=new a(32,24,1,[1]),n=768,r=[$("/turf/open/space"),$("/area/space")],o=[$("/turf/open/floor/iron"),$("/area/station/hallway/primary")],s=[$("/turf/closed/wall"),$("/area/station/hallway/primary")],c=[$("/turf/open/floor/iron/white"),$("/area/station/medical/medbay")],l=[$("/turf/closed/wall"),$("/area/station/medical/medbay")],d=[$("/turf/open/floor/plating"),$("/area/station/engineering")],h=[$("/turf/open/floor/hazard"),$("/area/station/engineering")],f=[$("/turf/closed/wall"),$("/area/station/engineering")],v=[$("/turf/closed/wall/r_wall"),$("/area/station/command/bridge")],x=[$("/turf/open/floor/iron/dark"),$("/area/station/command/bridge")],k=M=>[$("/obj/structure/grille"),$("/obj/structure/window/reinforced/fulltile"),$("/turf/open/floor/plating"),$(M)],P=k("/area/station/hallway/primary"),g=k("/area/station/medical/medbay"),T=k("/area/station/command/bridge"),L=new Array(n).fill(r),y=(M,C,E)=>{L[(C-1)*32+(M-1)]=E},w=(M,C,...E)=>{let N=(C-1)*32+(M-1),B=L[N]??r;L[N]=[...E,...B]};for(let M=4;M<=21;M++)for(let C=4;C<=29;C++){if(C>=21){C===21||C===29||M===4||M===21?(M===4||M===21)&&C>=24&&C<=26||C===29&&M>=10&&M<=14?y(C,M,T):y(C,M,v):y(C,M,x);continue}if(C<=11&&M>=15){C===4||C===11||M===15||M===21?M===21&&(C===6||C===7)?y(C,M,g):y(C,M,l):y(C,M,c);continue}if(C<=11&&M<=10){y(C,M,C===4||C===11||M===4||M===10?f:d);continue}C===4||M===4||M===21?(M===4||M===21)&&C>=14&&C<=17?y(C,M,P):y(C,M,s):y(C,M,o)}y(8,9,h),y(6,7,h),y(4,12,[$("/obj/machinery/door/airlock/external",[{key:"dir",value:"4"}]),$("/turf/open/floor/plating"),$("/area/station/hallway/primary")]),y(8,15,[$("/obj/machinery/door/airlock/medical",[{key:"dir",value:"2"}]),...c]),y(8,10,[$("/obj/machinery/door/airlock/engineering",[{key:"dir",value:"2"}]),...d]),y(21,12,[$("/obj/machinery/door/airlock/command",[{key:"dir",value:"4"}]),...x]);let _=(M,C,E,N,B="segment")=>{w(M,C,$("/obj/structure/cable",[{key:"icon_state",value:E}]),$("/obj/machinery/atmospherics/pipe/smart/manifold4w/supply/hidden/layer4",[{key:"piping_layer",value:"4"},{key:"dir",value:String(N)}]),$("/obj/machinery/atmospherics/pipe/smart/manifold4w/scrubbers/hidden/layer2",[{key:"piping_layer",value:"2"},{key:"dir",value:String(N)}]),$(`/obj/structure/disposalpipe/${B}`,[{key:"dir",value:String(N)}]))};w(6,6,$("/obj/machinery/power/terminal",[{key:"dir",value:"8"}]),$("/obj/structure/cable",[{key:"icon_state",value:"0-4"}])),_(7,6,"4-8",4),_(8,6,"1-8",9);for(let M=7;M<=11;M++)_(8,M,"1-2",2);_(8,12,"2-4",6);for(let M=9;M<=25;M++)_(M,12,"4-8",4);return _(26,12,"0-8",4,"trunk"),w(5,19,$("/obj/structure/bed")),w(5,17,$("/obj/structure/bed")),w(9,20,$("/obj/machinery/computer/med_data",[{key:"dir",value:"2"}])),w(9,19,$("/obj/structure/chair/office",[{key:"dir",value:"1"}])),w(10,20,$("/obj/structure/closet/medical")),w(7,20,$("/obj/machinery/light",[{key:"dir",value:"1"}])),w(6,16,$("/obj/machinery/atmospherics/components/unary/vent_pump/on/layer4",[{key:"dir",value:"2"}])),w(5,9,$("/obj/machinery/power/apc",[{key:"dir",value:"1"}])),w(6,9,$("/obj/structure/closet/engineering")),w(9,9,$("/obj/machinery/light",[{key:"dir",value:"1"}])),w(5,8,$("/obj/machinery/computer/power",[{key:"dir",value:"4"}])),w(6,8,$("/obj/structure/chair",[{key:"dir",value:"8"}])),w(5,6,$("/obj/machinery/power/smes/engineering")),w(10,6,$("/obj/structure/closet/crate")),w(5,12,$("/obj/effect/turf_decal",[{key:"dir",value:"8"}])),w(20,12,$("/obj/effect/turf_decal/tile/blue",[{key:"dir",value:"4"}])),w(15,12,$("/obj/effect/landmark/start")),w(6,14,$("/obj/machinery/light",[{key:"dir",value:"1"}])),w(12,20,$("/obj/machinery/vending")),w(13,20,$("/obj/machinery/disposal/bin")),w(15,20,$("/obj/machinery/light",[{key:"dir",value:"1"}])),w(18,20,$("/obj/machinery/power/apc",[{key:"dir",value:"1"}])),w(19,20,$("/obj/machinery/light",[{key:"dir",value:"1"}])),w(14,16,$("/obj/structure/table")),w(15,16,$("/obj/structure/table")),w(16,16,$("/obj/structure/table")),w(14,15,$("/obj/structure/chair",[{key:"dir",value:"1"}])),w(16,15,$("/obj/structure/chair",[{key:"dir",value:"1"}])),w(15,17,$("/obj/structure/chair",[{key:"dir",value:"2"}])),w(15,7,$("/obj/structure/table")),w(16,7,$("/obj/structure/table")),w(15,6,$("/obj/structure/chair",[{key:"dir",value:"1"}])),w(12,5,$("/obj/structure/closet")),w(13,5,$("/obj/structure/closet")),w(15,5,$("/obj/machinery/light",[{key:"dir",value:"2"}])),w(19,5,$("/obj/machinery/light",[{key:"dir",value:"2"}])),w(24,16,$("/obj/machinery/computer/communications",[{key:"dir",value:"2"}])),w(25,16,$("/obj/machinery/computer/crew",[{key:"dir",value:"2"}])),w(26,16,$("/obj/machinery/computer/security",[{key:"dir",value:"2"}])),w(24,15,$("/obj/structure/chair/office",[{key:"dir",value:"1"}])),w(25,15,$("/obj/structure/chair/office",[{key:"dir",value:"1"}])),w(26,15,$("/obj/structure/chair/office",[{key:"dir",value:"1"}])),w(25,13,$("/mob/living/carbon/human",[{key:"dir",value:"2"}])),w(24,8,$("/obj/structure/table")),w(25,8,$("/obj/structure/table")),w(26,8,$("/obj/structure/table")),w(25,9,$("/obj/structure/chair/office",[{key:"dir",value:"2"}])),w(22,19,$("/obj/structure/closet/command")),w(22,18,$("/obj/structure/closet")),w(22,6,$("/obj/structure/closet/security")),w(23,20,$("/obj/machinery/power/apc",[{key:"dir",value:"1"}])),w(25,20,$("/obj/machinery/light",[{key:"dir",value:"1"}])),w(25,5,$("/obj/machinery/light",[{key:"dir",value:"2"}])),w(26,10,$("/obj/machinery/atmospherics/components/unary/vent_scrubber/on/layer2",[{key:"dir",value:"1"}])),i.layers.set(1,L),i.originals.set(1,L),i.diffByZ.set(1,new Set),i.diffTiles=i.diffByZ.get(1),i.savedRevision=i.revision,i.dirtyAll=!0,i}static fromFullMap(e){let t=e.z_levels?.length?[...e.z_levels]:[e.z||1],i=new a(e.width,e.height,e.z||t[0],t);return i.path=e.path,i.sha256=e.sha256,i.tgm=e.tgm,i.loadZLevel(e),i.savedRevision=i.revision,i}static fromMergedMap(e,t,i){let n=e.z_levels?.length?[...e.z_levels]:[1],r=new a(e.width,e.height,1,n);if(r.tgm=!0,r.loadZLevelPadded(e.first_layer,1,!0),i&&i.length>0&&(r.zNames=new Map,i.forEach((o,s)=>{o&&o.trim()&&r.zNames.set(s+1,o.trim())})),e.saved_path&&e.sha256)r.path=e.saved_path,r.sha256=e.sha256,r.zSources=void 0,r.displayTitle=void 0,r.suggestedSavePath=e.saved_path;else{r.path=null,r.sha256=null,r.zSources=new Map;for(let s of e.sources)r.zSources.set(s.z,{path:s.path,sourceZ:s.source_z});let o=Array.from(new Set(e.sources.map(s=>s.path)));r.displayTitle=t?.trim()||zo(o),r.suggestedSavePath=Bo(o,t)}return r.savedRevision=r.revision,r.dirtyAll=!0,r}static mergeParsedMaps(e){if(!e.length)throw new Error("mergeParsedMaps requires at least one .dmm map");let t=[],i=1,n=1,r=Nn;for(let c of e){let l=Ir(c.text,c.name,r);for(let d of l)i=Math.max(i,d.width),n=Math.max(n,d.height),ln(i,n,t.length+1),r-=d.keys.length,t.push(d)}let o=t.map((c,l)=>l+1),s=new a(i,n,1,o);s.path=null,s.sha256=null,s.tgm=!0,s.displayTitle=zo(e.map(c=>c.name)),s.suggestedSavePath=Bo(e.map(c=>c.name));for(let c=0;c<t.length;c++)s.loadZLevelPadded(t[c],c+1,c===0);return s.switchZ(1),s.savedRevision=s.revision,s.dirtyAll=!0,s}get isMerged(){return!!(this.zSources&&this.zSources.size>0)}loadZLevel(e,t){let i=t?.switchTo??!0,n=t?.targetZ??(e.z||1);this.layers.size===0?(this.path=e.path,this.sha256=e.sha256,this.tgm=e.tgm,this.width=e.width,this.height=e.height,e.z_levels?.length&&(this.zLevels=[...e.z_levels])):e.z_levels?.length&&!this.zSources&&(this.zLevels=[...e.z_levels]),this.installLayer(e,n,i,null)}loadZLevelPadded(e,t,i=!0){this.installLayer(e,t,i,[$("/turf/open/space"),$("/area/space")])}installLayer(e,t,i,n){ln(this.width,this.height,this.layers.size+ +!this.layers.has(t));let r=new Map;for(let[d,h]of Object.entries(e.dictionary))r.set(d,h.map(f=>({kind:f.kind||bt(f.path),path:f.path,vars:f.vars?.map(v=>({key:v.key,value:v.value}))??[]})));let o=new Array(this.width*this.height).fill(n),s=Math.min(this.width,e.width),c=Math.min(this.height,e.height);for(let d=0;d<c;d++)for(let h=0;h<s;h++){let f=e.keys[d*e.width+h];f!=null&&(o[d*this.width+h]=r.get(f)??n)}this.layers.set(t,o),this.originals.set(t,o),this.zLevels.includes(t)||(this.zLevels=[...this.zLevels,t].sort((d,h)=>d-h));let l=new Set;this.diffByZ.set(t,l),i&&(this.z=t),this.z===t&&(this.diffTiles=l),this.markAllDirty(),this.revision++}hasZLoaded(e){return this.layers.has(e)}hasOpenspaceTurf(e=this.z){let t=this.layers.get(e);if(!t)return!1;let i=new Set;for(let n=0;n<t.length;n++){let r=t[n];if(!(!r||i.has(r))){i.add(r);for(let o=0;o<r.length;o++){let s=r[o];if((s.kind==="turf"||s.path.startsWith("/turf"))&&(s.path==="/turf/open/openspace"||s.path.startsWith("/turf/open/openspace/")))return!0}}}return!1}switchZ(e){if(!this.layers.has(e))return!1;if(this.z===e)return!0;this.z=e;let t=this.diffByZ.get(e);return t||(t=new Set,this.diffByZ.set(e,t)),this.diffTiles=t,this.dirtyAll=!0,this.dirtyIndices.clear(),this.revision++,!0}contains(e,t){return e>=1&&e<=this.width&&t>=1&&t<=this.height}tileIndex(e,t){return(t-1)*this.width+(e-1)}tileCoords(e){return{x:e%this.width+1,y:Math.floor(e/this.width)+1}}getStack(e,t,i=this.z){if(!this.contains(e,t))return null;let n=this.layers.get(i);return n?n[(t-1)*this.width+(e-1)]??null:null}getOriginalStack(e,t,i=this.z){if(!this.contains(e,t))return null;let n=this.originals.get(i);return n?n[(t-1)*this.width+(e-1)]??null:null}consumeDirty(){if(this.dirtyAll)return this.dirtyAll=!1,this.dirtyIndices.clear(),"all";if(this.dirtyIndices.size===0)return this.dirtyIndices;let e=new Set(this.dirtyIndices);return this.dirtyIndices.clear(),e}markAllDirty(){this.dirtyAll=!0,this.dirtyIndices.clear()}get totalChangedTiles(){let e=0;for(let t of this.diffByZ.values())e+=t.size;return e}get dirty(){return this.totalChangedTiles>0}get canUndo(){return this.undoStack.length>0}get canRedo(){return this.redoStack.length>0}beginBatch(e){if(this.activeBatch){this.activeBatch.depth++;return}this.activeBatch={label:e,depth:1,byKey:new Map}}commitBatch(){if(!this.activeBatch||(this.activeBatch.depth--,this.activeBatch.depth>0))return;let e=this.activeBatch;this.activeBatch=null;let t=[];for(let i of e.byKey.values())Rr(i.before,i.after)||t.push(i);t.length&&(this.undoStack.push({label:e.label,entries:t}),this.undoStack.length>Kd&&this.undoStack.shift(),this.redoStack.length=0)}abortBatch(){if(!this.activeBatch)return;let e=this.activeBatch;this.activeBatch=null;for(let t of e.byKey.values())this.applyDirect(t.z,t.idx,t.before)}applyDirect(e,t,i){let n=this.layers.get(e);if(!n)return;n===this.originals.get(e)&&(n=n.slice(),this.layers.set(e,n)),n[t]=i;let r=this.originals.get(e)?.[t]??null,o=this.diffByZ.get(e);o||(o=new Set,this.diffByZ.set(e,o)),Rr(i,r)?o.delete(t):o.add(t),e===this.z&&(this.diffTiles=o,this.dirtyAll||this.dirtyIndices.add(t)),this.revision++}setTileStack(e,t,i,n=this.z){if(!this.contains(e,t))return!1;let r=this.layers.get(n);if(!r)return!1;let o=this.tileIndex(e,t),s=r[o]??null,c=_t(i);if(Rr(s,c))return!1;let l=!this.activeBatch;l&&this.beginBatch("edit");let d=`${n}:${o}`,h=this.activeBatch.byKey.get(d);return h?h.after=c:this.activeBatch.byKey.set(d,{z:n,idx:o,before:_t(s),after:c}),this.applyDirect(n,o,c),l&&this.commitBatch(),!0}paintPrefab(e,t,i,n="replace_same",r,o){if(!this.contains(e,t))return!1;let s=this.getStack(e,t);if(s===null)return!1;let c=me(i);c.kind=c.kind||bt(c.path);let l=pi(r,c.path);if(o&&dt(c,o,l))return!1;let d=s.map(me);if(c.kind==="area"){let f=d.findIndex(v=>v.kind==="area");return f>=0?d[f]=c:d.push(c),this.setTileStack(e,t,d)}if(c.kind==="turf"){let f=d.findIndex(v=>v.kind==="turf");if(f>=0)d[f]=c;else{let v=d.findIndex(x=>x.kind==="area");v>=0?d.splice(v,0,c):d.push(c)}return this.setTileStack(e,t,d)}if(n==="replace_layer"){let f=di(c,l);for(let v=d.length-1;v>=0;v--){if(d[v].kind==="turf"||d[v].kind==="area")continue;let x=pi(r,d[v].path);di(d[v],x)===f&&(!o||!dt(d[v],o,x))&&d.splice(v,1)}}else if(n==="replace_same"){let f=Ro(c,r),v=!1;for(let x=d.length-1;x>=0;x--){if(d[x].kind==="turf"||d[x].kind==="area")continue;let k=pi(r,d[x].path);if(!(o&&dt(d[x],o,k))&&Ro(d[x],r)===f){d[x]=c,v=!0;break}}if(v)return this.setTileStack(e,t,d)}let h=d.findIndex(f=>f.kind==="turf"||f.kind==="area");return h>=0?d.splice(h,0,c):d.push(c),this.setTileStack(e,t,d)}eraseTopVisible(e,t,i,n,r="/turf/open/space"){let o=this.getStack(e,t);if(!o||o.length===0)return!1;let s=o.map(me);for(let l=s.length-1;l>=0;l--){let d=s[l];if(d.kind==="turf"||d.kind==="area")continue;let h=pi(n,d.path);if(mt(d,i,h)&&!dt(d,i,h))return s.splice(l,1),this.setTileStack(e,t,s)}let c=s.findIndex(l=>l.kind==="turf");if(c>=0){let l=s[c],d=pi(n,l.path);if(mt(l,i,d)&&!dt(l,i,d)&&l.path!==r)return s[c]=$(r),this.setTileStack(e,t,s)}return!1}eraseCategory(e,t,i,n,r="/turf/open/space"){let o=this.getStack(e,t);if(!o)return!1;let s=o.map(me),c=!1;if(i==="turf"){let l=s.findIndex(d=>d.kind==="turf");l>=0&&s[l].path!==r&&(s[l]=$(r),c=!0)}else if(i==="area"){let l=s.findIndex(d=>d.kind==="area");l>=0&&s[l].path!=="/area/space"&&(s[l]=$("/area/space"),c=!0)}else for(let l=s.length-1;l>=0;l--){let d=s[l];d.kind==="turf"||d.kind==="area"||di(d,pi(n,d.path))===i&&(s.splice(l,1),c=!0)}return c?this.setTileStack(e,t,s):!1}eraseRect(e,t,i,n,r,o){let s=Math.max(1,Math.min(e,i)),c=Math.min(this.width,Math.max(e,i)),l=Math.max(1,Math.min(t,n)),d=Math.min(this.height,Math.max(t,n)),h=0;this.beginBatch("erase_rect");for(let f=l;f<=d;f++)for(let v=s;v<=c;v++)this.eraseTopVisible(v,f,r,o)&&h++;return this.commitBatch(),h}mutateVar(e,t,i,n,r){let o=this.getStack(e,t);if(!o||i<0||i>=o.length)return!1;let s=o.map(me);return s[i]=st(s[i],n,r),this.setTileStack(e,t,s)}replaceStackItemPath(e,t,i,n){let r=this.getStack(e,t);if(!r||i<0||i>=r.length)return!1;let o=r.map(me);return o[i]={...o[i],kind:bt(n),path:n},this.setTileStack(e,t,o)}reorderStack(e,t,i,n){let r=this.getStack(e,t);if(!r||i<0||i>=r.length||n<0||n>=r.length||i===n)return!1;let o=r.map(me),[s]=o.splice(i,1);return o.splice(n,0,s),this.setTileStack(e,t,o)}deleteStackItem(e,t,i){let n=this.getStack(e,t);if(!n||i<0||i>=n.length)return!1;let r=n[i];if(r.kind==="turf"&&n.filter(s=>s.kind==="turf").length<=1||r.kind==="area"&&n.filter(s=>s.kind==="area").length<=1)return!1;let o=n.map(me);return o.splice(i,1),this.setTileStack(e,t,o)}duplicateStackItem(e,t,i){let n=this.getStack(e,t);if(!n||i<0||i>=n.length)return!1;let r=n[i];if(r.kind==="turf"||r.kind==="area")return!1;let o=n.map(me);return o.splice(i+1,0,me(r)),this.setTileStack(e,t,o)}addStackItem(e,t,i){return this.paintPrefab(e,t,i,"add")}countPath(e){let t=0;for(let i of this.layers.get(this.z)??[])for(let n of i??[])n.path===e&&t++;return t}replacePath(e,t){let i=0;this.beginBatch("replace_all");for(let n=1;n<=this.height;n++)for(let r=1;r<=this.width;r++){let o=this.getStack(r,n);o?.some(s=>s.path===e)&&this.setTileStack(r,n,o.map(s=>s.path!==e?s:(i++,t)))}return this.commitBatch(),i}sanitizePrefab(e,t,i,n){let r=this.getStack(e,t);if(!r||i<0||i>=r.length)return 0;let o=r[i],s=o.vars.filter(d=>{let h=n[d.key];return h===void 0?!0:d.value.trim()!==h.trim()}),c=o.vars.length-s.length;if(c<=0)return 0;let l=r.map(me);return l[i].vars=s.map(d=>({key:d.key,value:d.value})),this.setTileStack(e,t,l),c}sanitizeTile(e,t,i){let n=this.getStack(e,t);if(!n)return 0;let r=0,o=n.map(s=>{let c=i(s.path);if(!c||!s.vars.length)return me(s);let l=s.vars.filter(d=>{let h=c[d.key];return h===void 0||d.value.trim()!==h.trim()});return r+=s.vars.length-l.length,{kind:s.kind,path:s.path,vars:l.map(d=>({key:d.key,value:d.value}))}});return r>0&&this.setTileStack(e,t,o),r}undo(){this.activeBatch&&this.commitBatch();let e=this.undoStack.pop();if(!e)return!1;for(let t=e.entries.length-1;t>=0;t--){let i=e.entries[t];this.applyDirect(i.z,i.idx,_t(i.before))}return this.redoStack.push(e),!0}redo(){this.activeBatch&&this.commitBatch();let e=this.redoStack.pop();if(!e)return!1;for(let t=0;t<e.entries.length;t++){let i=e.entries[t];this.applyDirect(i.z,i.idx,_t(i.after))}return this.undoStack.push(e),!0}copyRegion(e,t,i,n){let r=Math.max(1,Math.min(e,i)),o=Math.min(this.width,Math.max(e,i)),s=Math.max(1,Math.min(t,n)),c=Math.min(this.height,Math.max(t,n)),l=Math.max(1,o-r+1),d=Math.max(1,c-s+1),h=new Array(l*d).fill(null);for(let f=0;f<d;f++)for(let v=0;v<l;v++)h[f*l+v]=_t(this.getStack(r+v,s+f));return{width:l,height:d,tiles:h,label:`${l}×${d} (${r},${s})`}}pasteBlock(e,t,i,n="replace",r){let o=0;this.beginBatch("paste");for(let s=0;s<i.height;s++)for(let c=0;c<i.width;c++){let l=e+c,d=t+s;if(!this.contains(l,d))continue;let h=i.tiles[s*i.width+c];if(h)if(n==="replace")this.setTileStack(l,d,h)&&o++;else{let f=!1;for(let v of h)v.kind!=="area"&&(v.kind==="turf"&&v.path.includes("/space")||this.paintPrefab(l,d,v,"replace_same",r)&&(f=!0));f&&o++}}return this.commitBatch(),o}pickTopVisible(e,t,i,n){let r=this.getStack(e,t);if(!r)return null;for(let s=r.length-1;s>=0;s--){let c=r[s];if(c.kind!=="area"&&mt(c,i,pi(n,c.path)))return me(c)}let o=r.find(s=>s.kind==="turf");return o?me(o):r[0]?me(r[0]):null}buildDiffEdits(e=!0){let t=new Map,i=[];for(let[n,r]of this.diffByZ.entries()){let o=this.layers.get(n);if(!(!o||r.size===0))for(let s of r){let c=o[s];if(!c)continue;let{x:l,y:d}=this.tileCoords(s);if(!e){i.push({x:l,y:d,z:n,stack:c.map(me)});continue}let h=Ni(c),f=t.get(h);f?(f.repeat??=[],f.repeat.push([l,d,n])):t.set(h,{x:l,y:d,z:n,stack:c.map(me)})}}return e?Array.from(t.values()):i}buildAllEdits(){let e=new Map;for(let[t,i]of this.layers.entries())for(let n=0;n<i.length;n++){let r=i[n];if(!r)continue;let{x:o,y:s}=this.tileCoords(n),c=Ni(r),l=e.get(c);l?(l.repeat??=[],l.repeat.push([o,s,t])):e.set(c,{x:o,y:s,z:t,stack:r.map(me)})}return Array.from(e.values())}buildSavePayload(e){if(!this.path||!this.sha256)throw new Error("Cannot save in-place: map has no workspace path or sha256");return{path:this.path,sha256:this.sha256,edits:this.buildDiffEdits(e?.groupRepeats??!0),...e?.sanitize!==void 0&&{sanitize:e.sanitize},...e?.pruneUnusedKeys!==void 0&&{prune_unused_keys:e.pruneUnusedKeys},...e?.dme&&{dme:e.dme}}}buildExportFullPayload(e){return this.path&&this.sha256?this.buildSavePayload(e):{width:this.width,height:this.height,edits:this.buildAllEdits(),...e?.sanitize!==void 0&&{sanitize:e.sanitize},...e?.pruneUnusedKeys!==void 0&&{prune_unused_keys:e.pruneUnusedKeys},...e?.dme&&{dme:e.dme}}}serializeTgm(){return this.exportToTgmString()}exportToTgmString(){let e="abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ",t=e.length,i=T=>{if(!T.vars||T.vars.length===0)return T.path;let L=T.vars.map(y=>`	${y.key} = ${y.value}`).join(`;
`);return`${T.path}{
${L}
	}`},n=[$("/turf/open/space"),$("/area/space")],r=new Map,o=[],s=this.getLoadedZLevels(),c=[],l=new Set,d=!1;for(let T of s){let L=this.layers.get(T);if(L)for(let y=0;y<L.length;y++){let w=L[y];if(!w){d=!0;continue}let _=Ni(w);l.has(_)||(l.add(_),c.push({canonical:_,stack:w}))}}if(d||c.length===0){let T=Ni(n);l.has(T)||(l.add(T),c.push({canonical:T,stack:n}))}let h=1,f=t;for(;f<Math.max(1,c.length);)h++,f*=t;let v=T=>{let L=T,y="";for(let w=0;w<h;w++)y=e[L%t]+y,L=Math.floor(L/t);return y};c.forEach(({canonical:T,stack:L},y)=>{let w=v(y);r.set(T,w),o.push({key:w,stack:L})});let x=["//MAP CONVERTED BY dmm2tgm.py THIS HEADER COMMENT PREVENTS RECONVERSION, DO NOT REMOVE"];for(let T of o)x.push(`"${T.key}" = (`),T.stack.forEach((L,y)=>{let w=y<T.stack.length-1?",":")";x.push(`${i(L)}${w}`)});x.push("");let k=r.get(Ni(n))??o[0]?.key??v(0),g=this.width*this.height*s.length<=2e6;for(let T of s){let L=this.layers.get(T);if(L)if(g)for(let y=1;y<=this.width;y++){x.push(`(${y},1,${T}) = {"`);for(let w=this.height;w>=1;w--){let _=L[this.tileIndex(y,w)],M=_?r.get(Ni(_))??k:k;x.push(M)}x.push('"}')}else{x.push(`(1,1,${T}) = {"`);for(let y=this.height;y>=1;y--){let w="";for(let _=1;_<=this.width;_++){let M=L[this.tileIndex(_,y)];w+=M?r.get(Ni(M))??k:k}x.push(w)}x.push('"}')}}return x.join(`
`)+`
`}tilesNow(){return new Map([...this.layers].map(([e,t])=>[e,t===this.originals.get(e)?t:t.slice()]))}markSaved(e,t){e&&(this.sha256=e);for(let[i,n]of this.diffByZ.entries()){let r=this.layers.get(i);if(!r)continue;let o=t?.get(i)??r;if(this.originals.set(i,o),n.clear(),o!==r){for(let s=0;s<r.length;s++)r[s]!==o[s]&&!Rr(r[s],o[s])&&n.add(s);n.size||this.layers.set(i,o)}}this.savedRevision=this.revision,this.dirtyAll=!0}collectAllPaths(){let e=new Set,t=new Set;for(let i of this.layers.values())for(let n=0;n<i.length;n++){let r=i[n];if(!(!r||e.has(r))){e.add(r);for(let o=0;o<r.length;o++)t.add(r[o].path)}}return t}getLoadedZLevels(){return Array.from(this.layers.keys()).sort((e,t)=>e-t)}toDraftSnapshot(){return{format:"dmrun-world-doc-v2",path:this.path,sha256:this.sha256,width:this.width,height:this.height,z:this.z,z_levels:[...this.zLevels],edits:this.path&&this.sha256&&!this.zSources?this.buildDiffEdits(!0):this.buildAllEdits(),updated_at:Date.now(),...this.displayTitle&&{title:this.displayTitle},...this.suggestedSavePath&&{suggested_path:this.suggestedSavePath},...this.zNames&&{z_names:[...this.zNames]},...this.zSources?.size&&{z_sources:[...this.zSources]},...this.isLiveSnapshot&&{live:{z:this.liveZ,x:this.liveOriginX,y:this.liveOriginY}}}}static fromDraft(e){let t=a.createBlank(e.width,e.height,e.z_levels?.length||1);if(t.displayTitle=e.title,t.suggestedSavePath=e.suggested_path,e.z_names&&(t.zNames=new Map(e.z_names)),e.z_sources){t.zSources=new Map(e.z_sources);let i=Vr(e);for(let n of t.zLevels)i.has(n)||(t.layers.delete(n),t.originals.delete(n))}return e.live&&(t.isLiveSnapshot=!0,t.liveZ=e.live.z,t.liveOriginX=e.live.x,t.liveOriginY=e.live.y),t.applyDraftSnapshot(e),t.switchZ(e.z),t}applyDraftSnapshot(e){if(e.format!=="dmrun-world-doc-v2")throw new Error("Unsupported draft format");let t=0;this.beginBatch("restore_draft");for(let i of e.edits)if(this.hasZLoaded(i.z)&&this.setTileStack(i.x,i.y,i.stack,i.z)&&t++,i.repeat)for(let[n,r,o]of i.repeat)this.hasZLoaded(o)&&this.setTileStack(n,r,i.stack,o)&&t++;return this.commitBatch(),t}};function Vr(a){return new Set(a.edits.flatMap(e=>[e.z,...(e.repeat??[]).map(([,,t])=>t)]))}var Hr=1,tu=2,Fo=4,iu=8,nu=16,Zo=1,Wo=2,Uo=4,Xo=8,Yo=16,Go=32,qo=64,Ko=128,ru=/\/(wall|r_wall|table|window|grille|carpet|catwalk|shuttle|mineral|sandstone|cult|wood|titanium|plastitanium|abductor|clockwork|lattice|railing)(\/|$)/i,au=/^(.+)-(\d+)$/,su=/^\/turf\/closed\/wall(\/|$)/i,ou=/^\/obj\/(machinery\/door\/airlock|structure\/window\/(reinforced\/)?fulltile|effect\/spawner\/structure\/window)(\/|$)/i;function Jo(a,e){let t=sn(a,e);if(t)return t;if(!a||a.type_count===0)return lo(e)}function Ha(a,e){if(a.vars?.length)for(let t=a.vars.length-1;t>=0;t--){let i=a.vars[t];if(i.key===e){let n=i.value.trim();return!n||n==="null"?"":n.length>=2&&(n.startsWith('"')&&n.endsWith('"')||n.startsWith("'")&&n.endsWith("'"))?n.slice(1,-1):n}}}function No(a,e){if(a.vars?.length)for(let t=a.vars.length-1;t>=0;t--){let i=a.vars[t];if(i.key===e){let n=Number(i.value.trim());return Number.isFinite(n)?n:void 0}}}function lu(a,e){let t=No(a,"smoothing_flags");if(t!==void 0)return t|0;if(e?.smoothing_flags)return e.smoothing_flags|0;let i=No(a,"smooth");if(i&&i>0){let r=Hr;return i&4&&(r|=tu),i&8&&(r|=Fo),r}let n=Ha(a,"icon_state")??e?.icon_state??"";return e?.base_icon_state&&n===`${e.base_icon_state}-0`||n.endsWith("-0")&&ru.test(a.path||"")?Hr:0}function cu(a,e){let t=Ha(a,"base_icon_state");if(t)return t;if(e?.base_icon_state)return e.base_icon_state;let i=Ha(a,"icon_state")??e?.icon_state??"";if(!i)return"";let n=au.exec(i);return n?n[1]:i}function ja(a){let t=(a.startsWith("/")?a.slice(1):a).split("/");return t.length>=4&&t[0]==="turf"&&t[1]==="open"&&t[2]==="floor"?"/"+t.slice(0,4).join("/"):"/"+t.slice(0,Math.min(3,t.length)).join("/")}function du(a,e,t){let i=t?.smoothing_groups,n=e.path||"";for(let r=0;r<a.length;r++){let o=a[r];if(o&&(i&&i.length>0&&i.includes(o)||o.charCodeAt(0)===47&&(n===o||n.startsWith(o+"/"))))return!0}return!1}function uu(a,e,t,i,n,r,o){if(r.kind==="area"||r.path.startsWith("/area"))return!1;let s=e?.can_smooth_with,c=e?.smoothing_groups;if(s&&s.length>0)return!!(du(s,r,o)||!o&&r.path===a.path);if(c&&c.length>0){let l=o?.smoothing_groups;if(l&&l.length>0){for(let d=0;d<c.length;d++)if(l.includes(c[d]))return!0;return!1}if(o)return!1}return!!(r.path===a.path||r.kind===a.kind&&ja(r.path)===t||(n&iu)!==0&&ja(r.path)===t||i&&ou.test(r.path))}function pu(a,e,t,i,n,r,o){let s=(r&Fo)!==0,c=ja(i.path||""),l=su.test(i.path||""),d=(P,g)=>{if(P<1||P>a.width||g<1||g>a.height)return s;let T=a.getStack(P,g);if(!T||T.length===0)return!1;for(let L=0;L<T.length;L++){let y=T[L];if(y.kind==="area")continue;let w=Jo(o,y.path);if(uu(i,n,c,l,r,y,w))return!0}return!1},h=d(e,t+1),f=d(e,t-1),v=d(e+1,t),x=d(e-1,t),k=(h?Zo:0)|(f?Wo:0)|(v?Uo:0)|(x?Xo:0);return h&&v&&d(e+1,t+1)&&(k|=Yo),h&&x&&d(e-1,t+1)&&(k|=Go),f&&v&&d(e+1,t-1)&&(k|=qo),f&&x&&d(e-1,t-1)&&(k|=Ko),k}function hu(a){let e=(a&Zo)!==0,t=(a&Wo)!==0,i=(a&Uo)!==0,n=(a&Xo)!==0,r=(a&Yo)!==0,o=(a&Go)!==0,s=(a&qo)!==0,c=(a&Ko)!==0;return[{state:e&&n?o?"1-f":"1-nw":e?"1-n":n?"1-w":"1-i",dir:2},{state:e&&i?r?"2-f":"2-ne":e?"2-n":i?"2-e":"2-i",dir:2},{state:t&&n?c?"3-f":"3-sw":t?"3-s":n?"3-w":"3-i",dir:2},{state:t&&i?s?"4-f":"4-se":t?"4-s":i?"4-e":"4-i",dir:2}]}function Qo(a,e,t,i,n){if(i.kind==="area"||i.kind==="mob")return;let r=Jo(n,i.path),o=lu(i,r);if(o===0)return;let s=pu(a,e,t,i,r,o,n);if((o&nu)!==0&&(o&Hr)===0)return hu(s);let c=cu(i,r);if(c)return[{state:`${c}-${s}`,dir:2}]}var Un=8,Wn=16,Na=8192,fu=/^(.+)-(\d+)$/,mu=`#version 300 es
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
`,bu=`#version 300 es
precision highp float;
precision highp int;
precision highp sampler2D;

in vec2 v_uv;
in vec4 v_color;
flat in int v_texSlot;

uniform sampler2D u_tex[${Un}];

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
`;function el(a){let e=Math.round(Math.max(0,Math.min(1,a[0]))*255),t=Math.round(Math.max(0,Math.min(1,a[1]))*255),i=Math.round(Math.max(0,Math.min(1,a[2]))*255),n=Math.max(0,Math.min(1,a[3]));return`rgba(${e},${t},${i},${n})`}function gu(a){return typeof HTMLImageElement<"u"&&a instanceof HTMLImageElement?{w:a.naturalWidth||a.width||1,h:a.naturalHeight||a.height||1}:{w:a.width||1,h:a.height||1}}function vu(a){let e=a.replace(/^\/area\/?/,"");if(!e)return"area";let t=e.split("/");return t.length<=2?t.join("/"):t.slice(-2).join("/")}function Wa(a){return a==="/area/space"||a.startsWith("/area/space/")||a==="/area/template_noop"}function rl(a){return a==="/turf/open/openspace"||a.startsWith("/turf/open/openspace/")}function tl(a){if(!a)return!1;for(let e=0;e<a.length;e++){let t=a[e];if((t.kind==="turf"||t.path.startsWith("/turf"))&&rl(t.path))return!0}return!1}function Fa(a,e){return[a[0]*e[0],a[1]*e[1],a[2]*e[2],a[3]]}var yu=[.68,.72,.8],xu=[.48,.52,.62];function il(a){switch(a){case"area":return 1;case"turf":return 2;case"decals":return 2.04;case"disposals":return 2.35;case"pipes":return 2.4;case"cables":return 2.44;case"objects":return 3;case"mobs":return 4;case"helpers":return 10}}function Za(a){switch(a){case"turf":return{w:32,h:32,ox:0,oy:0};case"decals":return{w:28,h:28,ox:2,oy:2};case"cables":return{w:12,h:12,ox:4,oy:10};case"pipes":return{w:12,h:12,ox:16,oy:10};case"disposals":return{w:14,h:14,ox:9,oy:9};case"helpers":return{w:12,h:12,ox:18,oy:18};case"mobs":return{w:20,h:24,ox:6,oy:4};default:return{w:22,h:22,ox:5,oy:5}}}function wu(a){switch(a){case"pick":return[.24,.96,.52,.96];case"delete":return[1,.3,.36,.96];case"select":return[1,.78,.26,.96];default:return[1,1,1,.62]}}function ku(a){switch(a){case"error":return[.96,.24,.3,.95];case"warning":return[.98,.72,.16,.95];case"info":return[.24,.84,.98,.92]}}var Su={strongWall:[182,198,216],wall:[142,162,186],door:[222,172,74],window:[88,192,236],lava:[228,78,34],water:[34,82,138],space:[10,18,34],plating:[44,52,64],mob:[96,220,140],object:[84,108,134],floor:[52,66,86]},Mu={strongWall:[206,206,206],wall:[164,164,164],door:[150,132,98],window:[116,130,142],lava:[140,76,52],water:[58,76,96],space:[20,20,20],plating:[46,46,46],mob:[132,150,132],object:[94,94,94],floor:[68,68,68]};function nl(a,e){if(!a||a.length===0)return e?[14,14,14,255]:[8,15,28,255];let t="",i="",n=!1,r=!1,o=!1,s=!1,c=!1,l=!1,d=!1,h=!1,f=!1,v=!1;for(let T=0;T<a.length;T++){let L=a[T],y=L.path||"",w=y.toLowerCase();if(L.kind==="area"||w.startsWith("/area")){t=y;continue}if(L.kind==="turf"||w.startsWith("/turf")){i=w,w.includes("space")||w.includes("openspace")||w.includes("open_space")?d=!0:w.includes("r_wall")||w.includes("reinforced")?(r=!0,n=!0):w.includes("wall")||w.includes("/closed/")?n=!0:w.includes("lava")?h=!0:w.includes("water")||w.includes("chasm")?f=!0:w.includes("plating")&&(v=!0);continue}if(L.kind==="mob"){l=!0;continue}w.includes("window")||w.includes("grille")?o=!0:w.includes("door")||w.includes("airlock")?s=!0:!w.includes("effect/")&&!w.includes("cable")&&!w.includes("pipe")&&(c=!0)}let x=r?"strongWall":n?"wall":s?"door":o?"window":h?"lava":f?"water":d||!i?"space":v?"plating":l?"mob":c?"object":"floor",[k,P,g]=(e?Mu:Su)[x];if(!e&&t&&!d&&!n&&!s&&!o&&!Wa(t)){let T=on(t,1),L=.24;k=Math.round(k*(1-L)+T[0]*255*L),P=Math.round(P*(1-L)+T[1]*255*L),g=Math.round(g*(1-L)+T[2]*255*L)}return[k,P,g,255]}var jr=class{constructor(e,t){this._canvas=e;this._atlas=t;this.initWebGL2()?this.backend="webgl2":(this.backend="canvas2d",this.ctx2d=this._canvas.getContext("2d")),this.unwatch=t.watch?.(()=>{this.sceneCache=void 0}),typeof t?.onEvict=="function"&&(this.unsubscribeEvict=t.onEvict(i=>{this.sceneCache=void 0,this.deleteTextureForSource(i)})),this.backend==="webgl2"&&typeof e.addEventListener=="function"&&(this.onContextLostBound=i=>{i.preventDefault(),this.contextLost=!0},this.onContextRestoredBound=()=>{this.contextLost=!1,this.textures.clear(),this.initWebGL2()},e.addEventListener("webglcontextlost",this.onContextLostBound),e.addEventListener("webglcontextrestored",this.onContextRestoredBound))}_canvas;_atlas;backend;gl=null;ctx2d=null;program=null;vao=null;quadVbo=null;instanceVbo=null;uCamera=null;uViewport=null;uTex=null;whiteTex=null;textures=new Map;instanceData=new Float32Array(Na*Wn);instanceCount=0;batchTextures=[];currentLinearFilter=!1;contextLost=!1;drawList=[];areaLabels=new Map;spriteIds=new WeakMap;nextSpriteId=0;lastTint;variants=new Map;variantPixels=0;sceneCache;unwatch;lastMinimap;minimapCache=null;disposed=!1;unsubscribeEvict;onContextLostBound;onContextRestoredBound;initWebGL2(){let e=null;try{e=this._canvas.getContext("webgl2",{alpha:!1,antialias:!1,depth:!1,stencil:!1,powerPreference:"high-performance",preserveDrawingBuffer:!1})}catch{e=null}if(!e)return!1;let t=(f,v)=>{let x=e.createShader(f);return x?(e.shaderSource(x,v),e.compileShader(x),e.getShaderParameter(x,e.COMPILE_STATUS)?x:(e.deleteShader(x),null)):null},i=t(e.VERTEX_SHADER,mu),n=t(e.FRAGMENT_SHADER,bu);if(!i||!n)return i&&e.deleteShader(i),n&&e.deleteShader(n),!1;let r=e.createProgram();if(!r)return e.deleteShader(i),e.deleteShader(n),!1;if(e.attachShader(r,i),e.attachShader(r,n),e.linkProgram(r),e.deleteShader(i),e.deleteShader(n),!e.getProgramParameter(r,e.LINK_STATUS))return e.deleteProgram(r),!1;let o=e.createVertexArray(),s=e.createBuffer(),c=e.createBuffer();if(!o||!s||!c)return o&&e.deleteVertexArray(o),s&&e.deleteBuffer(s),c&&e.deleteBuffer(c),e.deleteProgram(r),!1;e.bindVertexArray(o),e.bindBuffer(e.ARRAY_BUFFER,s),e.bufferData(e.ARRAY_BUFFER,new Float32Array([0,0,1,0,0,1,1,1]),e.STATIC_DRAW),e.enableVertexAttribArray(0),e.vertexAttribPointer(0,2,e.FLOAT,!1,0,0),e.vertexAttribDivisor(0,0),e.bindBuffer(e.ARRAY_BUFFER,c),e.bufferData(e.ARRAY_BUFFER,this.instanceData.byteLength,e.STREAM_DRAW);let l=Wn*4;for(let f=1;f<=4;f++)e.enableVertexAttribArray(f),e.vertexAttribPointer(f,4,e.FLOAT,!1,l,(f-1)*16),e.vertexAttribDivisor(f,1);e.bindVertexArray(null),e.bindBuffer(e.ARRAY_BUFFER,null),e.useProgram(r),this.uCamera=e.getUniformLocation(r,"u_camera"),this.uViewport=e.getUniformLocation(r,"u_viewport"),this.uTex=e.getUniformLocation(r,"u_tex[0]");let d=new Int32Array(Un);for(let f=0;f<Un;f++)d[f]=f;e.uniform1iv(this.uTex,d);let h=e.createTexture();return h&&(e.activeTexture(e.TEXTURE0),e.bindTexture(e.TEXTURE_2D,h),e.texParameteri(e.TEXTURE_2D,e.TEXTURE_MIN_FILTER,e.NEAREST),e.texParameteri(e.TEXTURE_2D,e.TEXTURE_MAG_FILTER,e.NEAREST),e.texParameteri(e.TEXTURE_2D,e.TEXTURE_WRAP_S,e.CLAMP_TO_EDGE),e.texParameteri(e.TEXTURE_2D,e.TEXTURE_WRAP_T,e.CLAMP_TO_EDGE),e.texImage2D(e.TEXTURE_2D,0,e.RGBA,1,1,0,e.RGBA,e.UNSIGNED_BYTE,new Uint8Array([255,255,255,255]))),this.whiteTex=h,e.disable(e.DEPTH_TEST),e.disable(e.CULL_FACE),e.enable(e.BLEND),e.blendEquation(e.FUNC_ADD),e.blendFuncSeparate(e.SRC_ALPHA,e.ONE_MINUS_SRC_ALPHA,e.ONE,e.ONE_MINUS_SRC_ALPHA),this.gl=e,this.program=r,this.vao=o,this.quadVbo=s,this.instanceVbo=c,!0}cssSize(){if(typeof this._canvas.getBoundingClientRect=="function"){let i=this._canvas.getBoundingClientRect();if(i&&i.width>0&&i.height>0)return{left:i.left,top:i.top,width:i.width,height:i.height}}let e=this._canvas.clientWidth||this._canvas.width||1,t=this._canvas.clientHeight||this._canvas.height||1;return{left:0,top:0,width:e,height:t}}sizeCanvas(){let e=this.cssSize(),t=this._canvas.ownerDocument?.defaultView?.devicePixelRatio||(typeof window<"u"?window.devicePixelRatio:0)||1,i=Math.min(Math.max(1,t),8192/Math.max(1,e.width,e.height),Math.sqrt(16e6/Math.max(1,e.width*e.height))),n=Math.max(1,Math.round(e.width*i)),r=Math.max(1,Math.round(e.height*i));return this._canvas.width!==n&&(this._canvas.width=n),this._canvas.height!==r&&(this._canvas.height=r),{cssW:e.width,cssH:e.height,backingW:n,backingH:r,dpr:n/Math.max(1,e.width)}}screenToTile(e,t,i){let{left:n,top:r,width:o,height:s}=this.cssSize(),c=Math.max(1,i.zoom),l=e-n,d=t-r,h=i.x+(l-o*.5)/c,f=i.y-(d-s*.5)/c;return{x:Math.floor(h+.5)||0,y:Math.ceil(f-.5)||0}}tileToScreen(e,t,i){let{width:n,height:r}=this.cssSize(),o=Math.max(1,i.zoom),s=n*.5+(e-i.x-.5)*o,c=r*.5+(i.y-t-.5)*o;return{left:s,top:c,size:o}}invalidateAll(){this.sceneCache=void 0,this._atlas.beginViewport?.(""),this.drawList.length=0,this.lastMinimap=void 0,this.minimapCache=null}deleteTextureForSource(e){let t=this.textures.get(e);t&&(this.instanceCount&&this.batchTextures.includes(t.tex)&&this.flushGLBatch(),this.textures.delete(e),this.gl&&!this.gl.isContextLost()&&this.gl.deleteTexture(t.tex))}getOrUploadTexture(e,t){let i=this.gl;if(!i||this.contextLost)return null;let n=this.textures.get(e);if(n){if(n.filterLinear!==t){i.activeTexture(i.TEXTURE0),i.bindTexture(i.TEXTURE_2D,n.tex);let r=t?i.LINEAR:i.NEAREST;i.texParameteri(i.TEXTURE_2D,i.TEXTURE_MIN_FILTER,r),i.texParameteri(i.TEXTURE_2D,i.TEXTURE_MAG_FILTER,r),n.filterLinear=t}}else{this.textures.size>=2048&&this.deleteTextureForSource(this.textures.keys().next().value);let r=i.createTexture();if(!r)return null;let o=gu(e);i.activeTexture(i.TEXTURE0),i.bindTexture(i.TEXTURE_2D,r),i.pixelStorei(i.UNPACK_FLIP_Y_WEBGL,!1),i.pixelStorei(i.UNPACK_PREMULTIPLY_ALPHA_WEBGL,!1);let s=t?i.LINEAR:i.NEAREST;i.texParameteri(i.TEXTURE_2D,i.TEXTURE_MIN_FILTER,s),i.texParameteri(i.TEXTURE_2D,i.TEXTURE_MAG_FILTER,s),i.texParameteri(i.TEXTURE_2D,i.TEXTURE_WRAP_S,i.CLAMP_TO_EDGE),i.texParameteri(i.TEXTURE_2D,i.TEXTURE_WRAP_T,i.CLAMP_TO_EDGE),i.texImage2D(i.TEXTURE_2D,0,i.RGBA,i.RGBA,i.UNSIGNED_BYTE,e),n={tex:r,width:o.w,height:o.h,filterLinear:t},this.textures.set(e,n)}return n}flushGLBatch(){let e=this.gl;if(!(!e||this.instanceCount===0)){for(let t=0;t<Un;t++)e.activeTexture(e.TEXTURE0+t),e.bindTexture(e.TEXTURE_2D,t<this.batchTextures.length?this.batchTextures[t]:this.whiteTex);e.bindBuffer(e.ARRAY_BUFFER,this.instanceVbo),e.bufferData(e.ARRAY_BUFFER,this.instanceData.byteLength,e.STREAM_DRAW),e.bufferSubData(e.ARRAY_BUFFER,0,this.instanceData,0,this.instanceCount*Wn),e.drawArraysInstanced(e.TRIANGLE_STRIP,0,4,this.instanceCount),this.instanceCount=0,this.batchTextures.length=0}}pushGLSolid(e,t,i,n,r,o,s){this.instanceCount>=Na&&this.flushGLBatch();let c=this.instanceCount*Wn,l=this.instanceData;l[c]=e,l[c+1]=t,l[c+2]=i,l[c+3]=n,l[c+4]=r,l[c+5]=o,l[c+6]=-1,l[c+7]=0,l[c+8]=0,l[c+9]=0,l[c+10]=1,l[c+11]=1,l[c+12]=s[0],l[c+13]=s[1],l[c+14]=s[2],l[c+15]=s[3],this.instanceCount++}pushGLSprite(e,t,i,n,r,o,s,c){let l=this.getOrUploadTexture(s.source,this.currentLinearFilter);if(!l)return;let d=this.batchTextures.indexOf(l.tex);d<0&&(this.batchTextures.length>=Un&&this.flushGLBatch(),d=this.batchTextures.length,this.batchTextures.push(l.tex)),this.instanceCount>=Na&&(this.flushGLBatch(),d=0,this.batchTextures.push(l.tex));let h=s.u0??s.sx/l.width,f=s.v0??s.sy/l.height,v=s.u1??(s.sx+s.sw)/l.width,x=s.v1??(s.sy+s.sh)/l.height;if(this.currentLinearFilter&&(s.sw<l.width||s.sh<l.height)){let g=Math.min(.5/l.width,(v-h)*.25),T=Math.min(.5/l.height,(x-f)*.25);h+=g,v-=g,f+=T,x-=T}let k=this.instanceCount*Wn,P=this.instanceData;P[k]=e,P[k+1]=t,P[k+2]=i,P[k+3]=n,P[k+4]=r,P[k+5]=o,P[k+6]=d,P[k+7]=0,P[k+8]=h,P[k+9]=f,P[k+10]=v,P[k+11]=x,P[k+12]=c[0],P[k+13]=c[1],P[k+14]=c[2],P[k+15]=c[3],this.instanceCount++}resolveSmoothedSprites(e,t,i,n,r){let o=li(r.icon)?void 0:this._atlas.getIndex();if(!r.gagsConfig&&r.icon){let s=Qo(e,t,i,n,o);if(s&&s.length>0){if(s.length===1){let c=s[0],l=this._atlas.hasSheetState(r.icon,c.state);if(l===!0)return[{sprite:this._atlas.getSprite({...r,state:c.state,dir:c.dir}),dx:c.dx??0,dy:c.dy??0}];if(l===!1){let d=fu.exec(c.state);if(d){let h=Number(d[2]),f=h&15;if(f!==h){let v=`${d[1]}-${f}`;if(this._atlas.hasSheetState(r.icon,v)===!0)return[{sprite:this._atlas.getSprite({...r,state:v,dir:c.dir}),dx:c.dx??0,dy:c.dy??0}]}}}}else if(this._atlas.hasSheetState(r.icon,s[0].state)===!0)return s.map(l=>({sprite:this._atlas.getSprite({...r,state:l.state,dir:l.dir}),dx:l.dx??0,dy:l.dy??0}))}}return[{sprite:this._atlas.getSprite(r),dx:0,dy:0}]}getAreaLabelTexture(e){let t=this.areaLabels.get(e);if(t)return t;let i=this._canvas.ownerDocument;if(!i||typeof i.createElement!="function")return null;let n=i.createElement("canvas"),r=n.getContext("2d");if(!r)return null;let o=vu(e);r.font="600 11px ui-monospace, SFMono-Regular, Menlo, monospace";let s=Math.ceil(r.measureText(o).width),c=Math.min(220,Math.max(36,s+14)),l=18;if(n.width=c,n.height=l,r.fillStyle="rgba(8, 16, 28, 0.78)",r.fillRect(0,0,c,l),r.strokeStyle=el(on(e,.85)),r.lineWidth=1,r.strokeRect(.5,.5,c-1,l-1),r.font="600 11px ui-monospace, SFMono-Regular, Menlo, monospace",r.fillStyle="#eef6ff",r.textBaseline="middle",r.textAlign="center",r.fillText(o,c*.5,l*.5+.5,c-8),this.areaLabels.size>=256){let h=this.areaLabels.keys().next().value;this.deleteTextureForSource(this.areaLabels.get(h).canvas),this.areaLabels.delete(h)}let d={canvas:n,width:c,height:l};return this.areaLabels.set(e,d),d}render(e,t){if(this.disposed||this.contextLost)return;let i=e.consumeDirty?.(),{camera:n}=t;if(!(n.zoom>0))return;let r=this.sizeCanvas(),{cssW:o,cssH:s,backingW:c,backingH:l,dpr:d}=r,h=Math.max(1,n.zoom),f=h*d,v=f/32,x=o/h*.5,k=s/h*.5,P=Math.max(1,Math.floor(n.x-x)-2),g=Math.min(e.width,Math.ceil(n.x+x)+2),T=Math.max(1,Math.floor(n.y-k)-2),L=Math.min(e.height,Math.ceil(n.y+k)+2),y=JSON.stringify([e.revision,e.width,e.height,e.z,P,g,T,L,t.multiZPreview,n.zoom>=10,t.filter]);if(i==="all"||i?.size||this.sceneCache?.source!==e||this.sceneCache.key!==y){this._atlas.beginViewport?.(y);let E=this.buildDrawList(e,t,P,g,T,L);this.sceneCache={source:e,key:y,...E}}let{areaGrid:w,areaCentroids:_}=this.sceneCache,M=this.drawList,C={source:e,opts:t,minX:P,maxX:g,minY:T,maxY:L,tilePx:f,iconScale:v,dpr:d,backingW:c,backingH:l,areaGrid:w,areaCentroids:_};return this.backend==="webgl2"&&this.gl&&this.program&&this.vao?this.renderWebGL2(M,C):this.ctx2d&&this.renderCanvas2D(M,C),r}buildDrawList(e,t,i,n,r,o){let{filter:s,camera:c}=t,l=this._atlas.getIndex(),d=this.drawList,h=new Map;d.length=0;let f=(s.areaTint||s.areaLabels)&&s.visible.area,v=f?new Map:null,x=s.areaLabels&&s.visible.area&&c.zoom>=10?new Map:null,k=(M,C,E,N,B,O,Z,re)=>{for(let ae=0;ae<N.length;ae++){let ee=N[ae],ye=sn(l,ee.path),Ce=di(ee,ye);if(Ce==="area"){if(re&&f&&mt(ee,s,ye)){let oe=(E-1)*e.width+(C-1);if(v.set(oe,ee.path),x&&!Wa(ee.path)){let te=x.get(ee.path);te||(te={sx:0,sy:0,count:0},x.set(ee.path,te)),te.sx+=C,te.sy+=E,te.count++}}continue}if(Z&&Ce==="turf"&&rl(ee.path)||!mt(ee,s,ye))continue;h.has(ee)||h.set(ee,this._atlas.resolveVisual(ee));let ue=h.get(ee);if(ue){if(ue.color[3]<=.002)continue;let oe=this.resolveSmoothedSprites(M,C,E,ee,ue),te=O?Fa(ue.color,O):ue.color,X=!1;for(let K=0;K<oe.length;K++){let se=oe[K];se.sprite&&(X=!0,d.push({zOffset:B,plane:ue.plane,layer:ue.layer,y:E,stackIndex:ae,x:C,widthPx:se.sprite.width,heightPx:se.sprite.height,pixelOffX:ue.pixelX+se.dx,pixelOffY:ue.pixelY+se.dy,sprite:se.sprite,matrix:ue.matrix,color:te}))}if(!X){let K=Za(Ce),se=Ar(Ce,ee.path);d.push({zOffset:B,plane:ue.plane,layer:ue.layer,y:E,stackIndex:ae,x:C,widthPx:K.w,heightPx:K.h,pixelOffX:K.ox,pixelOffY:K.oy,color:O?Fa(se,O):se})}}else{let oe=Za(Ce),te=Ar(Ce,ee.path);d.push({zOffset:B,plane:ye?.plane??0,layer:ye?.layer??il(Ce),y:E,stackIndex:ae,x:C,widthPx:oe.w,heightPx:oe.h,pixelOffX:oe.ox,pixelOffY:oe.oy,color:O?Fa(te,O):te})}}},P=!!(t.multiZPreview&&e.z>1&&typeof e.hasZLoaded=="function"),g=e.z-1,T=e.z-2,L=P&&e.hasZLoaded(g),y=P&&T>=1&&e.hasZLoaded(T),w=L?{width:e.width,height:e.height,z:g,revision:e.revision,getStack:(M,C)=>e.getStack(M,C,g)}:null,_=y?{width:e.width,height:e.height,z:T,revision:e.revision,getStack:(M,C)=>e.getStack(M,C,T)}:null;for(let M=r;M<=o;M++)for(let C=i;C<=n;C++){let E=e.getStack(C,M);if(!E||E.length===0)continue;let N=!1;if(L&&tl(E)){let B=e.getStack(C,M,g);if(B&&B.length>0){N=!0;let O=!1;if(y&&tl(B)){let Z=e.getStack(C,M,T);Z&&Z.length>0&&(O=!0,k(_,C,M,Z,-2,xu,!1,!1))}k(w,C,M,B,-1,yu,O,!1)}}k(e,C,M,E,0,null,N,!0)}return d.sort((M,C)=>M.zOffset-C.zOffset||M.plane-C.plane||M.layer-C.layer||C.y-M.y||M.stackIndex-C.stackIndex),{areaGrid:v,areaCentroids:x}}renderWebGL2(e,t){let i=this.gl,{opts:n,tilePx:r,iconScale:o,backingW:s,backingH:c}=t,{camera:l}=n;i.viewport(0,0,s,c),n.neutral?i.clearColor(.063,.063,.063,1):n.lightTheme?i.clearColor(.84,.88,.93,1):i.clearColor(.03,.06,.11,1),i.clear(i.COLOR_BUFFER_BIT),i.useProgram(this.program),i.bindVertexArray(this.vao),i.uniform4f(this.uCamera,l.x,l.y,r,o),i.uniform2f(this.uViewport,s,c),this.currentLinearFilter=r<12,this.instanceCount=0,this.batchTextures.length=0;for(let d=0;d<e.length;d++){let h=e[d];if(h.sprite){let f=h.matrix?this.variant(h.sprite,h.matrix):h.sprite;this.pushGLSprite(h.x,h.y,h.widthPx,h.heightPx,h.pixelOffX,h.pixelOffY,f,h.color)}else this.pushGLSolid(h.x,h.y,h.widthPx,h.heightPx,h.pixelOffX,h.pixelOffY,h.color)}this.emitOverlays(t,{solid:(d,h,f,v,x,k,P)=>this.pushGLSolid(d,h,f,v,x,k,P),sprite:(d,h,f,v,x,k,P,g)=>this.pushGLSprite(d,h,f,v,x,k,P,g)}),this.flushGLBatch(),i.bindVertexArray(null)}variant(e,t){let i=this.spriteIds.get(e);i===void 0&&this.spriteIds.set(e,i=++this.nextSpriteId);let n=i+":"+t.join(","),r=this.variants.get(n);if(r)return r;let{sw:o,sh:s}=e,c=o*s,l=4*1024*1024;if(c<=0||c>l)return e;let d=this._canvas.ownerDocument?.createElement("canvas");if(!d)return e;d.width=o,d.height=s;let h=d.getContext("2d",{willReadFrequently:!0});if(!h)return e;h.drawImage(e.source,e.sx,e.sy,o,s,0,0,o,s);let f=h.getImageData(0,0,o,s);for(Us(f.data,t),h.putImageData(f,0,0);this.variants.size>=512||this.variantPixels+c>l;){let x=this.variants.keys().next().value,k=this.variants.get(x);this.deleteTextureForSource(k.source),this.variants.delete(x),this.variantPixels-=k.sw*k.sh}let v={source:d,sx:0,sy:0,sw:o,sh:s,width:e.width,height:e.height};return this.variants.set(n,v),this.variantPixels+=c,v}drawTintedCanvas2D(e,t,i,n,r,o,s){let[c,l,d,h]=i;if(h<=.002)return;if(c!==1||l!==1||d!==1){let v=this.lastTint;if(v?.sprite===t&&v.r===c&&v.g===l&&v.b===d)t=v.result;else{let x=this.variant(t,[c,0,0,0,0,l,0,0,0,0,d,0,0,0,0,1,0,0,0,0]);this.lastTint={sprite:t,r:c,g:l,b:d,result:x},t=x}}let f=e.globalAlpha;e.globalAlpha=h,e.drawImage(t.source,t.sx,t.sy,t.sw,t.sh,n,r,o,s),e.globalAlpha=f}renderCanvas2D(e,t){let i=this.ctx2d,{opts:n,tilePx:r,iconScale:o,backingW:s,backingH:c}=t,{camera:l}=n;i.save(),i.imageSmoothingEnabled=r<12,i.fillStyle=n.neutral?"#101010":n.lightTheme?"#d6e0ed":"#08101c",i.fillRect(0,0,s,c);let d=(f,v,x,k,P,g,T)=>{if(T[3]<=.002)return;let L=s*.5+(f-l.x-.5)*r,y=c*.5+(l.y-v+.5)*r,w=x*o,_=k*o,M=L+P*o,C=y-g*o-_;i.fillStyle=el(T),i.fillRect(M,C,w,_)},h=(f,v,x,k,P,g,T,L)=>{let y=s*.5+(f-l.x-.5)*r,w=c*.5+(l.y-v+.5)*r,_=x*o,M=k*o,C=y+P*o,E=w-g*o-M,N=Math.round(C),B=Math.round(E);this.drawTintedCanvas2D(i,T,L,N,B,Math.round(C+_)-N,Math.round(E+M)-B)};for(let f=0;f<e.length;f++){let v=e[f];if(v.sprite){let x=v.matrix?this.variant(v.sprite,v.matrix):v.sprite;h(v.x,v.y,v.widthPx,v.heightPx,v.pixelOffX,v.pixelOffY,x,v.color)}else d(v.x,v.y,v.widthPx,v.heightPx,v.pixelOffX,v.pixelOffY,v.color)}this.emitOverlays(t,{solid:d,sprite:h}),i.restore()}emitOverlays(e,t){let{source:i,opts:n,minX:r,maxX:o,minY:s,maxY:c,iconScale:l,dpr:d,areaGrid:h,areaCentroids:f}=e,{camera:v,filter:x}=n,k=d/Math.max(.01,l),P=1/Math.max(.01,l),g=(y,w,_,M,C,E)=>{let N=_*32,B=M*32,O=C;t.solid(y,w,N,O,0,0,E),t.solid(y,w,N,O,0,B-O,E),t.solid(y,w,O,B,0,0,E),t.solid(y,w,O,B,N-O,0,E)},T=(y,w,_,M)=>{let C=Math.min(12,8*k+_);for(let[E,N]of[[0,0],[1,0],[0,1],[1,1]])t.solid(y,w,C,_,E*(32-C),N*(32-_),M),t.solid(y,w,_,C,E*(32-_),N*(32-C),M)},L=(y,w,_,M,C,E,N)=>{let B=_*32,O=M*32,Z=C,re=E*2;for(let ae=0;ae<B;ae+=re){let ee=Math.min(E,B-ae);t.solid(y,w,ee,Z,ae,0,N),t.solid(y,w,ee,Z,ae,O-Z,N)}for(let ae=0;ae<O;ae+=re){let ee=Math.min(E,O-ae);t.solid(y,w,Z,ee,0,ae,N),t.solid(y,w,Z,ee,B-Z,ae,N)}};if(x.areaTint&&h&&h.size>0){let y=Math.max(1.5*k,1.5);for(let[w,_]of h){let M=w%i.width+1,C=Math.floor(w/i.width)+1,E=Wa(_);if(t.solid(M,C,32,32,0,0,on(_,E?.08:.26)),!E){let N=on(_,.85),B=C<i.height&&h.get(w+i.width)===_,O=C>1&&h.get(w-i.width)===_,Z=M<i.width&&h.get(w+1)===_,re=M>1&&h.get(w-1)===_;B||t.solid(M,C,32,y,0,32-y,N),O||t.solid(M,C,32,y,0,0,N),Z||t.solid(M,C,y,32,32-y,0,N),re||t.solid(M,C,y,32,0,0,N)}}}if(n.grid&&v.zoom>=8&&r<=o&&s<=c){let y=n.neutral?[0,0,0,.34]:n.lightTheme?[.12,.18,.28,.18]:[.62,.9,1,.16],w=P,_=(o-r+1)*32,M=(c-s+1)*32;for(let C=r;C<=o+1;C++)t.solid(C,s,w,M,0,0,y);for(let C=s;C<=c+1;C++)t.solid(r,C,_,w,0,0,y)}if(i.width>0&&i.height>0&&g(1,1,i.width,i.height,Math.max(1.5*k,1),n.neutral?[.45,.45,.45,1]:[.36,.74,.94,.56]),i.diffTiles&&i.diffTiles.size>0){let y=Math.max(1.5*k,1.5);for(let w of i.diffTiles){let _=w%i.width+1,M=Math.floor(w/i.width)+1;if(!(_<r||_>o||M<s||M>c)){if(n.neutral){g(_,M,1,1,y,[.94,.7,.29,.95]);continue}t.solid(_,M,32,32,0,0,[.14,.88,.78,.26]),g(_,M,1,1,y,[.32,.98,.88,.88])}}}if(i.searchHighlights&&i.searchHighlights.size>0){let y=Math.max(2*k,2);for(let w of i.searchHighlights){let _=w%i.width+1,M=Math.floor(w/i.width)+1;if(!(_<r||_>o||M<s||M>c)){if(n.neutral){g(_,M,1,1,y,[1,.45,.92,1]);continue}t.solid(_,M,32,32,0,0,[.96,.28,.86,.28]),g(_,M,1,1,y,[1,.84,.24,.96])}}}if(i.lintHighlights&&i.lintHighlights.size>0){let y=Math.max(1.5*k,1.5);for(let[w,_]of i.lintHighlights){let M=w%i.width+1,C=Math.floor(w/i.width)+1;if(M<r||M>o||C<s||C>c)continue;let E=ku(_);t.solid(M,C,32,32,0,0,[E[0],E[1],E[2],.2]),g(M,C,1,1,y,E),t.solid(M,C,9,9,22,22,[.04,.07,.12,.9]),t.solid(M,C,7,7,23,23,E)}}if(f&&f.size>0)for(let[y,w]of f){if(w.count===0)continue;let _=this.getAreaLabelTexture(y);if(!_)continue;let M=w.sx/w.count,C=w.sy/w.count,E=_.width*k,N=_.height*k,B={source:_.canvas,sx:0,sy:0,sw:_.width,sh:_.height,width:_.width,height:_.height,u0:0,v0:0,u1:1,v1:1};t.sprite(M,C,E,N,16-E*.5,16-N*.5,B,[1,1,1,.96])}if(n.ghost&&n.ghost.points.length>0&&this.emitGhostPreview(n.ghost,e,t,g),n.neutral&&n.selection&&n.selection.width>0&&n.selection.height>0){let y=n.selection;y.width*y.height>1&&t.solid(y.x,y.y,y.width*32,y.height*32,0,0,[.25,.51,1,.12]),g(y.x,y.y,y.width,y.height,4*k,[.04,.1,.22,1]),g(y.x,y.y,y.width,y.height,3*k,[.25,.51,1,1])}else if(n.selection&&n.selection.width>0&&n.selection.height>0){let y=n.selection;t.solid(y.x,y.y,y.width*32,y.height*32,0,0,[.34,.8,1,.14]);let w=Math.max(3*k,2.5),_=Math.max(1.5*k,1.5);g(y.x,y.y,y.width,y.height,w,[.03,.08,.14,.85]),L(y.x,y.y,y.width,y.height,_,Math.max(6*k,4),[.46,.94,1,.98])}if(n.hover){let y=n.hover;if(y.x>=r&&y.x<=o&&y.y>=s&&y.y<=c){let w=wu(y.color);if(n.neutral)T(y.x,y.y,4*k,[0,0,0,.8]),T(y.x,y.y,2*k,y.color==="pick"||y.color==="delete"?w:[1,1,1,1]);else{let _=Math.max(3*k,2.5),M=Math.max(1.5*k,1.5);g(y.x,y.y,1,1,_,[.03,.08,.14,.85]),g(y.x,y.y,1,1,M,w);let C=Math.max(4*k,4);t.solid(y.x,y.y,C,C,-C*.25,-C*.25,w),t.solid(y.x,y.y,C,C,32-C*.75,-C*.25,w),t.solid(y.x,y.y,C,C,-C*.25,32-C*.75,w),t.solid(y.x,y.y,C,C,32-C*.75,32-C*.75,w)}}}i.player&&this.emitPlayerMarker(i.player,t)}emitGhostPreview(e,t,i,n){let{minX:r,maxX:o,minY:s,maxY:c,iconScale:l,dpr:d}=t,h=d/Math.max(.01,l),f=Math.max(1.5*h,1.5),v=e.valid?[.58,1,.72,.72]:[1,.44,.46,.72],x=e.valid?[.24,.94,.56,.2]:[.96,.24,.3,.26],k=e.valid?[.4,1,.66,.94]:[1,.44,.48,.96],P=(g,T,L)=>{if(g<r||g>o||T<s||T>c)return;let y=[];for(let w=0;w<L.length;w++){let _=L[w];if(_.kind==="area")continue;let M=this._atlas.resolveVisual(_);if(M){let B=this._atlas.getSprite(M);if(B){y.push({zOffset:0,plane:M.plane,layer:M.layer,y:T,stackIndex:w,x:g,widthPx:B.width,heightPx:B.height,pixelOffX:M.pixelX,pixelOffY:M.pixelY,sprite:B,matrix:M.matrix,color:[M.color[0]*v[0],M.color[1]*v[1],M.color[2]*v[2],M.color[3]*v[3]]});continue}}let C=di(_),E=Za(C),N=Ar(C,_.path);y.push({zOffset:0,plane:M?.plane??0,layer:M?.layer??il(C),y:T,stackIndex:w,x:g,widthPx:E.w,heightPx:E.h,pixelOffX:E.ox,pixelOffY:E.oy,color:[N[0]*v[0],N[1]*v[1],N[2]*v[2],.65]})}y.sort((w,_)=>w.plane-_.plane||w.layer-_.layer||w.stackIndex-_.stackIndex);for(let w=0;w<y.length;w++){let _=y[w];if(_.sprite){let M=_.matrix?this.variant(_.sprite,_.matrix):_.sprite;i.sprite(_.x,_.y,_.widthPx,_.heightPx,_.pixelOffX,_.pixelOffY,M,_.color)}else i.solid(_.x,_.y,_.widthPx,_.heightPx,_.pixelOffX,_.pixelOffY,_.color)}};if(e.block&&e.block.width>0&&e.block.height>0){let{width:g,height:T,tiles:L}=e.block;for(let y of e.points){for(let w=0;w<T;w++)for(let _=0;_<g;_++){let M=L[w*g+_],C=y.x+_,E=y.y+w;C<r||C>o||E<s||E>c||(M&&M.length>0&&P(C,E,M),i.solid(C,E,32,32,0,0,x))}n(y.x,y.y,g,T,f*1.4,k)}return}for(let g of e.points)if(!(g.x<r||g.x>o||g.y<s||g.y>c)){if(e.mode==="erase"){i.solid(g.x,g.y,32,32,0,0,[.95,.24,.34,.34]);for(let T=0;T<6;T++){let L=6+T*3.2;i.solid(g.x,g.y,4,4,L,L,[1,.78,.74,.92]),i.solid(g.x,g.y,4,4,28-L,L,[1,.78,.74,.92])}n(g.x,g.y,1,1,f,[1,.45,.52,.95]);continue}e.prefabs&&e.prefabs.length>0&&P(g.x,g.y,e.prefabs),i.solid(g.x,g.y,32,32,0,0,x),n(g.x,g.y,1,1,f,k)}}emitPlayerMarker(e,t){let{x:i,y:n,dir:r}=e;t.solid(i,n,18,18,7,7,[.03,.09,.16,.92]),t.solid(i,n,12,12,10,10,[.24,.95,.88,.98]),t.solid(i,n,6,6,13,13,[1,.9,.42,1]);let o=0,s=0;r&1&&(s+=1),r&2&&(s-=1),r&4&&(o+=1),r&8&&(o-=1),o===0&&s===0&&(s=-1),t.solid(i,n,8,8,12+o*10,12+s*10,[.03,.09,.16,.95]),t.solid(i,n,6,6,13+o*10,13+s*10,[1,.86,.3,1])}renderMinimap(e,t,i,n,r,o=!1){if(this.disposed||t.width<=0||t.height<=0)return;let s=e.getContext("2d");if(!s)return;let c=e.width||e.clientWidth||180,l=e.height||e.clientHeight||180;e.width!==c&&(e.width=c),e.height!==l&&(e.height=l);let d=!this.minimapCache||this.minimapCache.source!==t||this.minimapCache.width!==t.width||this.minimapCache.height!==t.height||this.minimapCache.z!==t.z||this.minimapCache.revision!==t.revision||this.minimapCache.neutral!==o,h=[c,l,n,r,i.x,i.y,i.zoom,t.player?.x,t.player?.y].join(":");if(!d&&this.lastMinimap?.target===e&&this.lastMinimap.key===h)return;if(this.lastMinimap={target:e,key:h},d){let C=e.ownerDocument??this._canvas.ownerDocument,E=this.minimapCache?.canvas;if(!E&&C&&typeof C.createElement=="function"&&(E=C.createElement("canvas")),E){E.width=t.width,E.height=t.height;let N=E.getContext("2d");if(N&&typeof N.createImageData=="function"){let B=N.createImageData(t.width,t.height),O=B.data;for(let Z=1;Z<=t.height;Z++){let ae=(t.height-Z)*t.width;for(let ee=1;ee<=t.width;ee++){let ye=nl(t.getStack(ee,Z),o),Ce=(ae+(ee-1))*4;O[Ce]=ye[0],O[Ce+1]=ye[1],O[Ce+2]=ye[2],O[Ce+3]=ye[3]}}N.putImageData(B,0,0),this.minimapCache={source:t,canvas:E,width:t.width,height:t.height,z:t.z,revision:t.revision,neutral:o}}}}s.save(),s.fillStyle=o?"#0e0e0e":"#050b14",s.fillRect(0,0,c,l);let f=Math.min(c/t.width,l/t.height),v=t.width*f,x=t.height*f,k=(c-v)*.5,P=(l-x)*.5;if(s.imageSmoothingEnabled=!1,this.minimapCache)s.drawImage(this.minimapCache.canvas,k,P,v,x);else for(let C=1;C<=t.height;C++){let E=t.height-C;for(let N=1;N<=t.width;N++){let B=nl(t.getStack(N,C),o);s.fillStyle=`rgb(${B[0]},${B[1]},${B[2]})`,s.fillRect(k+(N-1)*f,P+E*f,Math.ceil(f),Math.ceil(f))}}if(s.strokeStyle=o?"transparent":"rgba(110, 199, 232, 0.35)",s.lineWidth=1,s.strokeRect(k+.5,P+.5,v-1,x-1),t.player){let C=k+(t.player.x-.5)*f,E=P+(t.height-t.player.y+.5)*f;s.fillStyle="#ffe066",s.fillRect(C-2,E-2,4,4)}let g=Math.max(1,i.zoom),T=Math.max(1,n/g),L=Math.max(1,r/g),y=k+(i.x-.5-T*.5)*f,w=P+(t.height-i.y+.5-L*.5)*f,_=T*f,M=L*f;s.fillStyle=o?"transparent":"rgba(92, 242, 255, 0.14)",s.fillRect(y,w,_,M),s.strokeStyle=o?"#5c94ff":"#5cf2ff",s.lineWidth=1.5,s.strokeRect(y,w,_,M),s.restore()}dispose(){if(this.disposed)return;this.disposed=!0,this.unsubscribeEvict&&(this.unsubscribeEvict(),this.unsubscribeEvict=void 0),this.onContextLostBound&&typeof this._canvas.removeEventListener=="function"&&this._canvas.removeEventListener("webglcontextlost",this.onContextLostBound),this.onContextRestoredBound&&typeof this._canvas.removeEventListener=="function"&&this._canvas.removeEventListener("webglcontextrestored",this.onContextRestoredBound);let e=this.gl;if(e&&!e.isContextLost()){for(let t of this.textures.values())e.deleteTexture(t.tex);this.whiteTex&&e.deleteTexture(this.whiteTex),this.quadVbo&&e.deleteBuffer(this.quadVbo),this.instanceVbo&&e.deleteBuffer(this.instanceVbo),this.vao&&e.deleteVertexArray(this.vao),this.program&&e.deleteProgram(this.program)}this.textures.clear(),this.batchTextures.length=0,this.drawList.length=0,this.areaLabels.clear(),this.minimapCache=null,this.lastMinimap=void 0,this.unwatch?.(),this.sceneCache=void 0,this.variants.clear(),this.lastTint=void 0,this.gl=null,this.ctx2d=null,this.program=null,this.vao=null,this.quadVbo=null,this.instanceVbo=null,this.whiteTex=null}};var Tu=`station|曙光站|Dawn Station|曙光站|暁ステーション|새벽 기지|Станция «Заря»|Estación Aurora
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
dragPanelTip|拖动移动位置，双击复位|Drag to move, double-click to reset|拖曳移動位置，雙擊復位|ドラッグで移動、ダブルクリックで位置をリセット|드래그하여 이동, 더블클릭으로 위치 초기화|Перетащите для перемещения, двойной щелчок — сброс|Arrastra para mover, doble clic para restablecer`,Pu=new Map(Tu.split(`
`).map(a=>{let[e,...t]=a.split("|");return[e,t]}));function b(a){let e=["zh-Hans","en","zh-Hant","ja","ko","ru","es"].indexOf(document.documentElement.lang),t=Pu.get(a);return t?.[e]||t?.[e===2?0:1]||t?.[0]||R(a)}var Lu=30,al=8,sl="dmrun.world2.favorites",ol="dmrun.world2.recent",ll=60,Nr=["/turf","/obj","/mob","/area"];function cn(a,e,t,i){let n=a.width||24,r=a.getContext("2d");if(!r)return;if(r.clearRect(0,0,n,n),r.imageSmoothingEnabled=!1,e&&e.sw>0&&e.sh>0){let l=Math.min(n/e.sw,n/e.sh),d=Math.max(1,Math.round(e.sw*l)),h=Math.max(1,Math.round(e.sh*l)),f=Math.floor((n-d)/2),v=Math.floor((n-h)/2);try{r.drawImage(e.source,e.sx,e.sy,e.sw,e.sh,f,v,d,h);return}catch{}}let o=i?.kind??bt(t),s=o==="area"?Vn(t,.55):o==="turf"?t.includes("wall")||t.includes("closed")?"#4a5c72":t.includes("space")?"#0b1424":"#2f4a5c":o==="mob"?"#7b4e8d":t.includes("cable")?"#d9822b":t.includes("pipe")||t.includes("atmospherics")?"#3694c9":t.includes("door")||t.includes("airlock")?"#4ca89b":"#3d5e7a";r.fillStyle=s,r.fillRect(2,2,n-4,n-4),r.strokeStyle="rgba(255,255,255,0.22)",r.lineWidth=1,r.strokeRect(2.5,2.5,n-5,n-5);let c=o==="turf"?"T":o==="obj"?"O":o==="mob"?"M":o==="area"?"A":"?";r.fillStyle="rgba(255,255,255,0.85)",r.font=`600 ${Math.max(9,Math.round(n*.45))}px ui-monospace, monospace`,r.textAlign="center",r.textBaseline="middle",r.fillText(c,n/2,n/2+.5)}function cl(a){try{let e=localStorage.getItem(a);if(!e)return[];let t=JSON.parse(e);return Array.isArray(t)?t.filter(i=>typeof i=="string"):[]}catch{return[]}}function dl(a,e){try{localStorage.setItem(a,JSON.stringify(Array.from(e)))}catch{}}var Fr=class{constructor(e,t,i,n){this.atlas=e;this.callbacks=t;this.look=n;this.rowHeight=n?.rowHeight??Lu,this.searchInput=le("","search"),this.searchInput.className="wb-tree-search",this.searchInput.placeholder=b("treeSearchPlaceholder"),this.searchInput.setAttribute("aria-label",b("treeSearchPlaceholder")),this.searchInput.spellcheck=!1,this.countLabel=p("span","wb-tree-count mono","0"),this.pillsRow=p("div","wb-tree-pills"),this.buildPills(),this.spacer=p("div","wb-tree-spacer"),this.content=p("div","wb-tree-items"),this.spacer.append(this.content),this.viewport=p("div","wb-tree-viewport",this.spacer),this.viewport.setAttribute("role","tree");let r=p("div","wb-tree-search-wrap",this.searchInput,this.countLabel);this.root=p("div","wb-tree-panel",r,this.pillsRow,this.viewport),this.searchInput.addEventListener("input",()=>{clearTimeout(this.searchTimer),this.searchTimer=window.setTimeout(()=>{this.query=this.searchInput.value.trim().toLowerCase(),this.recomputeVisible(),this.viewport.scrollTop=0,this.renderVisible()},90)},{signal:i}),this.viewport.addEventListener("scroll",()=>{this.scrollRaf||(this.scrollRaf=requestAnimationFrame(()=>{this.scrollRaf=0,this.renderVisible()}))},{passive:!0,signal:i});let o=new ResizeObserver(()=>this.renderVisible());o.observe(this.viewport),this.unwatchAtlas=this.atlas.watch(()=>{this.thumbRaf||(this.thumbRaf=requestAnimationFrame(()=>{this.thumbRaf=0,this.refreshVisibleThumbs()}))}),i.addEventListener("abort",()=>{clearTimeout(this.searchTimer),cancelAnimationFrame(this.scrollRaf),cancelAnimationFrame(this.thumbRaf),o.disconnect(),this.unwatchAtlas()},{once:!0})}atlas;callbacks;look;root;searchInput;countLabel;pillsRow;viewport;spacer;content;index;fallbackPaths=new Set;nodeMap=new Map;rootNodes=[];expanded=new Set(Nr);favorites=new Set(cl(sl));recent=cl(ol);category="all";query="";activePath="";rows=[];rowHeight;below=new WeakMap;scrollRaf=0;thumbRaf=0;searchTimer=0;unwatchAtlas;buildPills(){let e=[["all",b("catAll")],["turf","Turf"],["obj","Obj"],["mob","Mob"],["area","Area"],["favorites",b("catFavorites")],["recent",b("catRecent")]];this.pillsRow.replaceChildren(...e.map(([t,i])=>{let n=this.look&&(t==="favorites"||t==="recent")?this.look.mark(t):i,r=p("button","wb-pill",n);return n!==i&&(r.title=i),r.type="button",r.dataset.cat=t,r.setAttribute("aria-pressed",String(this.category===t)),r.onclick=()=>{this.category=t;for(let o of this.pillsRow.querySelectorAll("button"))o.setAttribute("aria-pressed",String(o.dataset.cat===t));this.recomputeVisible(),this.viewport.scrollTop=0,this.renderVisible()},r}))}setData(e,t){this.index=e,this.fallbackPaths=new Set(t),this.rebuildTree(),this.refreshLocale(),this.recomputeVisible(),this.renderVisible()}refreshLocale(){this.look&&(this.buildPills(),this.searchInput.placeholder=this.look.placeholder(this.index?.type_count??this.nodeMap.size),this.searchInput.setAttribute("aria-label",this.searchInput.placeholder))}find(e,t){let i=e.toLowerCase().split(/\s+/).filter(Boolean),n=i.at(-1)??"";return[...this.nodeMap.values()].filter(r=>i.every(o=>r.searchHaystack.includes(o))).map(r=>({node:r,rank:r.segment===n?0:r.segment.startsWith(n)?1:2})).sort((r,o)=>r.rank-o.rank||r.node.path.length-o.node.path.length).slice(0,t).map(({node:r})=>({path:r.path,name:r.meta?.name}))}recentPaths(){return this.recent.filter(e=>this.nodeMap.has(e))}isFavorite(e){return this.favorites.has(e)}toggleFavorite(e){this.favorites.has(e)?this.favorites.delete(e):this.favorites.add(e),dl(sl,this.favorites),this.category==="favorites"&&this.recomputeVisible(),this.renderVisible()}setActivePath(e,t=!1){if(this.activePath=e,t&&e){let i=this.recent.indexOf(e);i>=0&&this.recent.splice(i,1),this.recent.unshift(e),this.recent.length>ll&&(this.recent.length=ll),dl(ol,this.recent),this.category==="recent"&&this.recomputeVisible()}this.renderVisible()}revealPath(e){this.activePath=e;let t=this.nodeMap.get(e);if(!t)return;let i=t.parentPath;for(;i;)this.expanded.add(i),i=this.nodeMap.get(i)?.parentPath??null;let n=()=>this.rows.findIndex(o=>o.node.path===e),r=n();if(r<0){this.query="",this.searchInput.value="",this.category="all";for(let o of this.pillsRow.querySelectorAll("button"))o.setAttribute("aria-pressed",String(o.dataset.cat==="all"));this.recomputeVisible(),r=n()}else this.recomputeVisible(),r=n();if(r>=0){let o=Math.max(0,r*this.rowHeight-this.viewport.clientHeight/2+this.rowHeight/2);this.viewport.scrollTop=o}this.renderVisible()}rebuildTree(){this.nodeMap.clear();let e=new Set(Nr);if(this.index?.types)for(let i of Object.keys(this.index.types))i.startsWith("/")&&e.add(i);for(let i of this.fallbackPaths)i.startsWith("/")&&e.add(i);let t=i=>{let n=this.nodeMap.get(i);if(n)return n;let r=this.index?.types[i],o=r?.kind??bt(i),s=i.lastIndexOf("/"),c=s>=0?i.slice(s+1):i,l=null;Nr.includes(i)||(r?.parent&&r.parent.startsWith("/")&&r.parent!==i?l=r.parent:s>0&&(l=i.slice(0,s)));let d=(i+(r?.name?" "+r.name:"")+(r?.desc?" "+r.desc:"")).toLowerCase(),h={path:i,segment:c||i,kind:o,parentPath:l,meta:r,children:[],searchHaystack:d};return this.nodeMap.set(i,h),l&&t(l).children.push(h),h};for(let i of e)(i==="/turf"||i.startsWith("/turf/")||i==="/obj"||i.startsWith("/obj/")||i==="/mob"||i.startsWith("/mob/")||i==="/area"||i.startsWith("/area/"))&&t(i);for(let i of this.nodeMap.values())i.children.length>1&&i.children.sort((n,r)=>n.segment.localeCompare(r.segment));if(this.rootNodes=Nr.map(i=>this.nodeMap.get(i)).filter(i=>!!i),this.nodeMap.size<120)for(let i of this.rootNodes){this.expanded.add(i.path);for(let n of i.children)this.expanded.add(n.path)}}recomputeVisible(){let e=[],t=this.query;if(this.category==="favorites"){let i=Array.from(this.favorites).map(n=>this.nodeMap.get(n)).filter(n=>!!n&&(!t||n.searchHaystack.includes(t))).sort((n,r)=>n.path.localeCompare(r.path));for(let n of i)e.push({node:n,depth:0,hasChildren:!1,expanded:!1,flatMode:!0})}else if(this.category==="recent")for(let i of this.recent){let n=this.nodeMap.get(i);n&&(t&&!n.searchHaystack.includes(t)||e.push({node:n,depth:0,hasChildren:!1,expanded:!1,flatMode:!0}))}else if(t){let i=t.split(/\s+/).filter(Boolean),n=[];for(let r of this.nodeMap.values()){if(this.category!=="all"&&r.kind!==this.category)continue;let o=!0;for(let l=0;l<i.length;l++)if(!r.searchHaystack.includes(i[l])){o=!1;break}if(!o)continue;let s=0,c=r.segment.toLowerCase();c===t?s+=100:c.startsWith(t)?s+=60:c.includes(t)&&(s+=30),r.meta?.name?.toLowerCase().includes(t)&&(s+=20),this.favorites.has(r.path)&&(s+=15),n.push({node:r,score:s})}n.sort((r,o)=>o.score-r.score||r.node.path.length-o.node.path.length||r.node.path.localeCompare(o.node.path));for(let r=0;r<n.length;r++)e.push({node:n[r].node,depth:0,hasChildren:!1,expanded:!1,flatMode:!0})}else{let i=this.category==="all"?this.rootNodes:this.rootNodes.filter(r=>r.kind===this.category),n=(r,o)=>{let s=r.children.length>0,c=this.expanded.has(r.path);if(e.push({node:r,depth:o,hasChildren:s,expanded:c,flatMode:!1}),s&&c)for(let l=0;l<r.children.length;l++)n(r.children[l],o+1)};for(let r of i)n(r,0)}this.rows=e,this.countLabel.textContent=String(e.length),this.spacer.style.height=`${e.length*this.rowHeight}px`}renderVisible(){let e=this.rows.length;if(e===0){this.content.style.transform="translateY(0px)",this.content.replaceChildren(p("div","wb-tree-empty muted",b("noMatchingTypes")));return}let t=this.viewport.clientHeight||420,i=this.viewport.scrollTop,n=Math.max(0,Math.floor(i/this.rowHeight)-al),r=Math.min(e,Math.ceil((i+t)/this.rowHeight)+al);this.content.style.transform=`translateY(${n*this.rowHeight}px)`;let o=document.createDocumentFragment();for(let s=n;s<r;s++){let c=this.rows[s],{node:l}=c,d=p("div","wb-tree-row");if(d.setAttribute("role","treeitem"),d.dataset.path=l.path,d.dataset.kind=l.kind,l.path===this.activePath&&d.classList.add("is-selected"),d.style.height=`${this.rowHeight}px`,d.style.paddingInlineStart=`${c.flatMode?6:c.depth*13+4}px`,d.title=l.meta?.name?`${l.meta.name}
${l.path}${l.meta.desc?`
`+l.meta.desc:""}`:l.path,d.draggable=!0,d.addEventListener("dragstart",g=>{g.dataTransfer?.setData("application/x-dmrun-prefab",JSON.stringify({path:l.path})),g.dataTransfer?.setData("text/plain",l.path)}),!c.flatMode){let g=p("button","wb-tree-twisty",c.hasChildren?this.look?this.look.mark(c.expanded?"open":"closed"):c.expanded?"▾":"▸":"");g.type="button",g.tabIndex=-1,c.hasChildren||(g.style.visibility="hidden"),g.onclick=T=>{T.stopPropagation(),this.expanded.has(l.path)?this.expanded.delete(l.path):this.expanded.add(l.path),this.recomputeVisible(),this.renderVisible()},d.append(g)}let h=p("canvas","wb-tree-thumb");h.width=24,h.height=24,h.dataset.thumbPath=l.path,this.drawThumb(h,l.path,l.meta);let f=p("div","wb-tree-label"),v=p("span","wb-tree-name",(c.flatMode,l.segment));if(f.append(v),c.flatMode){let g=p("span","wb-tree-sub mono",l.path);f.append(g)}else if(l.meta?.name&&l.meta.name.toLowerCase()!==l.segment.toLowerCase()){let g=p("span","wb-tree-sub",l.meta.name);f.append(g)}let x=this.favorites.has(l.path),k=p("button","wb-tree-act"+(x?" is-fav":""),this.look?.mark("star")??(x?"★":"☆"));k.type="button",k.tabIndex=-1,k.title=b("toggleFavorite"),k.onclick=g=>{g.stopPropagation(),this.toggleFavorite(l.path)};let P=p("button","wb-tree-act",this.look?.mark("pin")??"+");P.type="button",P.tabIndex=-1,P.title=b("pinHotbar"),P.onclick=g=>{g.stopPropagation(),this.callbacks.onPinToHotbar(l.path)},d.onclick=()=>{this.setActivePath(l.path,!0),this.callbacks.onSelect(l.path)},d.ondblclick=()=>{!c.flatMode&&c.hasChildren&&(this.expanded.has(l.path)?this.expanded.delete(l.path):this.expanded.add(l.path),this.recomputeVisible(),this.renderVisible())},d.append(h,f),this.look&&!c.flatMode&&c.hasChildren&&!c.expanded&&d.append(p("span","dk-count",this.countBelow(l))),d.append(k,P),o.append(d)}this.content.replaceChildren(o)}refreshVisibleThumbs(){let e=this.content.querySelectorAll("canvas[data-thumb-path]");for(let t of e){let i=t.dataset.thumbPath;i&&this.drawThumb(t,i,this.index?.types[i])}}drawThumb(e,t,i){let n=this.atlas.getTypeThumbnail(t);this.look?this.look.thumb(e,n):cn(e,n,t,i)}countBelow(e){let t=this.below.get(e);return t===void 0&&(t=e.children.reduce((i,n)=>i+1+this.countBelow(n),0),this.below.set(e,t)),t}};var Cu=[[9,"↖","NW (9)"],[1,"↑","N (1)"],[5,"↗","NE (5)"],[8,"←","W (8)"],null,[4,"→","E (4)"],[10,"↙","SW (10)"],[2,"↓","S (2)"],[6,"↘","SE (6)"]];function ul(a){let e=a.trim();return e.length>=2&&e.startsWith('"')&&e.endsWith('"')?e.slice(1,-1):e}function Xn(a){let e=a.trim();return e==="null"?"null":e.startsWith('"')&&e.endsWith('"')?e:`"${e.replace(/\\/g,"\\\\").replace(/"/g,'\\"')}"`}function Ua(a){if(!a)return"#ffffff";let e=ul(a).trim();return/^#[0-9a-fA-F]{6}$/.test(e)?e.toLowerCase():/^#[0-9a-fA-F]{3}$/.test(e)?("#"+e[1]+e[1]+e[2]+e[2]+e[3]+e[3]).toLowerCase():/^#[0-9a-fA-F]{8}$/.test(e)?e.slice(0,7).toLowerCase():"#ffffff"}function Zr(a,e){let t=[{name:"name",default:e?.name?Xn(e.name):'""',declared_on:"/atom",val_type:"text"},{name:"desc",default:e?.desc?Xn(e.desc):"null",declared_on:"/atom",val_type:"text"},{name:"icon",default:e?.icon?`'${e.icon}'`:"null",declared_on:"/atom",val_type:"resource"},{name:"icon_state",default:e?.icon_state?Xn(e.icon_state):'""',declared_on:"/atom",val_type:"text"},{name:"dir",default:String(e?.dir??2),declared_on:"/atom",val_type:"dir"},{name:"color",default:e?.color?Xn(e.color):"null",declared_on:"/atom",val_type:"color"},{name:"alpha",default:String(e?.alpha??255),declared_on:"/atom",val_type:"number"},{name:"layer",default:String(e?.layer??2),declared_on:"/atom",val_type:"number"},{name:"plane",default:String(e?.plane??0),declared_on:"/atom",val_type:"number"},{name:"pixel_x",default:String(e?.pixel_x??0),declared_on:"/atom",val_type:"number"},{name:"pixel_y",default:String(e?.pixel_y??0),declared_on:"/atom",val_type:"number"},{name:"density",default:e?.density?"1":"0",declared_on:"/atom",val_type:"bool"},{name:"opacity",default:e?.opacity?"1":"0",declared_on:"/atom",val_type:"bool"},{name:"invisibility",default:String(e?.invisibility??0),declared_on:"/atom",val_type:"number"}];return(a.includes("atmospherics")||e?.piping_layer!=null)&&t.push({name:"piping_layer",default:String(e?.piping_layer??2),declared_on:"/obj/machinery/atmospherics",val_type:"number"}),t}var dn=class{constructor(e,t,i){this.atlas=e;this.cb=t;this.signal=i;this.headerEl=p("div","wb-insp-head"),this.stackSection=p("div","wb-insp-stack"),this.varSection=p("div","wb-insp-vars"),this.root=p("div","wb-insp-panel",this.headerEl,this.stackSection,this.varSection),this.unwatchAtlas=this.atlas.watch(()=>{this.thumbRaf||(this.thumbRaf=requestAnimationFrame(()=>{this.thumbRaf=0,this.refreshThumbs()}))}),i.addEventListener("abort",()=>{cancelAnimationFrame(this.thumbRaf),this.unwatchAtlas()},{once:!0})}atlas;cb;signal;root;headerEl;stackSection;varSection;tile=null;selectedStackIdx=0;varFilter="";typeVarsCache=new Map;inflightVars=new Map;unwatchAtlas;thumbRaf=0;datalistSeq=0;clearTypeVarsCache(){this.typeVarsCache.clear(),this.inflightVars.clear()}setTile(e){let t=!this.tile||!e||this.tile.x!==e.x||this.tile.y!==e.y;this.tile=e?{x:e.x,y:e.y}:null,t&&(this.selectedStackIdx=0),this.render()}refresh(){this.render()}async ensureTypeVars(e){let t=this.typeVarsCache.get(e);if(t)return t;let i=this.inflightVars.get(e);if(i)return i;let n=this.cb.getIndex(),r=n?.types[e],o=(async()=>{if(!Y.demo)try{let c=await Y.request("atelier/project/types-vars",{method:"POST",body:{paths:[e],...n?.dme?{dme:n.dme}:{}},signal:this.signal}),l;if(c&&"vars"in c&&Array.isArray(c.vars)?l=c.vars:c&&"types"in c&&c.types&&c.types[e]?.vars&&(l=c.types[e].vars),l&&l.length>0)return this.typeVarsCache.set(e,l),l}catch{}let s=Zr(e,r);return this.typeVarsCache.set(e,s),s})();this.inflightVars.set(e,o);try{return await o}finally{this.inflightVars.delete(e)}}getDefaultsMap(e){let t=this.typeVarsCache.get(e);if(!t)return;let i={};for(let n of t)i[n.name]=n.default;return i}render(){let e=this.cb.getDoc();if(!this.tile||!e.contains(this.tile.x,this.tile.y)){this.headerEl.replaceChildren(p("div","wb-insp-title",p("strong","",b("tileInspector"))),We(b("selectTileHint"))),this.stackSection.replaceChildren(),this.varSection.replaceChildren();return}let{x:t,y:i}=this.tile,n=e.getStack(t,i),r=n?.find(d=>d.kind==="area"),o=e.diffTiles.has(e.tileIndex(t,i)),s=r?p("span","wb-area-badge mono",r.path.split("/").slice(-2).join("/")):null;s&&r&&(s.title=r.path,s.style.borderColor=Vn(r.path,.8),s.style.background=Vn(r.path,.2));let c=p("button","wb-mini-btn",b("stamp"));c.type="button",c.title=b("stamp")+" (Shift+Alt+Click)",c.onclick=()=>this.cb.onCopyTileStamp(t,i);let l=p("button","wb-mini-btn",b("sanitizeTile"));if(l.type="button",l.title=b("sanitizeTileTip"),l.onclick=async()=>{if(!n)return;await Promise.all(n.map(h=>this.ensureTypeVars(h.path)));let d=e.sanitizeTile(t,i,h=>this.getDefaultsMap(h));d>0?(this.cb.onMutated(),j(b("sanitizedCount").replace("{n}",String(d)))):j(b("sanitizeNone"))},this.headerEl.replaceChildren(p("div","wb-insp-head-top",p("strong","",b("tileInspector")),ii(`(${t}, ${i}, Z${e.z})`),o?p("span","wb-dirty-pill",b("editedBadge")):null),p("div","wb-insp-head-meta",s,c,l)),!n||n.length===0){this.stackSection.replaceChildren(We(b("hole"))),this.varSection.replaceChildren();return}this.selectedStackIdx>=n.length&&(this.selectedStackIdx=Math.max(0,n.length-1)),this.renderStackList(t,i,n),this.renderVarEditor(t,i,n,this.selectedStackIdx)}renderStackList(e,t,i){let n=this.cb.getDoc(),r=this.cb.getFilter(),o=this.cb.getIndex(),s=p("button","wb-mini-btn primary-ghost","+ "+b("addAtom"));s.type="button",s.title=b("addAtomTip"),s.onclick=()=>{let h=this.cb.getActiveBrush();if(n.addStackItem(e,t,h)){let f=n.getStack(e,t);if(f){let v=f.findIndex(x=>x.path===h.path);v>=0&&(this.selectedStackIdx=v)}this.cb.onMutated()}};let c=le("","text");c.className="wb-insp-add-input mono",c.placeholder="/obj/...",c.spellcheck=!1,c.onkeydown=h=>{if(h.key==="Enter"){let f=c.value.trim();f.startsWith("/")&&n.addStackItem(e,t,$(f))&&(c.value="",this.cb.onMutated())}};let l=p("div","wb-stack-list"),d=[];for(let h=i.length-1;h>=0;h--)i[h].kind!=="turf"&&i[h].kind!=="area"&&d.push(h);for(let h=0;h<i.length;h++)i[h].kind==="turf"&&d.push(h);for(let h=0;h<i.length;h++)i[h].kind==="area"&&d.push(h);for(let h of d){let f=i[h],v=o?.types[f.path],x=mt(f,r,v),k=dt(f,r,v),P=h===this.selectedStackIdx,g=p("div","wb-stack-item"+(P?" is-selected":"")+(x?"":" is-hidden"));g.dataset.kind=f.kind;let T=p("canvas","wb-stack-thumb");T.width=24,T.height=24,T.dataset.stackIdx=String(h);let L=this.atlas.resolveVisual(f),y=L?this.atlas.getSprite(L):this.atlas.getTypeThumbnail(f.path);cn(T,y,f.path,v);let w=f.path.slice(f.path.lastIndexOf("/")+1)||f.path,_=f.vars.length,M=p("div","wb-stack-info",p("div","wb-stack-name",p("span","wb-kind-tag",f.kind.slice(0,1).toUpperCase()),p("span","",v?.name||w),_>0?p("span","wb-var-count mono",`${_}v`):null,x?null:p("span","wb-vis-tag",b("hiddenTag")),k?p("span","wb-vis-tag","🔒"):null),p("div","wb-stack-path mono",f.path));M.title=f.path;let C=p("div","wb-stack-acts"),E=p("button","wb-icon-mini","◎");E.type="button",E.title=b("pickAsBrush"),E.onclick=re=>{re.stopPropagation(),this.cb.onPickPrefab(f)};let N=p("button","wb-icon-mini","↑");N.type="button",N.title=b("moveUp"),N.disabled=h>=i.length-1||f.kind==="turf"||f.kind==="area",N.onclick=re=>{re.stopPropagation(),n.reorderStack(e,t,h,h+1)&&(this.selectedStackIdx=h+1,this.cb.onMutated())};let B=p("button","wb-icon-mini","↓");B.type="button",B.title=b("moveDown"),B.disabled=h<=0||f.kind==="turf"||f.kind==="area",B.onclick=re=>{re.stopPropagation(),n.reorderStack(e,t,h,h-1)&&(this.selectedStackIdx=h-1,this.cb.onMutated())};let O=p("button","wb-icon-mini","⧉");O.type="button",O.title=b("duplicateAtom"),O.disabled=f.kind==="turf"||f.kind==="area",O.onclick=re=>{re.stopPropagation(),n.duplicateStackItem(e,t,h)&&(this.selectedStackIdx=h+1,this.cb.onMutated())};let Z=p("button","wb-icon-mini danger","×");Z.type="button",Z.title=b("remove"),Z.disabled=f.kind==="turf"&&i.filter(re=>re.kind==="turf").length<=1||f.kind==="area"&&i.filter(re=>re.kind==="area").length<=1,Z.onclick=re=>{re.stopPropagation(),n.deleteStackItem(e,t,h)&&(this.selectedStackIdx=Math.max(0,Math.min(this.selectedStackIdx,i.length-2)),this.cb.onMutated())},C.append(E,N,B,O,Z),g.append(T,M,C),g.onclick=()=>{this.selectedStackIdx=h,this.render()},l.append(g)}this.stackSection.replaceChildren(p("div","wb-section-bar",p("h3","",`${b("tileStack")} (${i.length})`),s),l,p("div","wb-insp-quick-add",c))}renderVarEditor(e,t,i,n){let r=this.cb.getDoc(),o=i[n];if(!o){this.varSection.replaceChildren();return}let c=this.cb.getIndex()?.types[o.path],l=this.typeVarsCache.get(o.path);if(!l){let B=o.path;this.ensureTypeVars(B).then(()=>{if(this.signal.aborted)return;let O=this.tile?r.getStack(this.tile.x,this.tile.y):null;O?.[this.selectedStackIdx]?.path===B&&this.renderVarEditor(this.tile.x,this.tile.y,O,this.selectedStackIdx)})}let d=l??Zr(o.path,c),h=new Map;for(let B of d)h.set(B.name,B);let f=new Map;for(let B of o.vars)f.set(B.key,B.value);let v=le(this.varFilter,"search");v.className="wb-var-filter",v.placeholder=b("filterVars"),v.oninput=()=>{this.varFilter=v.value,w()};let x=p("button","wb-mini-btn",b("sanitizePrefab"));x.type="button",x.disabled=o.vars.length===0,x.onclick=()=>{let B={};for(let Z of d)B[Z.name]=Z.default;let O=r.sanitizePrefab(e,t,n,B);O>0?(this.cb.onMutated(),j(b("sanitizedCount").replace("{n}",String(O)))):j(b("sanitizeNone"))};let k=p("div","wb-var-rows"),P=(B,O)=>{r.mutateVar(e,t,n,B,O)&&this.cb.onMutated()},g=f.get("icon"),T=g?g.trim().replace(/^['"]|['"]$/g,""):c?.icon??void 0,L=T?this.atlas.getSheetStates(T):void 0,y=(B,O,Z)=>{let re=O!==void 0,ae=O??Z?.default??"",ee=p("div","wb-var-row"+(re?" is-edited":"")),ye=p("button","wb-var-reset","↺");ye.type="button",ye.title=b("resetDefault"),ye.hidden=!re,ye.onclick=()=>P(B,null);let Ce=p("div","wb-var-head",p("span","wb-var-name mono",B),Z?p("span","wb-var-def mono",`= ${Z.default}`):null,ye);Z?.declared_on&&(Ce.title=`${B} (${Z.val_type}) · ${Z.declared_on}`);let ue=p("div","wb-var-ctrl");if(B==="dir"||Z?.val_type==="dir"){let oe=Number(ae.trim()),te=p("div","wb-compass");for(let X of Cu){if(!X){te.append(p("span","wb-compass-mid mono",Number.isFinite(oe)?String(oe):"·"));continue}let[K,se,_e]=X,ze=p("button","wb-compass-btn"+(oe===K?" is-active":""),se);ze.type="button",ze.title=_e,ze.onclick=()=>P(B,String(K)),te.append(ze)}ue.append(te)}else if(B==="color"||Z?.val_type==="color"){let oe=le(Ua(ae),"color");oe.className="wb-color-swatch";let te=le(ae,"text");te.className="mono",oe.oninput=()=>{te.value=`"${oe.value}"`},oe.onchange=()=>P(B,`"${oe.value}"`),te.onchange=()=>{let X=te.value.trim();P(B,X===""?null:X)},ue.append(p("div","wb-color-row",oe,te))}else if(B==="piping_layer"){let oe=Number(ae.trim()),te=p("div","wb-pipe-pills");for(let X of[1,2,3,4,5]){let K=p("button","wb-pipe-pill"+(oe===X?" is-active":""),`L${X}`);K.type="button",K.onclick=()=>P(B,String(X)),te.append(K)}ue.append(te)}else if(B==="alpha"){let oe=Math.max(0,Math.min(255,Number(ae.trim())||255)),te=le(String(oe),"range");te.min="0",te.max="255";let X=le(String(oe),"number");X.min="0",X.max="255",X.className="mono wb-alpha-num",te.oninput=()=>{X.value=te.value},te.onchange=()=>P(B,te.value),X.onchange=()=>{let K=Math.max(0,Math.min(255,Math.round(Number(X.value)||0)));P(B,String(K))},ue.append(p("div","wb-alpha-row",te,X))}else if(B==="icon_state"){let oe=`wb-icon-states-${++this.datalistSeq}`,te=le(ul(ae),"text");if(te.className="mono",te.spellcheck=!1,L&&L.length>0){let X=p("datalist");X.id=oe;for(let K of L.slice(0,300))X.append(new Option(K,K));te.setAttribute("list",oe),ue.append(X)}te.onchange=()=>{let X=te.value.trim();X?P(B,Xn(X)):P(B,'""')},ue.append(te)}else if(Z?.val_type==="bool"){let oe=ae.trim()==="1"||ae.trim().toLowerCase()==="true",te=p("button","wb-pipe-pill"+(oe?"":" is-active"),"0 (FALSE)"),X=p("button","wb-pipe-pill"+(oe?" is-active":""),"1 (TRUE)");te.type=X.type="button",te.onclick=()=>P(B,"0"),X.onclick=()=>P(B,"1"),ue.append(p("div","wb-pipe-pills",te,X))}else{let oe=le(ae,"text");oe.className="mono",oe.spellcheck=!1,oe.onchange=()=>{let te=oe.value.trim();P(B,te===""?null:te)},ue.append(oe)}return ee.append(Ce,ue),ee},w=()=>{let B=this.varFilter.trim().toLowerCase(),O=document.createDocumentFragment(),re=Array.from(f.keys()).filter(ee=>!B||ee.toLowerCase().includes(B));if(re.length>0){O.append(p("div","wb-var-group-title",`${b("editedVars")} (${re.length})`));for(let ee of re)O.append(y(ee,f.get(ee),h.get(ee)))}let ae=d.filter(ee=>!f.has(ee.name)&&(!B||ee.name.toLowerCase().includes(B)||ee.default.toLowerCase().includes(B)));if(ae.length>0){O.append(p("div","wb-var-group-title",`${b("inheritedVars")} (${ae.length})`));let ee=ae.slice(0,120);for(let ye of ee)O.append(y(ye.name,void 0,ye));ae.length>ee.length&&O.append(We(b("moreVarsHint").replace("{n}",String(ae.length-ee.length))))}!re.length&&!ae.length&&O.append(We(b("noMatchingVars"))),k.replaceChildren(O)};w();let _=le("","text");_.placeholder=b("varKey"),_.className="mono",_.spellcheck=!1;let M=le("","text");M.placeholder=b("varValue"),M.className="mono",M.spellcheck=!1;let C=p("button","wb-mini-btn","+");C.type="button",C.title=b("addCustomVar");let E=()=>{let B=_.value.trim(),O=M.value.trim();if(!/^[A-Za-z_]\w*$/.test(B)){j(b("invalidVarName"),!0);return}P(B,O||"null"),_.value="",M.value=""};C.onclick=E,M.onkeydown=B=>{B.key==="Enter"&&E()};let N=p("div","wb-var-target mono",o.path);N.title=o.path,this.varSection.replaceChildren(p("div","wb-section-bar",p("h3","",b("varEditor")),x),N,v,k,p("div","wb-var-add-row",_,M,C))}refreshThumbs(){if(!this.tile)return;let t=this.cb.getDoc().getStack(this.tile.x,this.tile.y);if(!t)return;let i=this.cb.getIndex(),n=this.stackSection.querySelectorAll("canvas[data-stack-idx]");for(let r of n){let o=Number(r.dataset.stackIdx),s=t[o];if(!s)continue;let c=this.atlas.resolveVisual(s),l=c?this.atlas.getSprite(c):this.atlas.getTypeThumbnail(s.path);cn(r,l,s.path,i?.types[s.path])}}};var pl="button, input, select, textarea, a, [role='button'], [data-no-drag]",Ke=6;function _u(a){try{let e=localStorage.getItem(a);if(!e)return null;let t=JSON.parse(e);return!t||typeof t!="object"?null:t}catch{return null}}function Wr(){let a=nn.services.svg,e=a("svg",{viewBox:"0 0 10 14",width:"10",height:"14",fill:"currentColor","aria-hidden":"true"},a("circle",{cx:"3",cy:"3",r:"1.15"}),a("circle",{cx:"7",cy:"3",r:"1.15"}),a("circle",{cx:"3",cy:"7",r:"1.15"}),a("circle",{cx:"7",cy:"7",r:"1.15"}),a("circle",{cx:"3",cy:"11",r:"1.15"}),a("circle",{cx:"7",cy:"11",r:"1.15"}));return p("span","wb-drag-grip",e)}function Xa(a,e,t,i,n,r){e.classList.add("wb-drag-handle");let o=!1,s=0,c=0,l=_u(i),d=!1,h=!1,f=-1,v=0,x=0,k=0,P=0,g=(E,N)=>{let B=t.clientWidth,O=t.clientHeight,Z=a.offsetWidth,re=a.offsetHeight;if(B<=0||O<=0||Z<=0||re<=0)return!1;let ae=Math.max(Ke,B-Z-Ke),ee=Math.max(Ke,O-re-Ke);return s=Math.max(Ke,Math.min(ae,Math.round(E))),c=Math.max(Ke,Math.min(ee,Math.round(N))),a.style.left=`${s}px`,a.style.top=`${c}px`,a.style.right="auto",a.style.bottom="auto",a.style.transform="none",a.classList.add("is-custom-pos"),o=!0,!0},T=()=>{let E=t.clientWidth,N=t.clientHeight,B=a.offsetWidth,O=a.offsetHeight,Z=Math.max(Ke,E-B-Ke),re=Math.max(Ke,N-O-Ke),ae=Z>Ke?(s-Ke)/(Z-Ke):0,ee=re>Ke?(c-Ke)/(re-Ke):0,ye={leftRatio:Number(Math.max(0,Math.min(1,ae)).toFixed(4)),topRatio:Number(Math.max(0,Math.min(1,ee)).toFixed(4)),x:s,y:c};try{localStorage.setItem(i,JSON.stringify(ye))}catch{}},L=()=>{if(!l)return;let E=t.clientWidth,N=t.clientHeight,B=a.offsetWidth,O=a.offsetHeight;if(E<=0||N<=0||B<=0||O<=0)return;let Z=Math.max(Ke,E-B-Ke),re=Math.max(Ke,N-O-Ke),ae=null,ee=null;if(typeof l.leftRatio=="number"&&Number.isFinite(l.leftRatio)){let ye=Math.max(0,Math.min(1,l.leftRatio));ae=Ke+ye*Math.max(0,Z-Ke)}else typeof l.x=="number"&&Number.isFinite(l.x)&&(ae=l.x);if(typeof l.topRatio=="number"&&Number.isFinite(l.topRatio)){let ye=Math.max(0,Math.min(1,l.topRatio));ee=Ke+ye*Math.max(0,re-Ke)}else typeof l.y=="number"&&Number.isFinite(l.y)&&(ee=l.y);if(ae===null||ee===null){l=null;return}g(ae,ee)&&(l=null)},y=()=>{if(l){L();return}o&&g(s,c)},w=()=>{o=!1,l=null,a.style.left="",a.style.top="",a.style.right="",a.style.bottom="",a.style.transform="",a.classList.remove("is-custom-pos","is-dragging"),e.classList.remove("is-dragging");try{localStorage.removeItem(i)}catch{}r?.()};e.addEventListener("pointerdown",E=>{if(E.button!==0||E.target?.closest(pl))return;let B=t.getBoundingClientRect(),O=a.getBoundingClientRect();if(!(B.width<=0||B.height<=0)){d=!0,h=!1,f=E.pointerId,v=E.clientX,x=E.clientY,k=O.left-B.left,P=O.top-B.top;try{e.setPointerCapture(E.pointerId)}catch{}e.classList.add("is-dragging"),a.classList.add("is-dragging"),E.preventDefault()}},{signal:n}),e.addEventListener("pointermove",E=>{if(!d||E.pointerId!==f)return;let N=E.clientX-v,B=E.clientY-x;!h&&Math.hypot(N,B)<2||(h=!0,l=null,g(k+N,P+B))},{signal:n});let _=E=>{if(!d||E.pointerId!==f)return;let N=h;if(d=!1,h=!1,f=-1,e.classList.remove("is-dragging"),a.classList.remove("is-dragging"),e.hasPointerCapture?.(E.pointerId))try{e.releasePointerCapture(E.pointerId)}catch{}N&&T()};e.addEventListener("pointerup",_,{signal:n}),e.addEventListener("pointercancel",_,{signal:n}),e.addEventListener("dblclick",E=>{E.target?.closest(pl)||(E.preventDefault(),w())},{signal:n});let M=new ResizeObserver(()=>y());M.observe(t),M.observe(a),window.addEventListener("resize",y,{signal:n});let C=requestAnimationFrame(()=>y());return n.addEventListener("abort",()=>{cancelAnimationFrame(C),M.disconnect()},{once:!0}),{reset:w,clamp:y}}var hl="dmrun.world2.hotbar.v1",Fi=9,fl={1:"↑",2:"↓",4:"→",8:"←",5:"↗",6:"↘",9:"↖",10:"↙"},Eu=[{id:"common",nameKey:"hbCommon",items:[{label:"Floor",candidates:["/turf/open/floor/iron","/turf/open/floor/plasteel","/turf/simulated/floor/plasteel"],fallbackPattern:/\/turf\/.*floor/},{label:"Plating",candidates:["/turf/open/floor/plating","/turf/simulated/floor/plating"],fallbackPattern:/\/turf\/.*plating/},{label:"Wall",candidates:["/turf/closed/wall","/turf/simulated/wall"],fallbackPattern:/\/turf\/.*wall$/},{label:"R-Wall",candidates:["/turf/closed/wall/r_wall","/turf/simulated/wall/r_wall"],fallbackPattern:/\/turf\/.*r_wall/},{label:"Space",candidates:["/turf/open/space","/turf/space"],fallbackPattern:/\/turf\/.*space/},{label:"Airlock",candidates:["/obj/machinery/door/airlock","/obj/machinery/door/airlock/public"],fallbackPattern:/\/obj\/machinery\/door\/airlock/},{label:"Light",candidates:["/obj/machinery/light","/obj/machinery/light/small"],fallbackPattern:/\/obj\/machinery\/light/},{label:"Table",candidates:["/obj/structure/table","/obj/structure/table/reinforced"],fallbackPattern:/\/obj\/structure\/table/},{label:"Chair",candidates:["/obj/structure/chair","/obj/structure/chair/office"],fallbackPattern:/\/obj\/structure\/chair/}]},{id:"structure",nameKey:"hbStructure",items:[{label:"Wall",candidates:["/turf/closed/wall","/turf/simulated/wall"],fallbackPattern:/\/turf\/.*wall$/},{label:"R-Wall",candidates:["/turf/closed/wall/r_wall","/turf/simulated/wall/r_wall"],fallbackPattern:/\/turf\/.*r_wall/},{label:"Window",candidates:["/obj/structure/window/reinforced/fulltile","/obj/structure/window/fulltile","/obj/structure/window"],fallbackPattern:/\/obj\/structure\/window/},{label:"Grille",candidates:["/obj/structure/grille"],fallbackPattern:/\/obj\/structure\/grille/},{label:"Airlock",candidates:["/obj/machinery/door/airlock"],fallbackPattern:/\/obj\/machinery\/door\/airlock$/},{label:"GlassDoor",candidates:["/obj/machinery/door/airlock/public/glass","/obj/machinery/door/airlock/glass"],fallbackPattern:/\/obj\/machinery\/door\/airlock.*glass/},{label:"Firelock",candidates:["/obj/machinery/door/firedoor"],fallbackPattern:/\/obj\/machinery\/door\/firedoor/},{label:"ExtLock",candidates:["/obj/machinery/door/airlock/external"],fallbackPattern:/\/obj\/machinery\/door\/airlock\/external/},{label:"Lattice",candidates:["/obj/structure/lattice","/obj/structure/lattice/catwalk"],fallbackPattern:/\/obj\/structure\/lattice/}]},{id:"atmos",nameKey:"hbAtmos",items:[{label:"Supply",candidates:["/obj/machinery/atmospherics/pipe/smart/manifold4w/supply/hidden/layer4","/obj/machinery/atmospherics/pipe/simple/supply/hidden"],fallbackPattern:/\/obj\/machinery\/atmospherics\/pipe.*supply/},{label:"Scrub",candidates:["/obj/machinery/atmospherics/pipe/smart/manifold4w/scrubbers/hidden/layer2","/obj/machinery/atmospherics/pipe/simple/scrubbers/hidden"],fallbackPattern:/\/obj\/machinery\/atmospherics\/pipe.*scrub/},{label:"Pipe",candidates:["/obj/machinery/atmospherics/pipe/smart/manifold4w/general/visible","/obj/machinery/atmospherics/pipe/simple/general/visible"],fallbackPattern:/\/obj\/machinery\/atmospherics\/pipe/},{label:"Vent",candidates:["/obj/machinery/atmospherics/components/unary/vent_pump/on/layer4","/obj/machinery/atmospherics/unary/vent_pump/on"],fallbackPattern:/vent_pump/},{label:"Scrubber",candidates:["/obj/machinery/atmospherics/components/unary/vent_scrubber/on/layer2","/obj/machinery/atmospherics/unary/vent_scrubber/on"],fallbackPattern:/vent_scrubber/},{label:"AirAlarm",candidates:["/obj/machinery/airalarm/directional/north","/obj/machinery/airalarm"],fallbackPattern:/airalarm/},{label:"Disposal",candidates:["/obj/structure/disposalpipe/segment"],fallbackPattern:/\/obj\/structure\/disposalpipe\/segment/},{label:"Trunk",candidates:["/obj/structure/disposalpipe/trunk"],fallbackPattern:/\/obj\/structure\/disposalpipe\/trunk/},{label:"Bin",candidates:["/obj/machinery/disposal/bin","/obj/machinery/disposal"],fallbackPattern:/\/obj\/machinery\/disposal/}]},{id:"power",nameKey:"hbPower",items:[{label:"Cable",candidates:["/obj/structure/cable","/obj/structure/cable/yellow"],fallbackPattern:/\/obj\/structure\/cable/},{label:"APC",candidates:["/obj/machinery/power/apc/auto_name/directional/north","/obj/machinery/power/apc"],fallbackPattern:/\/obj\/machinery\/power\/apc/},{label:"Terminal",candidates:["/obj/machinery/power/terminal"],fallbackPattern:/\/obj\/machinery\/power\/terminal/},{label:"SMES",candidates:["/obj/machinery/power/smes/engineering","/obj/machinery/power/smes"],fallbackPattern:/\/obj\/machinery\/power\/smes/},{label:"Light",candidates:["/obj/machinery/light"],fallbackPattern:/\/obj\/machinery\/light/},{label:"FireAlarm",candidates:["/obj/machinery/firealarm/directional/north","/obj/machinery/firealarm"],fallbackPattern:/firealarm/},{label:"Console",candidates:["/obj/machinery/computer/communications","/obj/machinery/computer"],fallbackPattern:/\/obj\/machinery\/computer/},{label:"Closet",candidates:["/obj/structure/closet","/obj/structure/closet/crate"],fallbackPattern:/\/obj\/structure\/closet/},{label:"Area",candidates:["/area/station/hallway/primary","/area/station/maintenance/department","/area/space"],fallbackPattern:/\/area\/station/}]}];function ml(a){let e=a.slice(a.lastIndexOf("/")+1)||a;return e.length>10?e.slice(0,9)+"…":e}function Au(a,e,t){for(let i of a)if(e.has(i))return i;if(t&&e.size>0){for(let i of e)if(t.test(i))return i}return a[0]}var Ur=class{constructor(e,t,i,n){this.atlas=e;this.cb=t;this.look=n;this.pageTabsEl=p("div","wb-hb-pages"),this.slotsEl=p("div","wb-hb-slots");let r=p("button","wb-hb-nav","‹");r.type="button",r.title=b("prevPage")+" ([)",r.onclick=()=>this.stepPage(-1);let o=p("button","wb-hb-nav","›");o.type="button",o.title=b("nextPage")+" (])",o.onclick=()=>this.stepPage(1);let s=p("button","wb-hb-store",b("storeSlot"));s.type="button",s.title=b("storeSlotTip"),s.onclick=()=>this.storeCurrentBrush();let c=p("button","wb-hb-nav","+");c.type="button",c.title=b("newHotbarPage"),c.onclick=()=>this.addCustomPage();let l=Wr();l.title=b("dragPanelTip");let d=p("div","wb-hb-head",l,r,this.pageTabsEl,o,c,s);d.title=b("dragPanelTip"),this.headEl=d,this.root=p("div","wb-hotbar",d,this.slotsEl),this.loadPages(),this.render(),this.unwatchAtlas=this.atlas.watch(()=>{this.thumbRaf||(this.thumbRaf=requestAnimationFrame(()=>{this.thumbRaf=0,this.refreshThumbs()}))}),i.addEventListener("abort",()=>{cancelAnimationFrame(this.thumbRaf),this.unwatchAtlas()},{once:!0})}atlas;cb;look;root;headEl;pageTabsEl;slotsEl;pages=[];activePageIdx=0;activeSlotIdx=-1;draggingSlotIdx=null;unwatchAtlas;thumbRaf=0;userCustomized=!1;buildDefaultPages(e){return Eu.map(t=>({id:t.id,name:b(t.nameKey),builtin:!0,slots:t.items.slice(0,Fi).map(i=>{let n=Au(i.candidates,e,i.fallbackPattern);return{kind:"prefab",prefab:$(n),label:i.label}})}))}loadPages(){try{let e=localStorage.getItem(hl);if(e){let t=JSON.parse(e);if(Array.isArray(t)&&t.length>0){this.pages=t.map(i=>({id:String(i.id||Math.random()),name:String(i.name||"Page"),builtin:!!i.builtin,slots:Array.from({length:Fi},(n,r)=>i.slots?.[r]??null)})),this.userCustomized=!0;return}}}catch{}this.pages=this.buildDefaultPages(new Set)}savePages(){this.userCustomized=!0;try{localStorage.setItem(hl,JSON.stringify(this.pages))}catch{}}syncAvailablePaths(e){this.userCustomized||e.size===0||(this.pages=this.buildDefaultPages(e),this.render())}stepPage(e){this.pages.length!==0&&(this.activePageIdx=(this.activePageIdx+e+this.pages.length)%this.pages.length,this.activeSlotIdx=-1,this.render())}selectSlot(e){let t=this.pages[this.activePageIdx];if(!t||e<0||e>=Fi)return;let i=t.slots[e];if(!i){t.slots[e]=this.cloneSlot(this.cb.captureCurrent()),this.activeSlotIdx=e,this.savePages(),this.render(),j(b("slotSaved").replace("{n}",String(e+1)));return}this.activeSlotIdx=e,this.cb.onActivateSlot(this.cloneSlot(i)),this.render()}pinPath(e){let t=this.pages[this.activePageIdx];if(!t)return;let i={kind:"prefab",prefab:$(e),label:ml(e)},n=t.slots.findIndex(o=>o===null),r=n>=0?n:this.activeSlotIdx>=0?this.activeSlotIdx:Fi-1;t.slots[r]=i,this.activeSlotIdx=r,this.savePages(),this.render(),j(b("slotSaved").replace("{n}",String(r+1)))}storeCurrentBrush(){let e=this.pages[this.activePageIdx];if(!e)return;let t=this.cloneSlot(this.cb.captureCurrent()),i=e.slots.findIndex(r=>r===null),n=i>=0?i:this.activeSlotIdx>=0?this.activeSlotIdx:0;e.slots[n]=t,this.activeSlotIdx=n,this.savePages(),this.render(),j(b("slotSaved").replace("{n}",String(n+1)))}pageList(){return this.pages.map((e,t)=>({name:e.name,active:t===this.activePageIdx,builtin:!!e.builtin}))}showPage(e){this.activePageIdx=e,this.activeSlotIdx=-1,this.render()}removePage(e){this.pages.length<=1||(this.pages.splice(e,1),this.activePageIdx=Math.max(0,Math.min(this.activePageIdx,this.pages.length-1)),this.savePages(),this.render())}addCustomPage(){let e=this.pages.length+1,t={id:`custom-${Date.now()}`,name:`${b("customPage")} ${e}`,builtin:!1,slots:new Array(Fi).fill(null)};this.pages.push(t),this.activePageIdx=this.pages.length-1,this.activeSlotIdx=-1,this.savePages(),this.render()}cloneSlot(e){return e.kind==="prefab"?{kind:"prefab",prefab:me(e.prefab),label:e.label}:{kind:"stamp",stack:_t(e.stack)??[],label:e.label}}render(){this.pageTabsEl.replaceChildren(...this.pages.map((n,r)=>{let o=p("button","wb-hb-tab"+(r===this.activePageIdx?" is-active":""),n.name);return o.type="button",o.onclick=()=>this.showPage(r),n.builtin||(o.oncontextmenu=s=>{s.preventDefault(),this.removePage(r)},o.title=b("rightClickRemovePage")),o}));let e=this.pages[this.activePageIdx],t=this.cb.getIndex(),i=document.createDocumentFragment();for(let n=0;n<Fi;n++){let r=e?.slots[n]??null,o=p("button","wb-hb-slot"+(n===this.activeSlotIdx?" is-active":"")+(r?"":" is-empty"));o.type="button",o.dataset.slot=String(n),o.draggable=!!r;let s=p("span","wb-hb-key mono",String(n+1));if(r){let c=p("canvas","wb-hb-thumb");c.width=28,c.height=28,c.dataset.hbSlot=String(n),this.paintSlotThumb(c,r,t);let l=p("span","wb-hb-label",r.label),d=null;if(r.kind==="prefab"){let h=ut(r.prefab,"dir");h&&fl[h]&&(d=p("span","wb-hb-dir",fl[h])),o.title=`${r.prefab.path} (${b("rightClickClear")})`}else d=p("span","wb-hb-dir","⧉"),o.title=`${r.label} · ${r.stack.length} atoms (${b("rightClickClear")})`;o.append(s),d&&o.append(d),o.append(c,l)}else o.title=b("emptySlotTip"),o.append(s,p("span","wb-hb-plus","+"));o.onclick=()=>this.selectSlot(n),o.oncontextmenu=c=>{c.preventDefault(),e&&e.slots[n]&&(e.slots[n]=null,this.activeSlotIdx===n&&(this.activeSlotIdx=-1),this.savePages(),this.render())},r&&(o.ondragstart=c=>{this.draggingSlotIdx=n,o.classList.add("is-dragging"),c.dataTransfer&&(c.dataTransfer.effectAllowed="copyMove",c.dataTransfer.setData("application/x-dmrun-hotbar-slot",String(n)),r.kind==="prefab"&&(c.dataTransfer.setData("application/x-dmrun-prefab",JSON.stringify({path:r.prefab.path})),c.dataTransfer.setData("text/plain",r.prefab.path)))},o.ondragend=()=>{this.draggingSlotIdx=null,o.classList.remove("is-dragging");for(let c of this.slotsEl.querySelectorAll(".is-drop"))c.classList.remove("is-drop")}),o.ondragover=c=>{if(c.preventDefault(),c.dataTransfer){let l=this.draggingSlotIdx!==null||Array.from(c.dataTransfer.types??[]).includes("application/x-dmrun-hotbar-slot");c.dataTransfer.dropEffect=l?"move":"copy"}this.draggingSlotIdx!==n&&o.classList.add("is-drop")},o.ondragleave=()=>o.classList.remove("is-drop"),o.ondrop=c=>{if(c.preventDefault(),o.classList.remove("is-drop"),!e)return;let l=c.dataTransfer?.getData("application/x-dmrun-hotbar-slot");if(l!==void 0&&l!==""||this.draggingSlotIdx!==null){let f=l!==void 0&&l!==""?Number(l):this.draggingSlotIdx;if(this.draggingSlotIdx=null,Number.isInteger(f)&&f>=0&&f<Fi&&f!==n){let v=e.slots[f];e.slots[f]=e.slots[n],e.slots[n]=v,this.activeSlotIdx===f?this.activeSlotIdx=n:this.activeSlotIdx===n&&(this.activeSlotIdx=f),this.savePages(),this.render()}return}let h=c.dataTransfer?.getData("application/x-dmrun-prefab");if(h)try{let f=JSON.parse(h);f.path&&f.path.startsWith("/")&&(e.slots[n]={kind:"prefab",prefab:$(f.path),label:ml(f.path)},this.activeSlotIdx=n,this.savePages(),this.render())}catch{}},i.append(o)}this.slotsEl.replaceChildren(i)}paintSlotThumb(e,t,i){let n=t.kind==="prefab"?t.prefab:t.stack.find(s=>s.kind==="obj"||s.kind==="mob")??t.stack.find(s=>s.kind==="turf")??t.stack[0];if(!n)return;let r=this.atlas.resolveVisual(n),o=r?this.atlas.getSprite(r):this.atlas.getTypeThumbnail(n.path);this.look?this.look.thumb(e,o):cn(e,o,n.path,i?.types[n.path])}refreshThumbs(){let e=this.pages[this.activePageIdx];if(!e)return;let t=this.cb.getIndex(),i=this.slotsEl.querySelectorAll("canvas[data-hb-slot]");for(let n of i){let r=Number(n.dataset.hbSlot),o=e.slots[r];o&&this.paintSlotThumb(n,o,t)}}};var Xr=100;function Iu(a,e,t){return e?t==="exact"?a===e:t==="subtype"?a===e||a.startsWith(e+"/"):a.toLowerCase().includes(e.toLowerCase()):!0}function Du(a,e,t){if(!e&&!t)return!0;let i=e.toLowerCase(),n=t.toLowerCase();for(let r of a.vars){let o=!i||r.key.toLowerCase()===i,s=!n||r.value.toLowerCase().includes(n);if(o&&s)return!0}return!1}function Ru(a,e,t=5e4){let i=e.pathQuery.trim(),n=e.varKey.trim(),r=e.varValue.trim();if(!i&&!n&&!r)return{hits:[],truncated:!1};let o=e.allLoadedZ?a.getLoadedZLevels():[a.z],s=[],c=!1;for(let l of o)for(let d=1;d<=a.height;d++)for(let h=1;h<=a.width;h++){let f=a.getStack(h,d,l);if(f)for(let v=0;v<f.length;v++){let x=f[v];if(Iu(x.path,i,e.matchMode)&&Du(x,n,r)){if(s.length>=t)return c=!0,{hits:s,truncated:c};s.push({x:h,y:d,z:l,stackIdx:v,prefab:x})}}}return{hits:s,truncated:c}}var Yr=class{constructor(e,t){this.cb=e;this.pathInput=le("","search"),this.pathInput.className="mono",this.pathInput.placeholder="/obj/machinery/door/airlock",this.pathInput.spellcheck=!1,this.modeSelect=$t([["contains",b("matchContains")],["subtype",b("matchSubtype")],["exact",b("matchExact")]],"contains"),this.varKeyInput=le("","text"),this.varKeyInput.className="mono",this.varKeyInput.placeholder=b("varKeyOptional"),this.varKeyInput.spellcheck=!1,this.varValInput=le("","text"),this.varValInput.className="mono",this.varValInput.placeholder=b("varValOptional"),this.varValInput.spellcheck=!1,this.allZCheck=le("","checkbox");let i=p("label","check wb-srch-check",this.allZCheck,b("searchAllZ")),n=p("button","primary wb-mini-btn",b("searchRun"));n.type="button",n.onclick=()=>this.runSearch();let r=p("button","wb-mini-btn",b("clearHighlight"));r.type="button",r.onclick=()=>this.clearHighlights();let o=p("button","wb-icon-mini","×");o.type="button",o.title="Esc",o.onclick=()=>this.close(),this.replaceModeSelect=$t([["path",b("replacePath")],["set_var",b("replaceSetVar")],["del_var",b("replaceDelVar")],["delete",b("replaceDeleteAtom")]],"path"),this.replaceValA=le("","text"),this.replaceValA.className="mono",this.replaceValA.placeholder="/obj/...",this.replaceValA.spellcheck=!1,this.replaceValB=le("","text"),this.replaceValB.className="mono",this.replaceValB.placeholder=b("varValue"),this.replaceValB.spellcheck=!1,this.replaceValB.hidden=!0,this.replaceModeSelect.onchange=()=>this.updateReplaceInputs();let s=p("button","wb-mini-btn danger",b("batchReplaceBtn"));s.type="button",s.onclick=()=>this.runBatchReplace(),this.summaryEl=p("div","wb-srch-summary muted",b("searchReady")),this.resultsEl=p("div","wb-srch-results"),this.pagerEl=p("div","wb-srch-pager");let c=f=>{f.key==="Enter"?(f.preventDefault(),this.runSearch()):f.key==="Escape"&&(f.preventDefault(),this.close())};for(let f of[this.pathInput,this.varKeyInput,this.varValInput])f.addEventListener("keydown",c,{signal:t});let l=p("div","wb-srch-head",p("strong","",b("globalSearchTitle")),o),d=p("div","wb-srch-form",p("div","wb-srch-row",this.pathInput,this.modeSelect),p("div","wb-srch-row",this.varKeyInput,this.varValInput),p("div","wb-srch-row wb-srch-actions",i,r,n)),h=p("details","wb-srch-replace",p("summary","",b("batchReplaceTitle")),p("div","wb-srch-replace-body",this.replaceModeSelect,this.replaceValA,this.replaceValB,s));this.root=p("section","wb-search-modal",l,d,h,this.summaryEl,this.resultsEl,this.pagerEl),this.root.hidden=!0}cb;root;pathInput;modeSelect;varKeyInput;varValInput;allZCheck;replaceModeSelect;replaceValA;replaceValB;summaryEl;resultsEl;pagerEl;hits=[];truncated=!1;page=0;activeHitIdx=-1;get isOpen(){return!this.root.hidden}get hitCount(){return this.hits.length}find(e,t){this.pathInput.value=e,this.modeSelect.value=t,this.modeSelect.dispatchEvent(new Event("change")),this.varKeyInput.value=this.varValInput.value="",this.open(),this.runSearch()}step(e){if(!this.hits.length)return;this.activeHitIdx=this.activeHitIdx<0&&e<0?this.hits.length-1:(this.activeHitIdx+e+this.hits.length)%this.hits.length,this.page=Math.floor(this.activeHitIdx/Xr);let t=this.hits[this.activeHitIdx];this.cb.onJumpTo(t.x,t.y,t.z),this.renderResults(),this.resultsEl.querySelector(".is-active")?.scrollIntoView({block:"nearest"})}open(e){this.root.hidden=!1,this.cb.onVisibility?.(!0),e&&!this.pathInput.value&&(this.pathInput.value=e),this.pathInput.focus(),this.pathInput.select()}close(){this.root.hidden=!0,this.cb.onVisibility?.(!1)}toggle(e){this.isOpen?this.close():this.open(e)}updateReplaceInputs(){let e=this.replaceModeSelect.value;e==="path"?(this.replaceValA.hidden=!1,this.replaceValA.placeholder="/turf/... or /obj/...",this.replaceValB.hidden=!0):e==="set_var"?(this.replaceValA.hidden=!1,this.replaceValA.placeholder=b("varKey"),this.replaceValB.hidden=!1,this.replaceValB.placeholder=b("varValue")):e==="del_var"?(this.replaceValA.hidden=!1,this.replaceValA.placeholder=b("varKey"),this.replaceValB.hidden=!0):(this.replaceValA.hidden=!0,this.replaceValB.hidden=!0)}clearHighlights(){this.cb.getDoc().searchHighlights.clear(),this.hits=[],this.page=0,this.activeHitIdx=-1,this.summaryEl.textContent=b("searchReady"),this.resultsEl.replaceChildren(),this.pagerEl.replaceChildren(),this.cb.onHighlightsChanged()}memo(){return this.hits.length?{hits:this.hits,truncated:this.truncated,page:this.page,active:this.activeHitIdx}:void 0}recall({hits:e,truncated:t,page:i,active:n}){this.hits=e,this.truncated=t,this.page=i,this.activeHitIdx=n,this.syncHighlightsForActiveZ(),this.renderResults()}syncHighlightsForActiveZ(){let e=this.cb.getDoc();e.searchHighlights.clear();for(let t of this.hits)t.z===e.z&&e.searchHighlights.add(e.tileIndex(t.x,t.y));this.cb.onHighlightsChanged()}runSearch(){let e=this.cb.getDoc(),t={pathQuery:this.pathInput.value,matchMode:this.modeSelect.value,varKey:this.varKeyInput.value,varValue:this.varValInput.value,allLoadedZ:this.allZCheck.checked},{hits:i,truncated:n}=Ru(e,t);this.hits=i,this.truncated=n,this.page=0,this.activeHitIdx=-1,this.syncHighlightsForActiveZ(),this.renderResults()}renderResults(){let e=this.hits.length;if(e===0){this.summaryEl.textContent=b("searchNoHits"),this.resultsEl.replaceChildren(We(b("searchNoHits"))),this.pagerEl.replaceChildren();return}let t=Math.ceil(e/Xr);this.page=Math.max(0,Math.min(this.page,t-1));let i=this.page*Xr,n=Math.min(e,i+Xr);this.summaryEl.textContent=b("searchHitCount").replace("{n}",String(e))+(this.truncated?" (50,000+)":"");let r=document.createDocumentFragment();for(let o=i;o<n;o++){let s=this.hits[o],c=s.prefab.vars.length?s.prefab.vars.slice(0,3).map(d=>`${d.key}=${d.value}`).join("; ")+(s.prefab.vars.length>3?" …":""):"",l=p("button","wb-srch-hit"+(o===this.activeHitIdx?" is-active":""),ii(`(${s.x},${s.y},Z${s.z})`),p("span","wb-srch-hit-path mono",s.prefab.path),c?p("span","wb-srch-hit-vars mono",c):null);l.type="button",l.title=s.prefab.path+(c?`
${c}`:""),l.onclick=()=>{this.activeHitIdx=o,this.cb.onJumpTo(s.x,s.y,s.z),this.renderResults()},r.append(l)}if(this.resultsEl.replaceChildren(r),t>1){let o=p("button","wb-mini-btn","‹");o.type="button",o.disabled=this.page<=0,o.onclick=()=>{this.page--,this.renderResults()};let s=p("button","wb-mini-btn","›");s.type="button",s.disabled=this.page>=t-1,s.onclick=()=>{this.page++,this.renderResults()},this.pagerEl.replaceChildren(o,ii(`${this.page+1} / ${t}`),s)}else this.pagerEl.replaceChildren()}runBatchReplace(){if(this.hits.length===0){j(b("searchNoHits"),!0);return}let e=this.replaceModeSelect.value,t=this.replaceValA.value.trim(),i=this.replaceValB.value.trim();if(e==="path"&&!/^\/[A-Za-z_][\w/]*$/.test(t)){j(b("invalidReplacePath"),!0);return}if((e==="set_var"||e==="del_var")&&!/^[A-Za-z_]\w*$/.test(t)){j(b("invalidVarName"),!0);return}let n=this.cb.getDoc(),r=new Map;for(let s of this.hits){let c=`${s.z}:${s.x}:${s.y}`,l=r.get(c);l||(l=[],r.set(c,l)),l.push(s)}let o=0;n.beginBatch("batch_replace");for(let s of r.values()){let{x:c,y:l,z:d}=s[0],h=n.getStack(c,l,d);if(!h)continue;let f=h.map(x=>({kind:x.kind,path:x.path,vars:x.vars.map(k=>({key:k.key,value:k.value}))}));s.sort((x,k)=>k.stackIdx-x.stackIdx);let v=!1;for(let x of s){let k=x.stackIdx;if(k<0||k>=f.length)continue;let P=f[k];if(e==="path")f[k]={kind:bt(t),path:t,vars:P.vars},v=!0,o++;else if(e==="set_var")f[k]=st(P,t,i||"null"),v=!0,o++;else if(e==="del_var")P.vars.some(g=>g.key===t)&&(f[k]=st(P,t,null),v=!0,o++);else if(e==="delete"){if(P.kind==="turf"||P.kind==="area")continue;f.splice(k,1),v=!0,o++}}v&&n.setTileStack(c,l,f,d)}n.commitBatch(),o>0?(this.cb.onMutated(),this.runSearch(),j(b("batchReplacedCount").replace("{n}",String(o)))):j(b("sanitizeNone"))}};var Me=1,fe=2,be=4,ke=8,xl=[{dir:Me,opp:fe,dx:0,dy:1},{dir:fe,opp:Me,dx:0,dy:-1},{dir:be,opp:ke,dx:1,dy:0},{dir:ke,opp:be,dx:-1,dy:0}],wl=/^\/obj\/structure\/cable(?:\/|$)/,zu=/^\/obj\/machinery\/atmospherics\/(?:pipe|components|unary|binary|trinary)(?:\/|$)/,Bu=/^\/obj\/machinery\/atmospherics\/pipe\/(?:smart|simple|manifold|manifold4w)(?:\/|$)/,$u=/^\/obj\/machinery\/atmospherics\/pipe\/smart(?:\/|$)/,Ou=/^\/obj\/structure\/disposalpipe(?:\/|$)/,Vu=/^\/obj\/structure\/disposalpipe\/(?:segment|junction)(?:\/|$)/,un=/\/layer_?([1-5])$/i;function hi(a,e){return`${a},${e}`}function kl(a){if(!a)return"";let e=a.trim();return e.length>=2&&(e.startsWith('"')&&e.endsWith('"')||e.startsWith("'")&&e.endsWith("'"))?e.slice(1,-1).replace(/\\(["'\\])/g,"$1"):e}function Ga(a){let e=a.trim();return e==="null"?"null":e.length>=2&&e.startsWith('"')&&e.endsWith('"')?e:`"${e.replace(/\\/g,"\\\\").replace(/"/g,'\\"')}"`}function Hu(a){switch(a){case Me:return fe;case fe:return Me;case be:return ke;case ke:return be;default:return 0}}function Ya(a){let e=[];return a&Me&&e.push(Me),a&fe&&e.push(fe),a&be&&e.push(be),a&ke&&e.push(ke),e}function ju(a,e){return a<=e?`${a}-${e}`:`${e}-${a}`}function es(a,e,t,i,n){let r=[{x:a,y:e}],o=t-a,s=i-e,c=n??Math.abs(o)>=Math.abs(s),l=a,d=e,h=()=>{let v=o>0?1:-1;for(;l!==t;)l+=v,r.push({x:l,y:d})},f=()=>{let v=s>0?1:-1;for(;d!==i;)d+=v,r.push({x:l,y:d})};return c?(h(),f()):(f(),h()),r}function Sl(a,e,t){if(a.length===0)return[{x:e,y:t}];let i=a.slice(),n=i[i.length-1];if(n.x===e&&n.y===t)return i;if(i.length>=2){let o=i[i.length-2];if(o.x===e&&o.y===t)return i.pop(),i}let r=es(n.x,n.y,e,t);for(let o=1;o<r.length;o++){let s=r[o];if(i.length>=2){let c=i[i.length-2];if(c.x===s.x&&c.y===s.y){i.pop();continue}}i.push(s)}return i}function qa(a){switch(a&15){case 0:return["0-2"];case Me:return["0-1"];case fe:return["0-2"];case be:return["0-4"];case ke:return["0-8"];case Me|fe:return["1-2"];case be|ke:return["4-8"];case Me|be:return["1-4"];case Me|ke:return["1-8"];case fe|be:return["2-4"];case fe|ke:return["2-8"];case Me|fe|be:return["1-2","2-4"];case Me|fe|ke:return["1-2","2-8"];case Me|be|ke:return["4-8","1-4"];case fe|be|ke:return["4-8","2-4"];case 15:return["1-2","4-8"];default:return["0-2"]}}function Nu(a,e){let t=kl(zr(a,"icon_state"))||(e?.types[a.path]?.icon_state??""),i=/^([01248])-([01248])$/.exec(t.trim());if(i){let o=Number(i[1]),s=Number(i[2]),c=Math.min(o,s),l=Math.max(o,s);if(l>0)return{d1:c,d2:l,state:`${c}-${l}`,prefab:a}}let n=ut(a,"d1"),r=ut(a,"d2");if(n!==void 0&&r!==void 0){let o=Math.min(n,r),s=Math.max(n,r);if(s>0)return{d1:o,d2:s,state:`${o}-${s}`,prefab:a}}return null}function bl(a){return kl(a).trim().toLowerCase()}function Fu(a){return wl.test(a)}function Ml(a,e){if(!Fu(a.path))return!1;let t=bl(zr(a,"color")),i=bl(e.color);if(a.path===e.basePath)return!(t&&i&&t!==i);let n=a.path==="/obj/structure/cable",r=e.basePath==="/obj/structure/cable";return n||r?!(t&&i&&t!==i):!1}function Ka(a,e){let t=[{key:"icon_state",value:Ga(e)}];return a.color&&a.color.trim()&&t.push({key:"color",value:Ga(a.color.trim())}),$(a.basePath,t)}function gl(a,e,t,i){let n=[],r=[],o=[],s=new Set;for(let d of a){if(!Ml(d,t)){n.push(me(d));continue}let h=Nu(d,i);if(!h){n.push(me(d));continue}h.d1>0&&h.d2>0?s.has(h.state)||(s.add(h.state),r.push(h)):h.d1===0&&h.d2>0&&o.push(h)}let c=0;for(let d of o)c|=d.d2;let l=[];if(r.length===0){let d=(e|c)&15,h=qa(d);for(let f of h)l.push(Ka(t,f))}else{let d=0,h=new Map,f=(g,T)=>{h.has(g)||h.set(g,new Set),h.has(T)||h.set(T,new Set),h.get(g).add(T),h.get(T).add(g)};for(let g of r)l.push(me(g.prefab)),d|=g.d1|g.d2,f(g.d1,g.d2);let v=(g,T)=>{let L=ju(g,T);s.has(L)||(s.add(L),l.push(Ka(t,L)),d|=g|T,f(g,T))},x=(e|c)&~d&15,k=Ya(x);if(k.length===1){let g=k[0],T=Hu(g),L=0;d&T?L=T:(g===be||g===ke)&&d&fe?L=fe:(g===Me||g===fe)&&d&be?L=be:L=Ya(d)[0]??0,L>0?v(g,L):v(0,g)}else if(k.length===2)v(k[0],k[1]);else if(k.length>=3)for(let g of qa(x)){let[T,L]=g.split("-").map(Number);v(T,L)}let P=Ya(e&d);if(P.length>=2){let g=L=>{let y=new Set([L]),w=[L];for(;w.length;){let _=w.shift();for(let M of h.get(_)??[])y.has(M)||(y.add(M),w.push(M))}return y},T=g(P[0]);for(let L=1;L<P.length;L++)T.has(P[L])||(v(P[0],P[L]),T=g(P[0]))}}return ts(n,l)}function Tl(a,e){let t=e?.types[a.path],i=On(a,t);return i!==void 0&&i>=1&&i<=5?i:2}function Ja(a){return $u.test(a)}function Zu(a){return zu.test(a)}function Wu(a){return Bu.test(a)}function Uu(a){switch(a&15){case 0:case Me:case fe:case Me|fe:return{shape:"simple",dir:fe};case be:case ke:case be|ke:return{shape:"simple",dir:be};case Me|be:return{shape:"simple",dir:5};case fe|be:return{shape:"simple",dir:6};case Me|ke:return{shape:"simple",dir:9};case fe|ke:return{shape:"simple",dir:10};case fe|be|ke:return{shape:"manifold",dir:Me};case Me|be|ke:return{shape:"manifold",dir:fe};case Me|fe|ke:return{shape:"manifold",dir:be};case Me|fe|be:return{shape:"manifold",dir:ke};case 15:return{shape:"manifold4w",dir:fe};default:return{shape:"simple",dir:fe}}}function Xu(a,e,t,i,n,r,o){let s=a.path,c=ut(a,"dir")??e?.types[s]?.dir??fe;if(!Ja(s)&&/\/manifold4w(?:\/|$)/.test(s))return 15;if(!Ja(s)&&/\/manifold(?:\/|$)/.test(s))return c===Me||c===fe||c===be||c===ke?15&~c:15&~fe;if(c===5||c===6||c===9||c===10)return c;let l=c===be||c===ke,d=l?be:Me,h=l?ke:fe;if(t&&i!==void 0&&n!==void 0&&r){let f=l?[i+1,n]:[i,n+1],v=l?[i-1,n]:[i,n-1],x=!o?.has(hi(f[0],f[1]))&&t.contains(f[0],f[1])&&Qa(t.getStack(f[0],f[1]),r,e),k=!o?.has(hi(v[0],v[1]))&&t.contains(v[0],v[1])&&Qa(t.getStack(v[0],v[1]),r,e);if(x&&!k)return d;if(k&&!x)return h}return d|h}function Yu(a,e,t){let i;if(/\/(?:simple|manifold4w|manifold)(?:\/|$)/.test(a)?i=a.replace(/\/(?:simple|manifold4w|manifold)(?=\/|$)/,`/${e}`):i=`${a.replace(/\/+$/,"")}/${e}`,!t||t.types[i])return i;let n=i.replace(un,"");if(t.types[n])return n;let r=`/obj/machinery/atmospherics/pipe/${e}`;return t.types[r]?r:i}function Gu(a,e,t){let i=un.exec(a);if(i){let n=a.slice(0,i.index),r=`${n}/layer${e}`;if(t?.types[r])return{path:r,pathEncodesLayer:!0};if(Number(i[1])===e)return{path:a,pathEncodesLayer:!0};if(!t||t.types[n])return{path:n,pathEncodesLayer:!1}}else if(t&&e!==2){let n=`${a}/layer${e}`;if(t.types[n])return{path:n,pathEncodesLayer:!0}}return{path:a,pathEncodesLayer:!1}}function Pl(a,e,t,i){let n=i?.path??e.basePath,{shape:r,dir:o}=Uu(a),s=Ja(n),c,l=!1;if(s){let f=Gu(n,e.pipingLayer,t);c=f.path,l=f.pathEncodesLayer}else{let f=n,v=un.exec(f);v&&Number(v[1])!==e.pipingLayer&&(f=f.slice(0,v.index)),c=Yu(f,r,t)}let d=i?{kind:bt(c),path:c,vars:i.vars.map(f=>({key:f.key,value:f.value}))}:$(c);d=st(d,"dir",String(o));let h=t?.types[c]?.piping_layer;return e.pipingLayer!==2?d=st(d,"piping_layer",String(e.pipingLayer)):l||typeof h=="number"&&h!==2?d=st(d,"piping_layer","2"):d=st(d,"piping_layer",null),e.color&&e.color.trim()&&!i&&(d=st(d,"pipe_color",Ga(e.color.trim()))),d}function vl(a,e,t,i,n,r,o,s,c){let l=[],d,h=0;for(let x of a)Wu(x.path)&&Tl(x,n)===t.pipingLayer?(h|=Xu(x,n,r,o,s,t,c),d||(d=x)):l.push(me(x));if(i&&!d)return a.map(me);let f=(e|h)&15,v=Pl(f,t,n,i?d:void 0);return ts(l,[v])}function qu(a){return Ou.test(a)}function Ku(a){return Vu.test(a)}function Ju(a,e){let t=a.replace(/\/(?:segment|junction|broken)(?:\/.*)?$/,"")||"/obj/structure/disposalpipe",i=a.includes("/segment")?a:e?.types[`${t}/segment`]?`${t}/segment`:"/obj/structure/disposalpipe/segment",n=e?.types[`${t}/junction`]?`${t}/junction`:"/obj/structure/disposalpipe/junction";return{segment:i,junction:n}}function Qu(a,e){let t=a.path,i=ut(a,"dir")??e?.types[t]?.dir??fe;if(/\/junction(?:\/|$)/.test(t))switch(i){case Me:return Me|fe|be;case fe:return Me|fe|ke;case be:return be|ke|fe;case ke:return be|ke|Me;default:return Me|fe|be}return i===5||i===6||i===9||i===10?i:i===be||i===ke?be|ke:Me|fe}function Ll(a,e,t){let{segment:i,junction:n}=Ju(e.basePath,t);switch(a&15){case 0:case Me:case fe:case Me|fe:return[$(i,[{key:"dir",value:String(fe)}])];case be:case ke:case be|ke:return[$(i,[{key:"dir",value:String(be)}])];case Me|be:return[$(i,[{key:"dir",value:"5"}])];case fe|be:return[$(i,[{key:"dir",value:"6"}])];case Me|ke:return[$(i,[{key:"dir",value:"9"}])];case fe|ke:return[$(i,[{key:"dir",value:"10"}])];case Me|fe|be:return[$(n,[{key:"dir",value:String(Me)}])];case Me|fe|ke:return[$(n,[{key:"dir",value:String(fe)}])];case be|ke|fe:return[$(n,[{key:"dir",value:String(be)}])];case be|ke|Me:return[$(n,[{key:"dir",value:String(ke)}])];case 15:return[$(i,[{key:"dir",value:String(fe)}]),$(i,[{key:"dir",value:String(be)}])];default:return[$(i,[{key:"dir",value:String(fe)}])]}}function yl(a,e,t,i,n){let r=[],o=!1,s=0;for(let d of a)Ku(d.path)?(o=!0,s|=Qu(d,n)):r.push(me(d));if(i&&!o)return a.map(me);let c=(e|s)&15,l=Ll(c,t,n);return ts(r,l)}function ts(a,e){let t=a.slice(),i=t.findIndex(n=>n.kind==="turf"||n.kind==="area");return i>=0?t.splice(i,0,...e):t.push(...e),t}function Qa(a,e,t){return a?e.kind==="cable"?a.some(i=>Ml(i,e)):e.kind==="pipe"?a.some(i=>Zu(i.path)&&Tl(i,t)===e.pipingLayer):a.some(i=>qu(i.path)):!1}function Cl(a){let e=[],t=new Map,i=new Map;for(let n of a){let r=Math.round(n.x),o=Math.round(n.y),s=hi(r,o);if(!t.has(s)){let c={x:r,y:o};t.set(s,c),e.push(c),i.set(s,0)}}for(let n of e){let r=hi(n.x,n.y),o=i.get(r)??0;for(let s of xl)t.has(hi(n.x+s.dx,n.y+s.dy))&&(o|=s.dir);i.set(r,o)}return{ordered:e,byKey:t,masks:i}}function Gr(a,e){let t=a.startsWith(e)?a.slice(e.length).replace(/^\/+/,""):a;return t?t.replace(/\//g," · "):a.split("/").at(-1)||a}function qr(a){let e=[{kind:"cable",basePath:"/obj/structure/cable",pipingLayer:2,label:"Default Cable"},{kind:"cable",basePath:"/obj/structure/cable/yellow",pipingLayer:2,color:"#ffd447",label:"Yellow"},{kind:"cable",basePath:"/obj/structure/cable/red",pipingLayer:2,color:"#ff4d4d",label:"Red (HV)"},{kind:"cable",basePath:"/obj/structure/cable/blue",pipingLayer:2,color:"#4da6ff",label:"Blue"},{kind:"cable",basePath:"/obj/structure/cable/green",pipingLayer:2,color:"#4dff88",label:"Green"}],t=[{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/smart/manifold4w/supply/hidden",pipingLayer:4,color:"#0099ff",label:"Smart Supply (hidden)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/smart/manifold4w/scrubbers/hidden",pipingLayer:2,color:"#ff3333",label:"Smart Scrubbers (hidden)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/smart/manifold4w/general/visible",pipingLayer:3,label:"Smart General (visible)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/simple/supply/hidden",pipingLayer:2,label:"Classic Supply (hidden)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/simple/scrubbers/hidden",pipingLayer:2,label:"Classic Scrubbers (hidden)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/simple/general/visible",pipingLayer:2,label:"Classic General (visible)"}],i=[{kind:"disposal",basePath:"/obj/structure/disposalpipe/segment",pipingLayer:2,label:"Disposal Segment"}];if(!a?.types)return{cable:e,pipe:t,disposal:i};let n=Object.keys(a.types),r=[],o=new Set,s=["/obj/structure/cable","/obj/structure/cable/yellow","/obj/structure/cable/red","/obj/structure/cable/blue","/obj/structure/cable/green","/obj/structure/cable/orange","/obj/structure/cable/cyan","/obj/structure/cable/white"],c=M=>{if(o.has(M)||!a.types[M])return;o.add(M);let C=a.types[M];r.push({kind:"cable",basePath:M,pipingLayer:2,color:C?.color??void 0,label:M==="/obj/structure/cable"?"cable (default)":Gr(M,"/obj/structure/cable")})};for(let M of s)c(M);for(let M of n){if(r.length>=12)break;if(!wl.test(M))continue;let C=M.slice(20);!C||C.split("/").length>3||/\/(?:debug|abstract|broken|multiz|coil)/i.test(C)||c(M)}let l=[],d=new Set,h="/obj/machinery/atmospherics/pipe/smart/manifold4w",f=[`${h}/supply/hidden`,`${h}/scrubbers/hidden`,`${h}/general/hidden`,`${h}/general/visible`,`${h}/supply/visible`,`${h}/scrubbers/visible`,`${h}/cyan/hidden`,`${h}/orange/hidden`,`${h}/yellow/hidden`,`${h}/green/hidden`,`${h}/purple/hidden`,`${h}/dark/hidden`],v=M=>{let C=M.replace(un,""),E=a.types[C]?C:M;if(d.has(E))return;d.add(E);let N=a.types[E],B=N?.piping_layer,O=un.exec(E),Z=typeof B=="number"&&B>=1&&B<=5?B:O?Number(O[1]):E.includes("/supply")?4:E.includes("/scrubbers")?2:3;l.push({kind:"pipe",basePath:E,pipingLayer:Z,color:N?.color??void 0,label:`Smart · ${Gr(E,h)}`})};for(let M of f)a.types[M]&&v(M);for(let M of n){if(l.length>=14)break;(M===h||M.startsWith(`${h}/`))&&v(M)}let x=[],k=new Set,P="/obj/machinery/atmospherics/pipe/simple",g=[`${P}/supply/hidden`,`${P}/scrubbers/hidden`,`${P}/hidden/supply`,`${P}/hidden/scrubbers`,`${P}/general/hidden`,`${P}/general/visible`,`${P}/visible`,`${P}/hidden`,P],T=M=>{let C=M.replace(un,""),E=a.types[C]?C:M;if(k.has(E)||!a.types[E])return;k.add(E);let N=a.types[E],B=N?.piping_layer,O=typeof B=="number"&&B>=1&&B<=5?B:2;x.push({kind:"pipe",basePath:E,pipingLayer:O,color:N?.color??void 0,label:`Classic · ${Gr(E,P)}`})};for(let M of g)T(M);for(let M of n){if(x.length>=10)break;if(M===P||M.startsWith(`${P}/`)){if(/\/(?:insulated|heat_exchanging|abstract|broken)/i.test(M))continue;T(M)}}let L=[...l,...x],y=[],w=new Set,_=["/obj/structure/disposalpipe/segment",...n.filter(M=>/^\/obj\/structure\/disposalpipe\/segment(?:\/|$)/.test(M))];for(let M of _)if(!(w.has(M)||!a.types[M])&&(w.add(M),y.push({kind:"disposal",basePath:M,pipingLayer:2,label:Gr(M,"/obj/structure/disposalpipe")}),y.length>=6))break;return{cable:r.length?r:e,pipe:L.length?L:t,disposal:y.length?y:i}}function _l(a,e,t,i){let n=e.filter(f=>a.contains(Math.round(f.x),Math.round(f.y)));if(n.length===0)return 0;let{ordered:r,byKey:o,masks:s}=Cl(n),c=new Map;for(let f of r){let v=hi(f.x,f.y),x=s.get(v)??0;for(let k of xl){let P=f.x+k.dx,g=f.y+k.dy;if(!a.contains(P,g))continue;let T=hi(P,g);if(o.has(T))continue;let L=a.getStack(P,g);if(Qa(L,t,i)){x|=k.dir;let y=c.get(T);y?y.addMask|=k.opp:c.set(T,{x:P,y:g,addMask:k.opp})}}s.set(v,x)}let l=new Set(o.keys()),d=[];for(let f of r){let v=a.getStack(f.x,f.y);if(!v)continue;let x=s.get(hi(f.x,f.y))??0,k;t.kind==="cable"?k=gl(v,x,t,i):t.kind==="pipe"?k=vl(v,x,t,!1,i,a,f.x,f.y,l):k=yl(v,x,t,!1,i),d.push({x:f.x,y:f.y,nextStack:k})}for(let f of c.values()){let v=a.getStack(f.x,f.y);if(!v)continue;let x;t.kind==="cable"?x=gl(v,f.addMask,t,i):t.kind==="pipe"?x=vl(v,f.addMask,t,!0,i,a,f.x,f.y,l):x=yl(v,f.addMask,t,!0,i),d.push({x:f.x,y:f.y,nextStack:x})}let h=0;a.beginBatch(`smart_${t.kind}`);try{for(let f of d)a.setTileStack(f.x,f.y,f.nextStack)&&h++}finally{a.commitBatch()}return h}function ep(a,e,t){if(!a.length)return[];let{ordered:i,masks:n}=Cl(a),r=[];for(let o of i){let s=n.get(hi(o.x,o.y))??0,c;e.kind==="cable"?c=qa(s).map(l=>Ka(e,l)):e.kind==="pipe"?c=[Pl(s,e,t)]:c=Ll(s,e,t),r.push({x:o.x,y:o.y,prefabs:c})}return r}function is(a,e,t){let i=ep(a,e,t),n=[];for(let r of i)for(let o of r.prefabs)n.push(o);return n}var tp=1500,pn=25e3,ip=1e4,ns=5e3,np=250,_i=64;function H(a,e){return document.documentElement.lang?.toLowerCase().startsWith("zh")?a:e}function Yn(){if(window.parent===window)return!1;try{return new URLSearchParams(window.location.search).get("embed")==="1"}catch{return!1}}function Jr(a){let e=a.trim().toLowerCase();return e==="127.0.0.1"||e==="localhost"||e==="[::1]"||e==="::1"}function Qr(){return typeof document<"u"&&document.querySelector?.('meta[name="dmrun-studio-remote"]')?.getAttribute("content")?.trim()==="1"?!0:typeof window>"u"||!window.location?.hostname?!1:!Jr(window.location.hostname)}function rs(a){if(!a||!Qr())return!1;try{let e=typeof window<"u"&&window.location?.origin?window.location.origin:void 0,t=e?new URL(a,e):new URL(a);return Jr(t.hostname)}catch{return!1}}function El(a){if(!a)return"";try{let e=typeof window<"u"&&window.location?.origin?window.location.origin:void 0,t=e?new URL(a,e):new URL(a);if(Jr(t.hostname)){if(Qr())return"";t.searchParams.set("autoconnect","1"),t.searchParams.set("player","Mapper")}return t.href}catch{return a}}function Gn(a){if(!a||!a.trim())return"";try{let e=typeof window<"u"&&window.location?.origin?window.location.origin:void 0,t=e?new URL(a.trim(),e):new URL(a.trim());if(t.protocol==="http:"||t.protocol==="https:")return t.href}catch{}return""}function rp(a,e,t=Qr()){let i=[Gn(a.public_url),Gn(e?.public_url),Gn(a.http_url),Gn(a.target_url),Gn(a.url)].filter(Boolean);if(i.length===0)return"";if(t){let n=i.find(r=>{try{return!Jr(new URL(r).hostname)}catch{return!1}});if(n)return n}return i[0]}function qn(a){if(a==null)return"null";if(typeof a=="string")return a;if(typeof a=="number"||typeof a=="boolean")return String(a);try{return JSON.stringify(a)}catch{return String(a)}}function as(a){if(!a||typeof a!="object")return null;let e=a,t=typeof e.path=="string"?e.path:typeof e.type=="string"?e.type:typeof e.type_path=="string"?e.type_path:"";if(!t)return null;let i=[];if(Array.isArray(e.vars)){for(let n of e.vars)if(n&&typeof n=="object"){let r=n,o=typeof r.key=="string"?r.key:typeof r.name=="string"?r.name:"";o&&i.push({key:o,value:qn(r.value)})}}else if(e.vars&&typeof e.vars=="object")for(let[n,r]of Object.entries(e.vars))i.push({key:n,value:qn(r)});return{kind:typeof e.kind=="string"&&e.kind?e.kind:bt(t),path:t,vars:i}}function ap(a){let e=[];if(Array.isArray(a))e=a;else if(a&&typeof a=="object"){let i=a,n=i.atoms??i.objects??i.items??i.contents;if(Array.isArray(n))e=n;else{let r=[];Array.isArray(i.movables)&&r.push(...i.movables),i.turf&&typeof i.turf=="object"&&r.push(i.turf),i.area&&typeof i.area=="object"&&r.push(i.area),e=r}}if(!Array.isArray(e))return[];let t=[];for(let i of e){if(!i||typeof i!="object")continue;let n=i,r=n.id??n.obj_id??n.ref;if(r==null)continue;let o=String(n.path??n.type??n.type_path??"/datum");t.push({id:typeof r=="number"||typeof r=="string"?r:String(r),path:o,name:typeof n.name=="string"?n.name:void 0,icon_state:typeof n.icon_state=="string"?n.icon_state:void 0,dir:typeof n.dir=="number"?n.dir:void 0,kind:typeof n.kind=="string"?n.kind:bt(o)})}return t}function sp(a){let e=a&&typeof a=="object"?a:{},t=String(e.id??e.obj_id??""),i=String(e.path??e.type??e.type_path??""),n=typeof e.name=="string"?e.name:"",r=typeof e.kind=="string"&&e.kind?e.kind:bt(i),o=new Map,s=(l,d)=>{if(!(!l||typeof l!="object")){if(Array.isArray(l)){for(let h of l){if(!h||typeof h!="object")continue;let f=h,v=typeof f.name=="string"?f.name:typeof f.key=="string"?f.key:"";if(!v)continue;let x=qn(f.value),k=f.default!==void 0?qn(f.default):void 0,P=typeof f.is_own=="boolean"?f.is_own:typeof f.modified=="boolean"?f.modified:typeof f.overridden=="boolean"?f.overridden:d,g=o.get(v);o.set(v,{name:v,value:x,defaultValue:k??g?.defaultValue??(P?void 0:x),isOwn:P||!!g?.isOwn})}return}for(let[h,f]of Object.entries(l)){let v=qn(f),x=o.get(h);d?o.set(h,{name:h,value:v,defaultValue:x?.defaultValue,isOwn:!0}):x?x.defaultValue=v:o.set(h,{name:h,value:v,defaultValue:v,isOwn:!1})}}};s(e.default_vars??e.defaults,!1),s(e.vars,!1),s(e.own_vars??e.overrides??e.modified_vars,!0);let c=Array.from(o.values()).sort((l,d)=>l.isOwn!==d.isOwn?l.isOwn?-1:1:l.name.localeCompare(d.name));return{id:t,path:i,name:n,kind:r,vars:c}}var Kr=class{constructor(e,t){this.cb=e;this.signal=t;this.barEl=p("div","wb-live-bar"),this.barEl.hidden=!0,this.splitUrlBadge=p("span","wb-live-split-url mono",""),this.splitOpenTabLink=p("a","wb-icon-mini","↗"),this.splitOpenTabLink.target="_blank",this.splitOpenTabLink.rel="noopener noreferrer",this.splitOpenTabLink.title=b("liveOpenTab"),this.splitOpenTabLink.onclick=s=>{if(Yn()){s.preventDefault();let c=this.splitOpenTabLink.href;if(c){let l=window.location.origin&&window.location.origin!=="null"?window.location.origin:"*";window.parent.postMessage({type:"dmrun:open-external-url",url:c},l)}}};let i=p("button","wb-icon-mini","↻");i.type="button",i.title=b("liveReloadView"),i.onclick=()=>{if(this.iframeLoadedUrl){let s=this.iframeLoadedUrl;this.iframeEl.src="about:blank",requestAnimationFrame(()=>{!this.signal.aborted&&this.splitOpen&&(this.iframeEl.src=s)})}};let n=p("button","wb-icon-mini","×");n.type="button",n.title=b("liveSplitClose"),n.onclick=()=>{this.setSplitOpen(!1)},this.iframeEl=p("iframe","wb-live-iframe"),this.iframeEl.name="dmrun-live-preview",this.iframeEl.setAttribute("title",b("liveWebGpuView")),this.iframeEl.setAttribute("allow","fullscreen; pointer-lock"),this.splitNoticeEl=p("div","wb-live-split-notice"),this.splitNoticeEl.hidden=!0;let r=p("div","wb-live-split-head",p("span","wb-live-split-title",b("liveWebGpuView")),this.splitUrlBadge,p("div","wb-live-split-acts",i,this.splitOpenTabLink,n));this.splitPaneEl=p("section","wb-live-split",r,this.splitNoticeEl,this.iframeEl),this.splitPaneEl.hidden=!0,this.splitResizerEl=p("div","wb2-resizer wb-live-split-resizer"),this.splitResizerEl.hidden=!0,this.wireSplitResizer(),this.vvHeadEl=p("div","wb-insp-head wb-vv-head"),this.vvAtomsEl=p("div","wb-vv-atoms-sec"),this.vvVarsEl=p("div","wb-vv-vars-sec"),this.vvPanelEl=p("div","wb-vv-panel",this.vvHeadEl,this.vvAtomsEl,this.vvVarsEl),t.addEventListener("abort",()=>{this.stopPolling(),this.stopBootTimer(),this.startAbortCtrl?.abort(),this.startAbortCtrl=null},{once:!0}),window.addEventListener("beforeunload",s=>{this.isAttachedExternal()&&this.paused&&(s.preventDefault(),s.returnValue=H("当前挂载的在线服务器仍处于暂停状态，关闭页面不会自动恢复运行！","The attached live server is still PAUSED; closing this tab will NOT resume it!"))},{signal:t}),window.addEventListener("dmrun-studio-attach-instance",s=>{let c=s.detail,l=typeof c?.instanceId=="string"?c.instanceId.trim():"";l&&this.requestAutoAttachInstance(l)},{signal:t});let o=document.documentElement.dataset.pendingLiveInstance?.trim()||(()=>{try{return new URLSearchParams(window.location.search).get("instance")?.trim()||""}catch{return""}})();o&&(delete document.documentElement.dataset.pendingLiveInstance,queueMicrotask(()=>{this.signal.aborted||this.requestAutoAttachInstance(o)})),this.renderBar(),this.renderVvPanel()}cb;signal;barEl;splitPaneEl;splitResizerEl;vvPanelEl;barOpen=!1;splitOpen=!1;logsExpanded=!1;phase="idle";sessionMode="";paused=!0;tick=0;httpUrl="";instanceId="";instanceName="";studioInstances=[];selectedStudioInstanceId="";pendingAutoAttachInstanceId="";errorMsg="";bootLogs=[];snapshots=[];stationZLevels=[];liveMaxX=255;liveMaxY=255;liveMaxZ=1;liveCurrentMap=null;liveZLevels=[];selectedSnapshot="";checkpointSeq=1;busyAction=!1;stopping=!1;checkedInitialStatus=!1;liveClients=[];selectedClientCkey="";actorToolsOpen=!1;clientsFetchInFlight=!1;lastClientsFetchMs=0;attachUrlValue="http://127.0.0.1:8380";attachTokenValue="";checkpointInputValue="";pollTimer=0;pollInFlight=!1;bootElapsedTimer=0;bootStartedAtMs=0;elapsedMs=0;startAbortCtrl=null;sessionOpSeq=0;iframeEl;splitNoticeEl;iframeLoadedUrl="";splitUrlBadge;splitOpenTabLink;vvTile=null;vvAtoms=[];vvSelectedId=null;vvSelectedObj=null;vvTileLoading=!1;vvObjLoading=!1;vvVarFilter="";vvError="";renderedPhase=null;statusPillEl=null;pushBtnEl=null;bootPillEl=null;bootTailEl=null;bootLogsEl=null;vvHeadEl;vvAtomsEl;vvVarsEl;get isOpen(){return this.barOpen}get isActive(){return this.phase==="booting"||this.phase==="ready"}get isReady(){return this.phase==="ready"}get isSplitOpen(){return this.splitOpen&&this.phase==="ready"&&!!this.httpUrl}get currentPhase(){return this.phase}toggleBar(){this.barOpen=!this.barOpen,this.barEl.hidden=!this.barOpen,this.barOpen&&(!this.checkedInitialStatus||this.phase==="idle")&&!Y.demo&&(this.checkedInitialStatus=!0,this.fetchStatus(!0)),this.renderBar(),this.cb.onStateChanged()}openBar(){this.barOpen||(this.barOpen=!0,this.barEl.hidden=!1,(!this.checkedInitialStatus||this.phase==="idle")&&!Y.demo&&(this.checkedInitialStatus=!0,this.fetchStatus(!0)),this.renderBar(),this.cb.onStateChanged())}requestAutoAttachInstance(e){let t=e.trim();if(!(!t||this.signal.aborted)&&(document.documentElement.dataset.pendingLiveInstance===t&&delete document.documentElement.dataset.pendingLiveInstance,this.selectedStudioInstanceId=t,this.barOpen||(this.barOpen=!0,this.barEl.hidden=!1,this.renderBar(),this.cb.onStateChanged()),!Y.demo)){if(this.phase==="ready"&&this.instanceId===t){this.pendingAutoAttachInstanceId="";return}if(!this.checkedInitialStatus){this.pendingAutoAttachInstanceId=t,this.checkedInitialStatus=!0,this.fetchStatus(!0);return}if(this.pollInFlight){this.pendingAutoAttachInstanceId=t;return}this.pendingAutoAttachInstanceId="",this.attachStudioInstance(t)}}setSplitOpen(e){let t=e&&this.phase==="ready"&&!!this.httpUrl;this.splitOpen=t,this.splitPaneEl.hidden=!t,this.splitResizerEl.hidden=!t,t&&this.syncIframeUrl(),this.renderBar(),this.cb.onStateChanged()}notifyDocDirtyChanged(){this.barOpen&&this.phase==="ready"&&this.renderBar()}onTileSelected(e){if(!e)return;let t=this.cb.getDoc().z,i=!this.vvTile||this.vvTile.x!==e.x||this.vvTile.y!==e.y||this.vvTile.z!==t;this.vvTile={x:e.x,y:e.y,z:t},this.phase==="ready"&&i?this.inspectLiveTile(e.x,e.y,t):i&&this.renderVvPanel()}async inspectLiveTile(e,t,i=this.cb.getDoc().z){if(this.vvTile={x:e,y:t,z:i},this.phase!=="ready"){this.renderVvPanel();return}this.vvTileLoading=!0,this.vvError="",this.renderVvPanel();try{let n=this.resolveLiveTileCoords(e,t,i),r=await Y.request("atelier/live/vv/tile",{query:{x:n.x,y:n.y,z:n.z},signal:this.signal});if(this.signal.aborted||!this.vvTile||this.vvTile.x!==e||this.vvTile.y!==t||this.vvTile.z!==i)return;if(this.vvAtoms=ap(r),this.vvSelectedId&&this.vvAtoms.some(o=>String(o.id)===this.vvSelectedId))this.inspectLiveObj(this.vvSelectedId);else if(this.vvAtoms.length>0){let o=String(this.vvAtoms[0].id);this.vvSelectedId=o,this.inspectLiveObj(o)}else this.vvSelectedId=null,this.vvSelectedObj=null}catch(n){if(this.signal.aborted)return;this.vvError=n.message||b("error"),this.vvAtoms=[],this.vvSelectedId=null,this.vvSelectedObj=null}finally{this.vvTileLoading=!1,this.renderVvPanel()}}async inspectLiveObj(e){let t=String(e);if(this.vvSelectedId=t,this.phase==="ready"){this.vvObjLoading=!0,this.renderVvPanel();try{let i=await Y.request("atelier/live/vv/obj",{query:{id:t},signal:this.signal});if(this.signal.aborted||this.vvSelectedId!==t)return;this.vvSelectedObj=sp(i)}catch(i){if(this.signal.aborted)return;j(i.message||b("error"),!0)}finally{this.vvObjLoading=!1,this.renderVvPanel()}}}startPolling(){this.pollTimer||this.signal.aborted||(this.pollTimer=window.setInterval(()=>{if(this.signal.aborted){this.stopPolling();return}this.phase==="booting"||this.phase==="ready"?(this.fetchStatus(!1),this.phase==="ready"&&Date.now()-this.lastClientsFetchMs>=3e3&&this.refreshLiveClients(!1)):this.stopPolling()},tp))}stopPolling(){this.pollTimer&&(clearInterval(this.pollTimer),this.pollTimer=0)}startBootTimer(){this.bootElapsedTimer||this.signal.aborted||(this.bootElapsedTimer=window.setInterval(()=>{if(this.signal.aborted||this.phase!=="booting"){this.stopBootTimer();return}this.bootPillEl&&(this.bootPillEl.textContent=this.formatBootPillText())},1e3))}stopBootTimer(){this.bootElapsedTimer&&(clearInterval(this.bootElapsedTimer),this.bootElapsedTimer=0)}formatBootPillText(){let e=this.bootStartedAtMs>0?Math.max(this.elapsedMs,Date.now()-this.bootStartedAtMs):this.elapsedMs,t=Math.max(0,Math.floor(e/1e3));return`${b("liveBooting")} (${t}s)`}createTimedSignal(e){let t=new AbortController,i=!1,n=()=>t.abort();this.signal.aborted?t.abort():this.signal.addEventListener("abort",n,{once:!0});let r=window.setTimeout(()=>{i=!0,t.abort()},e);return{controller:t,isTimedOut:()=>i,cleanup:()=>{clearTimeout(r),this.signal.removeEventListener("abort",n)}}}applyStatus(e){let t=(e.state??e.status??"").toLowerCase(),i=this.phase,n=this.httpUrl,r=`${this.liveCurrentMap?.name??""}|${this.liveZLevels.length}|${this.liveMaxZ}`,o=this.studioInstances.map(g=>`${g.id}:${g.name}`).join("|");Array.isArray(e.studio_instances)&&(this.studioInstances=e.studio_instances.filter(g=>!!(g&&g.id)),this.studioInstances.length>0&&!this.studioInstances.some(g=>g.id===this.selectedStudioInstanceId)&&(this.selectedStudioInstanceId=this.studioInstances[0].id),this.studioInstances.length>0&&this.attachUrlValue==="http://127.0.0.1:8380"&&(this.attachUrlValue=this.studioInstances[0].base_url||this.attachUrlValue)),e.mode==="attached"||e.mode==="managed"?this.sessionMode=e.mode:(t==="idle"||e.active===!1)&&(this.sessionMode=""),typeof e.instance_id=="string"?this.instanceId=e.instance_id:(t==="idle"||e.active===!1)&&(this.instanceId=""),typeof e.instance_name=="string"?this.instanceName=e.instance_name:(t==="idle"||e.active===!1)&&(this.instanceName="");let s=e.boot_logs??e.logs;Array.isArray(s)&&(this.bootLogs=s.slice(-200)),t==="exited"?(this.phase="error",this.errorMsg=e.error||(e.exit_code!==void 0&&e.exit_code!==null?`Live VM exited (code ${e.exit_code})`:b("liveStartError")),this.stopPolling(),this.stopBootTimer(),this.bootStartedAtMs=0,this.elapsedMs=0,this.splitOpen&&(this.splitOpen=!1,this.splitPaneEl.hidden=!0,this.splitResizerEl.hidden=!0)):t==="error"||t==="failed"||e.error?(this.phase="error",this.errorMsg=e.error||b("liveStartError"),this.stopPolling(),this.stopBootTimer(),this.bootStartedAtMs=0,this.elapsedMs=0,this.splitOpen&&(this.splitOpen=!1,this.splitPaneEl.hidden=!0,this.splitResizerEl.hidden=!0)):t==="starting"||t==="booting"||t==="compiling"?(this.phase="booting",this.errorMsg="",typeof e.elapsed_ms=="number"&&Number.isFinite(e.elapsed_ms)&&e.elapsed_ms>=0?(this.elapsedMs=e.elapsed_ms,this.bootStartedAtMs=Date.now()-e.elapsed_ms):this.bootStartedAtMs||(this.bootStartedAtMs=Date.now()),this.startPolling(),this.startBootTimer()):t==="ready"||t==="paused"||t==="running"||e.active===!0?(this.phase="ready",this.errorMsg="",this.stopBootTimer(),this.bootStartedAtMs=0,this.elapsedMs=0,this.startPolling()):(this.phase="idle",this.errorMsg="",this.stopPolling(),this.stopBootTimer(),this.bootStartedAtMs=0,this.elapsedMs=0,this.splitOpen&&(this.splitOpen=!1,this.splitPaneEl.hidden=!0,this.splitResizerEl.hidden=!0)),typeof e.paused=="boolean"?this.paused=e.paused:t==="paused"?this.paused=!0:(t==="running"||e.running===!0)&&(this.paused=!1);let c=e.tick??e.ticks??e.tick_count;typeof c=="number"&&Number.isFinite(c)&&(this.tick=c);let l=this.studioInstances.find(g=>this.instanceId&&g.id===this.instanceId||e.http_url&&g.base_url&&g.base_url.replace(/\/+$/,"").toLowerCase()===e.http_url.replace(/\/+$/,"").toLowerCase()),d=rp(e,l);d?this.httpUrl=d:this.phase==="idle"&&(this.httpUrl="",this.iframeLoadedUrl="",this.iframeEl.src="about:blank");let h=e.snapshots??e.checkpoints;Array.isArray(h)&&(this.snapshots=h,h.length>0&&!h.includes(this.selectedSnapshot)&&(this.selectedSnapshot=h[h.length-1])),Array.isArray(e.station_z_levels)?this.stationZLevels=e.station_z_levels.map(g=>Number(g)).filter(g=>Number.isFinite(g)&&g>=1):this.phase==="idle"&&(this.stationZLevels=[]);let f=e.maxx??e.world_maxx,v=e.maxy??e.world_maxy,x=e.maxz??e.world_maxz;if(typeof f=="number"&&Number.isFinite(f)&&f>=1&&(this.liveMaxX=Math.floor(f)),typeof v=="number"&&Number.isFinite(v)&&v>=1&&(this.liveMaxY=Math.floor(v)),typeof x=="number"&&Number.isFinite(x)&&x>=1&&(this.liveMaxZ=Math.floor(x)),e.current_map&&typeof e.current_map=="object"?this.liveCurrentMap=e.current_map:this.phase==="idle"&&(this.liveCurrentMap=null),Array.isArray(e.z_levels)&&e.z_levels.length>0?this.liveZLevels=e.z_levels.filter(g=>g&&typeof g.z=="number"&&Number.isFinite(g.z)&&g.z>=1).map(g=>({z:Math.floor(g.z),name:String(g.name||`Z${g.z}`),traits:Array.isArray(g.traits)?g.traits.map(String):[],is_station:!!g.is_station})):this.phase==="idle"&&(this.liveZLevels=[]),this.splitOpen&&this.phase==="ready"&&this.httpUrl&&this.syncIframeUrl(),(this.phase==="idle"||this.phase==="error")&&(this.liveClients=[],this.selectedClientCkey="",this.actorToolsOpen=!1),i!=="ready"&&this.phase==="ready"){let g=this.cb.getSelectedTile();g&&this.inspectLiveTile(g.x,g.y,this.cb.getDoc().z),this.refreshLiveClients(!0)}let k=this.studioInstances.map(g=>`${g.id}:${g.name}`).join("|"),P=`${this.liveCurrentMap?.name??""}|${this.liveZLevels.length}|${this.liveMaxZ}`;if(this.renderBar(i!==this.phase||o!==k||n!==this.httpUrl||r!==P),i!==this.phase&&(this.renderVvPanel(),this.cb.onStateChanged()),this.pendingAutoAttachInstanceId&&!Y.demo&&!this.signal.aborted){let g=this.pendingAutoAttachInstanceId;this.pendingAutoAttachInstanceId="",this.phase==="ready"&&this.instanceId===g||(this.selectedStudioInstanceId=g,this.attachStudioInstance(g))}}syncIframeUrl(){if(!this.httpUrl)return;if(rs(this.httpUrl)){this.splitUrlBadge.textContent=this.httpUrl,this.splitOpenTabLink.hidden=!0,this.splitOpenTabLink.removeAttribute("href"),this.iframeLoadedUrl="",this.iframeEl.src="about:blank",this.iframeEl.hidden=!0,this.splitNoticeEl.hidden=!1,this.splitNoticeEl.replaceChildren(p("strong","",H("无法在远程浏览器中打开回环地址 "+this.httpUrl,"Cannot open loopback address "+this.httpUrl+" from a remote browser")),p("p","muted",H("当前 Studio 部署在远程服务器，但该实机没有配置公开访问地址（public_url）。请在「服主台 → 实例设置」中填写该服务器的公开 URL（如 https://spacestation14cn.com/play/），或通过「连接服主台实例」重新附加。","Studio is hosted remotely, but this live target has no public_url configured. Set public_url in Operator → Instance Settings (e.g. https://your-domain/play/) and re-attach via the Operator instance button.")));return}this.splitNoticeEl.hidden=!0,this.iframeEl.hidden=!1,this.splitOpenTabLink.hidden=!1;let e=El(this.httpUrl);this.splitUrlBadge.textContent=this.httpUrl,this.splitOpenTabLink.href=e,this.iframeLoadedUrl!==e&&(this.iframeLoadedUrl=e,this.iframeEl.src=e)}async fetchStatus(e=!1){if(this.pollInFlight||this.signal.aborted||Y.demo)return;let t=this.sessionOpSeq;this.pollInFlight=!0;try{let i=await Y.request("atelier/live/status",{signal:this.signal});if(this.signal.aborted||t!==this.sessionOpSeq)return;this.applyStatus(i??{})}catch(i){if(this.signal.aborted||t!==this.sessionOpSeq)return;if(!e){let n=i.status;(n===404||n===501)&&this.stopPolling()}}finally{this.pollInFlight=!1}}async startManaged(){if(this.busyAction||this.stopping)return;if(Y.demo){j(b("liveDemoUnavailable"),!0);return}let e=++this.sessionOpSeq,t=this.createTimedSignal(pn);this.startAbortCtrl=t.controller,this.busyAction=!0,this.errorMsg="",this.bootLogs=[],this.bootStartedAtMs=Date.now(),this.elapsedMs=0,this.phase="booting",this.logsExpanded=!0,this.startBootTimer(),this.renderBar(),this.cb.onStateChanged();try{let i=this.cb.getDoc(),n=this.cb.getIndex(),r=await Y.request("atelier/live/start",{method:"POST",body:{...n?.dme?{dme:n.dme}:{},...i.path?{map_path:i.path}:{},start_paused:!0},signal:t.controller.signal});if(this.signal.aborted||e!==this.sessionOpSeq)return;this.applyStatus(r??{state:"booting"}),(this.phase==="booting"||this.phase==="ready")&&(this.startPolling(),j(b("liveStartedToast")))}catch(i){if(this.signal.aborted||e!==this.sessionOpSeq)return;this.phase="error",this.errorMsg=t.isTimedOut()?`Live start request timed out after ${Math.round(pn/1e3)}s — check Studio logs or workspace .dme and retry.`:i.message||b("liveStartError"),this.stopPolling(),this.stopBootTimer(),j(this.errorMsg,!0)}finally{t.cleanup(),this.startAbortCtrl===t.controller&&(this.startAbortCtrl=null),e===this.sessionOpSeq&&(this.busyAction=!1,this.renderBar(),this.renderVvPanel(),this.cb.onStateChanged())}}async attachStudioInstance(e){if(this.busyAction||this.stopping)return;if(Y.demo){j(b("liveDemoUnavailable"),!0);return}let t=(e??this.selectedStudioInstanceId??this.studioInstances[0]?.id??"").trim();if(!t){j(b("liveAttachUrlHint"),!0);return}let i=++this.sessionOpSeq,n=this.createTimedSignal(pn);this.startAbortCtrl=n.controller,this.busyAction=!0,this.errorMsg="",this.bootLogs=[],this.bootStartedAtMs=Date.now(),this.elapsedMs=0,this.phase="booting",this.startBootTimer(),this.renderBar(),this.cb.onStateChanged();try{let r=await Y.request("atelier/live/start",{method:"POST",body:{instance_id:t},signal:n.controller.signal});if(this.signal.aborted||i!==this.sessionOpSeq)return;this.applyStatus(r??{state:"ready"}),(this.phase==="booting"||this.phase==="ready")&&(this.startPolling(),j(b("liveAttachedToast")))}catch(r){if(this.signal.aborted||i!==this.sessionOpSeq)return;this.phase="error",this.errorMsg=n.isTimedOut()?`Live attach request timed out after ${Math.round(pn/1e3)}s.`:r.message||b("liveStartError"),this.stopPolling(),this.stopBootTimer(),j(this.errorMsg,!0)}finally{n.cleanup(),this.startAbortCtrl===n.controller&&(this.startAbortCtrl=null),i===this.sessionOpSeq&&(this.busyAction=!1,this.renderBar(),this.renderVvPanel(),this.cb.onStateChanged())}}async attachExisting(){if(this.busyAction||this.stopping)return;if(Y.demo){j(b("liveDemoUnavailable"),!0);return}let e=this.attachUrlValue.trim();if(!e){j(b("liveAttachUrlHint"),!0);return}let t=++this.sessionOpSeq,i=this.createTimedSignal(pn);this.startAbortCtrl=i.controller,this.busyAction=!0,this.errorMsg="",this.bootLogs=[],this.bootStartedAtMs=Date.now(),this.elapsedMs=0,this.phase="booting",this.startBootTimer(),this.renderBar(),this.cb.onStateChanged();try{let n=await Y.request("atelier/live/start",{method:"POST",body:{target_url:e,...this.attachTokenValue.trim()?{admin_token:this.attachTokenValue.trim()}:{}},signal:i.controller.signal});if(this.signal.aborted||t!==this.sessionOpSeq)return;this.applyStatus(n??{state:"ready",http_url:e}),(this.phase==="booting"||this.phase==="ready")&&(this.startPolling(),j(b("liveAttachedToast")))}catch(n){if(this.signal.aborted||t!==this.sessionOpSeq)return;this.phase="error",this.errorMsg=i.isTimedOut()?`Live attach request timed out after ${Math.round(pn/1e3)}s.`:n.message||b("liveStartError"),this.stopPolling(),this.stopBootTimer(),j(this.errorMsg,!0)}finally{i.cleanup(),this.startAbortCtrl===i.controller&&(this.startAbortCtrl=null),t===this.sessionOpSeq&&(this.busyAction=!1,this.renderBar(),this.renderVvPanel(),this.cb.onStateChanged())}}async stop(){if(this.stopping)return;this.sessionOpSeq++,this.stopping=!0,this.stopPolling(),this.stopBootTimer(),this.startAbortCtrl?.abort(),this.startAbortCtrl=null,this.busyAction=!0,this.renderBar();let e=this.createTimedSignal(ip);try{if(!Y.demo){if(this.isAttachedExternal()&&this.paused)try{await Y.request("atelier/live/resume",{method:"POST",body:{},signal:e.controller.signal}),this.paused=!1,j(H("断开挂载前已自动恢复在线服务器运行","Automatically resumed attached live server before detaching"))}catch{}await Y.request("atelier/live/stop",{method:"POST",body:{},signal:e.controller.signal})}}catch(t){!this.signal.aborted&&!e.isTimedOut()&&j(t.message||b("error"),!0)}finally{e.cleanup(),this.stopping=!1,this.busyAction=!1,this.phase="idle",this.paused=!0,this.tick=0,this.bootStartedAtMs=0,this.elapsedMs=0,this.httpUrl="",this.iframeLoadedUrl="",this.iframeEl.src="about:blank",this.bootLogs=[],this.stationZLevels=[],this.liveCurrentMap=null,this.liveZLevels=[],this.errorMsg="",this.splitOpen=!1,this.splitPaneEl.hidden=!0,this.splitResizerEl.hidden=!0,this.vvAtoms=[],this.vvSelectedId=null,this.vvSelectedObj=null,this.renderBar(),this.renderVvPanel(),this.cb.onStateChanged(),j(b("liveStoppedToast"))}}async runLivePost(e,t={},i){if(!(this.busyAction||this.signal.aborted)){this.busyAction=!0,this.renderBar();try{let n=await Y.request(e,{method:"POST",body:t,signal:this.signal});if(this.signal.aborted)return;if(n&&typeof n=="object"){typeof n.paused=="boolean"&&(this.paused=n.paused);let r=n.tick??n.ticks??n.tick_count;typeof r=="number"&&Number.isFinite(r)&&(this.tick=r),Array.isArray(n.snapshots)&&(this.snapshots=n.snapshots)}return i&&j(i),n}catch(n){this.signal.aborted||j(n.message||b("error"),!0);return}finally{this.busyAction=!1,this.renderBar()}}}isAttachedExternal(){return this.phase==="ready"&&this.sessionMode==="attached"}confirmExternalPauseAction(e,t=1){if(!this.isAttachedExternal()||this.paused)return Promise.resolve(!0);let i=this.instanceName||this.instanceId||this.httpUrl||H("在线服务器","Live Server"),n=this.liveClients.length,r=e==="step"?H(`单步推进 (+${t} tick 并进入暂停)`,`Step (+${t} tick & pause)`):H("暂停世界仿真","Pause world simulation");return new Promise(o=>{let s=!1,c=x=>{s||(s=!0,o(x))},l=p("button","wb-live-btn",H("取消","Cancel"));l.type="button";let d=p("button","wb-live-btn danger",H("确认暂停该服务器","Confirm Pause Server"));d.type="button";let h=p("p","",H(`即将对当前挂载的在线服务器「${i}」执行「${r}」。暂停后整个世界的 tick 会立即冻结，所有在线玩家（当前已知 ${n} 人）会停止响应，新玩家也无法进服，直到您手动点击「继续」恢复！`,`You are about to run "${r}" on attached live server "${i}". Pausing immediately freezes all world ticks (${n} connected clients) and blocks new player logins until you click Resume!`)),f=We(H("如果只是想推送地图修改、查看变量或拉取区块，无需暂停服务器，直接操作即可。","Tip: Pushing map patches, inspecting variables (VV), or pulling tiles does NOT require pausing the server.")),v=Ut(H("⚠ 确认暂停在线服务器？","⚠ Pause Attached Live Server?"),p("div","stack",h,f,Tt(l,d)));v.classList.add("wb-dialog"),l.onclick=()=>{c(!1),v.close()},d.onclick=()=>{c(!0),v.close()},v.addEventListener("close",()=>c(!1),{once:!0})})}async togglePauseResume(){if(this.paused)await this.runLivePost("atelier/live/resume",{})!==void 0&&(this.paused=!1,this.renderBar());else{if(!await this.confirmExternalPauseAction("pause"))return;await this.runLivePost("atelier/live/pause",{})!==void 0&&(this.paused=!0,this.renderBar())}}resolveLiveZ(e){let t=this.cb.getDoc();if(t.isLiveSnapshot&&typeof t.liveZ=="number"&&t.liveZ>=1)return t.liveZ;if(this.stationZLevels.length>0){let i=Math.max(0,Math.min(this.stationZLevels.length-1,Math.round(e)-1));return this.stationZLevels[i]}return e}resolveLiveTileCoords(e,t,i){let n=this.cb.getDoc(),r=n.isLiveSnapshot?Math.max(1,n.liveOriginX||1):1,o=n.isLiveSnapshot?Math.max(1,n.liveOriginY||1):1,s=this.liveMaxX>0?this.liveMaxX:1024,c=this.liveMaxY>0?this.liveMaxY:1024,l=this.liveMaxZ>0?this.liveMaxZ:256;return{x:Math.max(1,Math.min(s,Math.round(e)+r-1)),y:Math.max(1,Math.min(c,Math.round(t)+o-1)),z:Math.max(1,Math.min(l,this.resolveLiveZ(i)))}}getEffectiveLiveZLevels(){if(this.liveZLevels.length>0)return this.liveZLevels;let e=Math.max(1,this.liveMaxZ),t=[];for(let i=1;i<=e;i++){let n=this.stationZLevels.includes(i);t.push({z:i,name:n?H(`主站 Z${i}`,`Station Z${i}`):`Z${i}`,traits:n?["Station"]:[],is_station:n})}return t}resolveEditorZ(e,t){if(this.stationZLevels.length>0){let i=this.stationZLevels.indexOf(e);if(i>=0)return i+1}return e===this.resolveLiveZ(t)?t:e}resolveControlTargetCoords(){let e=this.cb.getDoc();if(this.cb.getControlTargetTile){let s=this.cb.getControlTargetTile();return{x:Math.max(1,Math.min(e.width,Math.round(s.x))),y:Math.max(1,Math.min(e.height,Math.round(s.y))),z:s.z||e.z}}let t=this.cb.getSelectedTile();if((this.cb.isSelectedTileExplicit?this.cb.isSelectedTileExplicit():!!t)&&t)return{x:Math.max(1,Math.min(e.width,Math.round(t.x))),y:Math.max(1,Math.min(e.height,Math.round(t.y))),z:e.z};let n=this.cb.getViewportCaptureBounds(),r=Math.round(n.x+Math.max(0,n.width-1)/2),o=Math.round(n.y+Math.max(0,n.height-1)/2);return{x:Math.max(1,Math.min(e.width,r)),y:Math.max(1,Math.min(e.height,o)),z:n.z||e.z}}focusLiveIframe(){this.splitOpen&&requestAnimationFrame(()=>{if(!(this.signal.aborted||!this.splitOpen))try{this.iframeEl.focus(),this.iframeEl.contentWindow?.focus()}catch{}})}async waitForLiveClientConnected(e=ns){let t=Date.now()+e;for(;!this.signal.aborted&&Date.now()<t;){try{let i=await Y.request("atelier/live/clients",{signal:this.signal});if(Array.isArray(i?.clients)&&i.clients.length>0)return!0}catch{}await new Promise(i=>{let n=window.setTimeout(i,np),r=()=>{clearTimeout(n),i()};this.signal.aborted?(clearTimeout(n),i()):this.signal.addEventListener("abort",r,{once:!0})})}return!1}isNoConnectedClientError(e){if(!e||typeof e!="object")return!1;let t=e.status,i=e instanceof Error?e.message:String(e);return t===409&&i.includes("no_connected_client")}isTargetClientRequiredError(e){if(!e||typeof e!="object")return!1;let t=e.status,i=e instanceof Error?e.message:String(e);return t===400&&i.includes("target_client_required")}getSelectedClientInfo(){return this.selectedClientCkey?this.liveClients.find(e=>e.ckey===this.selectedClientCkey)??null:null}resolveSafeControlCkey(){return this.selectedClientCkey?{ok:!0,ckey:this.selectedClientCkey}:this.sessionMode==="managed"&&this.liveClients.length<=1?{ok:!0,ckey:this.liveClients[0]?.ckey}:(this.actorToolsOpen=!0,this.refreshLiveClients(!0),this.renderBar(!0),j(H("请先在「角色工具」中明确选择目标玩家，避免误操作影响其他在线玩家。","Select a target player in Actor Tools first so other online players are not affected."),!0),{ok:!1})}async refreshLiveClients(e=!1){if(!(this.phase!=="ready"||Y.demo||this.signal.aborted)&&!(this.clientsFetchInFlight&&!e)){this.clientsFetchInFlight=!0,this.lastClientsFetchMs=Date.now();try{let t=await Y.request("atelier/live/clients",{signal:this.signal});if(this.signal.aborted||this.phase!=="ready")return;let i=Array.isArray(t?.clients)?t.clients:[],n=this.liveClients.map(s=>`${s.ckey}:${s.mob_id??""}:${s.x??""},${s.y??""},${s.z??""}`).join("|"),r=i.map(s=>`${s.ckey}:${s.mob_id??""}:${s.x??""},${s.y??""},${s.z??""}`).join("|");this.liveClients=i,this.selectedClientCkey&&i.some(s=>s.ckey===this.selectedClientCkey)||(this.selectedClientCkey=this.sessionMode==="managed"&&i.length===1?i[0].ckey:""),(n!==r||this.actorToolsOpen)&&(this.renderBar(!1),this.renderVvPanel())}catch{}finally{this.clientsFetchInFlight=!1}}}locateSelectedClientOnMap(){let e=this.getSelectedClientInfo();if(!e){j(H("请先选择要定位的玩家。","Select a player to locate first."),!0);return}if(typeof e.x!="number"||typeof e.y!="number"||typeof e.z!="number"){j(H(`${e.key||e.ckey} 当前不在地图格上（可能在容器或大厅中）。`,`${e.key||e.ckey} is not currently on a map tile.`),!0);return}let t=this.cb.getDoc();if(t.isLiveSnapshot){let s=Math.max(1,t.liveOriginX||1),c=Math.max(1,t.liveOriginY||1),l=t.liveZ??1;if(!(e.z===l&&e.x>=s&&e.x<s+t.width&&e.y>=c&&e.y<c+t.height)){j(H(`${e.key||e.ckey} 当前位于 (${e.x}, ${e.y}, Z${e.z})，不在当前拉取快照范围内（${s}..${s+t.width-1}, ${c}..${c+t.height-1}, Z${l}）。`,`${e.key||e.ckey} is at (${e.x}, ${e.y}, Z${e.z}), outside this snapshot (${s}..${s+t.width-1}, ${c}..${c+t.height-1}, Z${l}).`),!0);return}}let i=t.zLevels.length>0?Math.max(...t.zLevels):1,n=t.isLiveSnapshot?1:Math.max(1,Math.min(i,this.resolveEditorZ(e.z,t.z))),r=Math.max(1,Math.min(t.width,Math.round(e.x)-(t.isLiveSnapshot?(t.liveOriginX||1)-1:0))),o=Math.max(1,Math.min(t.height,Math.round(e.y)-(t.isLiveSnapshot?(t.liveOriginY||1)-1:0)));this.cb.onJumpToTile?.(r,o,n),this.inspectLiveTile(r,o,n),j(H(`已定位到 ${e.key||e.ckey} (${e.x}, ${e.y}, Z${e.z})`,`Located ${e.key||e.ckey} at (${e.x}, ${e.y}, Z${e.z})`))}async invokeLiveControl(e,t){if(this.busyAction||this.signal.aborted||this.phase!=="ready")return;let i=e.ckey?{ok:!0,ckey:e.ckey}:this.resolveSafeControlCkey();if(!i.ok)return;let n=i.ckey?{...e,ckey:i.ckey}:e;t.ensureSplitVisibleIfLoaded&&this.iframeLoadedUrl&&!this.splitOpen&&this.httpUrl&&this.setSplitOpen(!0);let r=o=>{typeof o?.paused=="boolean"&&(this.paused=o.paused),j(t.formatSuccess(o)),this.splitOpen&&this.focusLiveIframe(),this.vvTile&&this.inspectLiveTile(this.vvTile.x,this.vvTile.y,this.vvTile.z),this.refreshLiveClients(!0)};this.busyAction=!0,this.renderBar(),this.renderVvPanel();try{let o=await Y.request("atelier/live/control",{method:"POST",body:n,signal:this.signal});if(this.signal.aborted)return;r(o??{})}catch(o){if(this.signal.aborted)return;if(this.isTargetClientRequiredError(o)){this.actorToolsOpen=!0,this.refreshLiveClients(!0),j(H("当前有多个在线玩家，请先在「角色工具」中指定目标玩家后再操作。","Multiple players are online — choose an explicit target player in Actor Tools first."),!0);return}if(this.isNoConnectedClientError(o)&&this.sessionMode==="managed"){let s=Yn()&&!!this.httpUrl;s?this.openNativeGameWindow():(this.httpUrl&&!this.splitOpen&&this.setSplitOpen(!0),j(H("已打开实时画面，正在等待客户端自动连入…","Opened Live View — waiting for client to auto-connect…")));let c=await this.waitForLiveClientConnected(s?Math.max(ns,12e3):ns);if(this.signal.aborted)return;if(c)try{let l=await Y.request("atelier/live/control",{method:"POST",body:n,signal:this.signal});if(this.signal.aborted)return;r(l??{});return}catch(l){this.signal.aborted||j(l.message||b("error"),!0);return}j(H(`实时客户端尚未连入，请等待画面连接后再点击一次「${t.retryLabel}」`,`No live client connected yet — click "${t.retryLabel}" again once Live View connects.`),!0);return}j(o.message||b("error"),!0)}finally{this.busyAction=!1,this.renderBar(),this.renderVvPanel()}}async controlHumanAtTarget(){let e=this.cb.getDoc(),t=this.resolveControlTargetCoords(),i=this.resolveLiveTileCoords(t.x,t.y,t.z),n=!e.isLiveSnapshot&&this.stationZLevels.length===0;await this.invokeLiveControl({action:"human",x:i.x,y:i.y,z:i.z,...n?{relative_z:!0}:{},resume:!0},{retryLabel:H("操控角色","Control Character"),ensureSplitVisibleIfLoaded:!0,formatSuccess:r=>H(`已切换操控角色 ${r.mob_path||"/mob"} @ (${r.x??i.x}, ${r.y??i.y}, Z${r.z??i.z}) — 可直接使用 WASD 移动`,`Controlling ${r.mob_path||"/mob"} @ (${r.x??i.x}, ${r.y??i.y}, Z${r.z??i.z}) — use WASD to move`)})}async controlGhostAtTarget(){let e=this.cb.getDoc(),t=this.resolveControlTargetCoords(),i=this.resolveLiveTileCoords(t.x,t.y,t.z),n=!e.isLiveSnapshot&&this.stationZLevels.length===0;await this.invokeLiveControl({action:"ghost",x:i.x,y:i.y,z:i.z,...n?{relative_z:!0}:{},resume:!0},{retryLabel:H("自由视角","Free Ghost"),ensureSplitVisibleIfLoaded:!0,formatSuccess:r=>H(`已切换自由观察视角 @ (${r.x??i.x}, ${r.y??i.y}, Z${r.z??i.z})`,`Free Ghost camera active @ (${r.x??i.x}, ${r.y??i.y}, Z${r.z??i.z})`)})}async teleportToSelectedTile(){let e=this.cb.getDoc(),t=this.resolveControlTargetCoords(),i=this.resolveLiveTileCoords(t.x,t.y,t.z),n=!e.isLiveSnapshot&&this.stationZLevels.length===0;await this.invokeLiveControl({action:"teleport",x:i.x,y:i.y,z:i.z,...n?{relative_z:!0}:{},resume:!1},{retryLabel:H("传送到此格","Teleport Here"),ensureSplitVisibleIfLoaded:!0,formatSuccess:r=>H(`已传送到 (${r.x??i.x}, ${r.y??i.y}, Z${r.z??i.z})`,`Teleported to (${r.x??i.x}, ${r.y??i.y}, Z${r.z??i.z})`)})}async possessLiveMob(e){let t=Number(e);Number.isFinite(t)&&await this.invokeLiveControl({action:"possess",mob_id:t,resume:!0},{retryLabel:H("附身控制","Possess"),ensureSplitVisibleIfLoaded:!0,formatSuccess:i=>H(`已附身控制 #${i.mob_id??t} (${i.mob_path||"/mob"})`,`Possessing #${i.mob_id??t} (${i.mob_path||"/mob"})`)})}openNativeGameWindow(){if(!this.httpUrl||!Yn())return;if(rs(this.httpUrl)){j(H("当前远程实机仅绑定回环地址，未配置 public_url。请在服主台设置公开地址后再打开原生窗口。","Remote instance has no public_url configured — set public_url in Operator first."),!0);return}let e=Qr(),t={type:"dmrun:open-native-game",url:this.httpUrl,title:this.instanceName||"DMRun Live Mapping"};e||(t.playerName="Mapper"),window.parent.postMessage(t,window.location.origin),j(e?H(`已打开原生客户端窗口（${this.instanceName||this.httpUrl}）`,`Opened native client window (${this.instanceName||this.httpUrl})`):H("已打开原生客户端窗口（Mapper）","Opened native client window (Mapper)"))}async stepTicks(e){if(!await this.confirmExternalPauseAction("step",e))return;await this.runLivePost("atelier/live/step",{ticks:e})!==void 0&&(this.paused=!0,await this.fetchStatus(!0),this.vvTile&&this.inspectLiveTile(this.vvTile.x,this.vvTile.y,this.vvTile.z))}async saveCheckpoint(){let t=this.checkpointInputValue.trim()||`pre-test-${this.checkpointSeq++}`;await this.runLivePost("atelier/live/snapshot/save",{name:t},b("liveCheckpointSaved").replace("{name}",t))!==void 0&&(this.snapshots.includes(t)||(this.snapshots=[...this.snapshots,t]),this.selectedSnapshot=t,this.checkpointInputValue="",this.renderBar())}async rewindCheckpoint(){let e=this.selectedSnapshot||this.snapshots[this.snapshots.length-1];if(!e){j(b("liveNoCheckpoint"),!0);return}await this.runLivePost("atelier/live/snapshot/restore",{name:e},b("liveRewound").replace("{name}",e))!==void 0&&(this.paused=!0,await this.fetchStatus(!0),this.vvTile&&this.inspectLiveTile(this.vvTile.x,this.vvTile.y,this.vvTile.z))}async pushEditsToLive(){let e=this.cb.getDoc(),t=e.buildDiffEdits(!1);if(t.length===0){let r=this.cb.getSelectionRect();if(r){let o=Math.min(_i,r.width),s=Math.min(_i,r.height);for(let c=0;c<s;c++)for(let l=0;l<o;l++){let d=r.x+l,h=r.y+c,f=e.getStack(d,h);f&&t.push({x:d,y:h,z:e.z,stack:f.map(me)})}}else{let o=this.cb.getSelectedTile();if(o){let s=e.getStack(o.x,o.y);s&&t.push({x:o.x,y:o.y,z:e.z,stack:s.map(me)})}}}if(t.length===0){j(b("liveNothingToPush"));return}let i=t.map(r=>{let o=this.resolveLiveTileCoords(r.x,r.y,r.z);return{...r,x:o.x,y:o.y,z:o.z,...r.repeat?{repeat:r.repeat.map(([s,c,l])=>{let d=this.resolveLiveTileCoords(s,c,l);return[d.x,d.y,d.z]})}:{}}});await this.runLivePost("atelier/live/patch",{edits:i},b("livePushedToast").replace("{n}",String(i.length)))!==void 0&&this.vvTile&&this.inspectLiveTile(this.vvTile.x,this.vvTile.y,this.vvTile.z)}async openLiveServerMap(){let e=this.liveCurrentMap?.map_files?.filter(t=>!!(t&&t.trim()))??[];if(e.length===0||!this.cb.onOpenWorkspaceMap){j(H("当前实机未上报源码 .dmm 路径，可直接用「↓ 从实机拉回」拉取整层快照。","Live server did not report a source .dmm file path; use Pull from Live to capture a snapshot."),!0);return}try{await this.cb.onOpenWorkspaceMap(e[0])}catch(t){this.signal.aborted||j(t.message||b("error"),!0)}}async captureRectChunked(e){let t=Math.max(1,this.liveMaxX),i=Math.max(1,this.liveMaxY),n=Math.max(1,Math.min(t,Math.round(e.x))),r=Math.max(1,Math.min(i,Math.round(e.y))),o=Math.max(1,Math.min(t-n+1,Math.round(e.width))),s=Math.max(1,Math.min(i-r+1,Math.round(e.height))),c=new Array(o*s).fill(null),l=[];for(let h=0;h<s;h+=_i)for(let f=0;f<o;f+=_i)l.push({cx:n+f,cy:r+h,cw:Math.min(_i,o-f),ch:Math.min(_i,s-h)});let d=0;for(let h=0;h<l.length;h++){if(this.signal.aborted||e.cancelSignal?.aborted)throw new Error(H("已取消拉回","Live capture cancelled"));let f=l[h];e.onProgress?.(h,l.length);let v={x:f.cx,y:f.cy,z:e.z,width:f.cw,height:f.ch};e.stripRuntimeNoise&&(v.strip_runtime_noise=!0);let x=await Y.request("atelier/live/capture",{method:"POST",body:v,signal:e.cancelSignal??this.signal}),k=Array.isArray(x?.tiles)?x.tiles:Array.isArray(x?.edits)?x.edits:[];for(let P=0;P<k.length;P++){let g=k[P];if(!g||Array.isArray(g)||typeof g!="object"||!("stack"in g))continue;let T=g,L=Number(T.x),y=Number(T.y);if(!Number.isFinite(L)||!Number.isFinite(y))continue;let w=Math.round(L)-n,_=Math.round(y)-r;if(w<0||w>=o||_<0||_>=s)continue;let C=(Array.isArray(T.stack)?T.stack:[]).map(as).filter(E=>E!==null);C.length>0&&(c[_*o+w]=C,d++)}e.onProgress?.(h+1,l.length)}return{tiles:c,capturedCount:d}}openLivePullDialog(){if(this.busyAction||this.signal.aborted||this.phase!=="ready")return;this.refreshLiveClients(!1);let e=this.cb.getDoc(),t=this.getEffectiveLiveZLevels(),i=this.resolveLiveZ(e.z),n=this.cb.getViewportCaptureBounds(),r=this.resolveLiveTileCoords(n.x,n.y,n.z||e.z),o=Math.max(1,Math.min(this.liveMaxX-r.x+1,Math.round(n.width))),s=Math.max(1,Math.min(this.liveMaxY-r.y+1,Math.round(n.height))),c=t.some(A=>A.z===i)?i:t[0]?.z??1,l="ruin_area",d="virtual",h=!1,f=64,v=2,x=null,k="",P=!1,g="",T=[],L=!1,y=null,w=p("div","wb-pull-banner"),_=this.liveCurrentMap?.name?H(`当前实机地图：${this.liveCurrentMap.name}（${this.liveMaxX}×${this.liveMaxY}，共 ${this.liveMaxZ} 个 Z 层）`,`Live Map: ${this.liveCurrentMap.name} (${this.liveMaxX}×${this.liveMaxY}, ${this.liveMaxZ} Z-levels)`):H(`当前实机：${this.instanceName||this.instanceId||"Live"}（${this.liveMaxX}×${this.liveMaxY}，共 ${this.liveMaxZ} 个 Z 层）`,`Live Server: ${this.instanceName||this.instanceId||"Live"} (${this.liveMaxX}×${this.liveMaxY}, ${this.liveMaxZ} Z-levels)`);w.append(p("span","wb-pull-banner-title",_),...this.liveCurrentMap?.map_path?[p("span","mono muted wb-pull-banner-path",this.liveCurrentMap.map_path)]:[]);let M=document.createElement("canvas");M.className="wb-pull-preview-canvas",M.width=256,M.height=256;let C=p("div","wb-pull-preview-caption mono muted",H("点击预览中的色块可直接选中对应遗迹或区域","Click any box on the Z-level preview to select an area/ruin")),E=p("div","wb-pull-preview-wrap",M,C),N=null,B=$t(t.map(A=>{let ne=A.traits?.length?` [${A.traits.slice(0,3).join(", ")}]`:"";return[String(A.z),`Z${A.z} · ${A.name}${ne}`]}),String(c));B.className="mono";let O=$t([["ruin_area",H("按遗迹 / 区域拉回（适合拉瓦兰、太空遗迹）","By Ruin / Area (Lavaland & Space Ruins)")],["full_z",H(`整层快照 (${this.liveMaxX}×${this.liveMaxY})`,`Full Z-Level Snapshot (${this.liveMaxX}×${this.liveMaxY})`)],["around_player",H("以在线玩家为中心拉回","Around Online Player")],["viewport",H(`当前选区 / 视口 (${r.x}..${r.x+o-1}, ${r.y}..${r.y+s-1})`,`Current Selection / Viewport (${r.x}..${r.x+o-1}, ${r.y}..${r.y+s-1})`)]],l),Z=$t([["debug",H("调试模式：原样拉回（保留生物、物品、血迹用于复现问题）","Debug: Full Live State (keep mobs, items, blood)")],["mapping",H("制图模式：过滤运行期噪点（排除生物、血迹、子弹、特效）","Mapping: Clean Runtime Noise (strip mobs, blood, effects)")]],"debug");Z.onchange=()=>{h=Z.value==="mapping"};let re=$t([["virtual",H("打开为独立虚拟快照（仅导出，绝不覆盖原图）","Open as Virtual Snapshot (Export-Only, safe)")],["current",H("合并到当前画布对应坐标（便于看修改差异）","Apply onto Current Canvas (same coords, shows diff)")]],d);re.onchange=()=>{d=re.value==="current"?"current":"virtual",U()};let ae=p("div","wb-pull-section"),ee=le("","search");ee.placeholder=H("筛选遗迹或区域名、路径…","Filter ruin or area name / path…");let ye=$t([["0",H("边距 0 格","Padding 0")],["2",H("边距 +2 格","Padding +2")],["4",H("边距 +4 格","Padding +4")]],"2");ye.onchange=()=>{v=Number(ye.value)||0,U()};let Ce=p("button","","↻");Ce.type="button";let ue=p("div","wb-pull-area-list");ae.append(Tt(ee,ye,Ce),ue);let oe=p("div","wb-pull-section"),te=p("select","mono"),X=$t([["32","32×32"],["64","64×64"],["96","96×96"]],"64");X.onchange=()=>{f=Number(X.value)||64,U()},oe.append(Tt(pt(H("选择在线玩家","Online Player"),te),pt(H("拉取尺寸","Region Size"),X)));let K=p("div","wb-pull-summary mono"),se=p("div","wb-pull-progress");se.hidden=!0;let _e=p("div","wb-pull-progress-fill"),ze=p("span","mono");se.append(p("div","wb-pull-progress-track",_e),ze);let De=p("button","primary",H("开始拉回","Pull from Live"));De.type="button";let Xe=p("button","",b("cancel"));Xe.type="button";let vt=()=>{let A=te.value||this.selectedClientCkey;if(te.replaceChildren(),this.liveClients.length===0)te.add(new Option(H("暂无在线玩家","No online players"),""));else{for(let ne of this.liveClients){let ie=typeof ne.x=="number"&&typeof ne.y=="number"&&typeof ne.z=="number"?` (${ne.x}, ${ne.y}, Z${ne.z})`:"";te.add(new Option(`${ne.key||ne.ckey}${ne.mob_name?` · ${ne.mob_name}`:""}${ie}`,ne.ckey))}te.value=this.liveClients.some(ne=>ne.ckey===A)?A:this.liveClients[0].ckey}};vt(),te.onchange=()=>{let A=this.liveClients.find(ne=>ne.ckey===te.value);A&&typeof A.z=="number"&&A.z>=1&&(c=A.z,B.value=String(c)),U()};let Vt=()=>{let A=t.find(ie=>ie.z===c),ne=A?A.name:`Z${c}`;if(l==="full_z")return{x:1,y:1,z:c,width:this.liveMaxX,height:this.liveMaxY,label:`Live-Z${c}-${ne}`};if(l==="ruin_area"){if(!x)return null;let ie=Math.max(1,x.min_x-v),ve=Math.max(1,x.min_y-v),ge=Math.min(this.liveMaxX,x.max_x+v),de=Math.min(this.liveMaxY,x.max_y+v);return{x:ie,y:ve,z:c,width:Math.max(1,ge-ie+1),height:Math.max(1,de-ve+1),label:`Live-Z${c}-${x.name}`}}if(l==="around_player"){let ie=this.liveClients.find(Je=>Je.ckey===te.value);if(!ie||typeof ie.x!="number"||typeof ie.y!="number"||typeof ie.z!="number")return null;let ve=Math.floor(f/2),ge=Math.max(1,Math.min(this.liveMaxX-f+1,Math.round(ie.x)-ve)),de=Math.max(1,Math.min(this.liveMaxY-f+1,Math.round(ie.y)-ve)),je=Math.min(f,this.liveMaxX-ge+1),Oe=Math.min(f,this.liveMaxY-de+1);return{x:ge,y:de,z:ie.z,width:Math.max(1,je),height:Math.max(1,Oe),label:`Live-Z${ie.z}-${ie.key||ie.ckey}`}}return{x:r.x,y:r.y,z:c,width:o,height:s,label:`Live-Z${c}-Region`}},W=()=>{let A=M.getContext("2d");if(!A)return;let ne=M.width,ie=M.height,ve=Math.max(1,this.liveMaxX),ge=Math.max(1,this.liveMaxY),de=xe=>(xe-1)/ve*ne,je=xe=>(ge-xe)/ge*ie;A.fillStyle="#0b111b",A.fillRect(0,0,ne,ie),A.strokeStyle="rgba(148, 163, 184, 0.1)",A.lineWidth=1;for(let xe=32;xe<ve;xe+=32){let he=Math.round(de(xe))+.5;A.beginPath(),A.moveTo(he,0),A.lineTo(he,ie),A.stroke()}for(let xe=32;xe<ge;xe+=32){let he=Math.round(je(xe))+.5;A.beginPath(),A.moveTo(0,he),A.lineTo(ne,he),A.stroke()}let Oe=T.filter(xe=>!xe.is_default_space);for(let xe of Oe){let he=de(xe.min_x),Be=je(xe.max_y),Gt=Math.max(2,(xe.max_x-xe.min_x+1)/ve*ne),Pt=Math.max(2,(xe.max_y-xe.min_y+1)/ge*ie),yt=x?.area_id===xe.area_id,xt=N?.area_id===xe.area_id;yt?(A.fillStyle="rgba(56, 189, 248, 0.42)",A.strokeStyle="#7dd3fc",A.lineWidth=1.5):xt?(A.fillStyle=xe.is_ruin?"rgba(251, 191, 36, 0.45)":"rgba(56, 189, 248, 0.34)",A.strokeStyle=xe.is_ruin?"#fde68a":"#bae6fd",A.lineWidth=1.25):xe.is_ruin?(A.fillStyle="rgba(245, 158, 11, 0.28)",A.strokeStyle="rgba(251, 191, 36, 0.72)",A.lineWidth=1):(A.fillStyle="rgba(45, 212, 191, 0.2)",A.strokeStyle="rgba(45, 212, 191, 0.55)",A.lineWidth=1),A.fillRect(he,Be,Gt,Pt),A.strokeRect(he+.5,Be+.5,Math.max(1,Gt-1),Math.max(1,Pt-1))}for(let xe of this.liveClients){if(xe.z!==c||typeof xe.x!="number"||typeof xe.y!="number")continue;let he=de(xe.x+.5),Be=je(xe.y-.5);A.fillStyle="#22c55e",A.beginPath(),A.arc(he,Be,3.5,0,Math.PI*2),A.fill(),A.strokeStyle="#052e16",A.lineWidth=1,A.stroke()}let Je=Vt();if(Je&&Je.z===c){let xe=de(Je.x),he=je(Je.y+Je.height-1),Be=Math.max(3,Je.width/ve*ne),Gt=Math.max(3,Je.height/ge*ie);A.save(),A.strokeStyle="#38bdf8",A.lineWidth=2,A.setLineDash([4,3]),A.strokeRect(xe+1,he+1,Math.max(2,Be-2),Math.max(2,Gt-2)),A.restore()}A.fillStyle="rgba(226, 232, 240, 0.75)",A.font="10px ui-monospace, SFMono-Regular, monospace";let Ht=t.find(xe=>xe.z===c);A.fillText(`Z${c}${Ht&&Ht.name!==`Z${c}`?` · ${Ht.name}`:""}`,6,13),P?(A.fillStyle="rgba(15, 23, 42, 0.72)",A.fillRect(0,ie/2-14,ne,28),A.fillStyle="#cbd5e1",A.textAlign="center",A.fillText(H("正在扫描 Z 层区域分布…","Scanning Z-level areas…"),ne/2,ie/2+4),A.textAlign="start"):Oe.length===0&&!g&&(A.fillStyle="rgba(148, 163, 184, 0.75)",A.textAlign="center",A.fillText(H("该层无命名区域（可拉整层）","No named areas (pull full Z)"),ne/2,ie/2+4),A.textAlign="start")},At=A=>{let ne=M.getBoundingClientRect();if(!ne.width||!ne.height)return null;let ie=(A.clientX-ne.left)/ne.width,ve=(A.clientY-ne.top)/ne.height,ge=1+ie*this.liveMaxX,de=this.liveMaxY-ve*this.liveMaxY,je=null,Oe=1/0;for(let Je of T)if(!Je.is_default_space&&ge>=Je.min_x-2&&ge<=Je.max_x+2&&de>=Je.min_y-2&&de<=Je.max_y+2){let Ht=Je.width*Je.height;Ht<Oe&&(je=Je,Oe=Ht)}return je};M.onmousemove=A=>{let ne=At(A);ne?.area_id!==N?.area_id&&(N=ne,W()),ne?(M.style.cursor="pointer",C.textContent=`${ne.is_ruin?"[遗迹] ":""}${ne.name} (${ne.min_x}..${ne.max_x}, ${ne.min_y}..${ne.max_y})`):(M.style.cursor="default",C.textContent=H("点击预览中的色块可直接选中对应遗迹或区域","Click any box on the Z-level preview to select an area/ruin"))},M.onmouseleave=()=>{N&&(N=null,W())},M.onclick=A=>{let ne=At(A);ne&&(x=ne,l!=="ruin_area"&&(l="ruin_area",O.value="ruin_area",Se()),ot(),U())};let ot=()=>{if(ue.replaceChildren(),P){ue.append(We(H("正在扫描该 Z 层的所有遗迹与区域…","Scanning areas & ruins on this Z-level…")));return}if(g){let ie=p("button","wb-mini-btn",H("改用「整层快照」拉回","Switch to Full Z-Level"));ie.type="button",ie.onclick=()=>{l="full_z",O.value="full_z",Se()};let ve=p("button","wb-mini-btn",H("改用「以玩家为中心」","Switch to Around Player"));ve.type="button",ve.onclick=()=>{l="around_player",O.value="around_player",Se()},ue.append(p("div","wb-pull-area-err muted",g),Tt(ie,ve));return}let A=k.trim().toLowerCase(),ne=T.filter(ie=>A?ie.name.toLowerCase().includes(A)||ie.path.toLowerCase().includes(A):!ie.is_default_space);if(ne.length===0){ue.append(We(A?H("未找到匹配的区域。","No matching areas found."):H("该 Z 层没有检测到特殊遗迹/命名区域，可切换「整层快照」直接拉满整层。","No named areas/ruins found on this Z-level; switch to Full Z-Level Snapshot.")));return}for(let ie of ne.slice(0,160)){let ve=x?.area_id===ie.area_id,ge=p("button",`wb-pull-area-item ${ve?"is-selected":""}`,p("div","wb-pull-area-top",ie.is_ruin?p("span","wb-pull-ruin-tag",H("遗迹","RUIN")):null,p("strong","",ie.name),p("span","wb-pull-area-dim mono",`${ie.width}×${ie.height} · ${ie.tile_count}格`)),p("div","wb-pull-area-sub mono muted",`${ie.path}  (${ie.min_x}..${ie.max_x}, ${ie.min_y}..${ie.max_y})`));ge.type="button",ge.onclick=()=>{x=ie,ot(),U()},ue.append(ge)}},Ee=async A=>{P=!0,g="",T=[],x=null,ot(),U();try{let ne=await Y.request("atelier/live/areas",{query:{z:A},signal:this.signal});if(this.signal.aborted)return;T=Array.isArray(ne?.areas)?ne.areas:[],x=T.find(ie=>!ie.is_default_space)??T[0]??null}catch(ne){if(this.signal.aborted)return;let ie=ne.status,ve=ne.message||"";g=ie===404||ie===405||/POST required/i.test(ve)?H("当前运行中的游戏服务端尚未重启加载 /admin/map/areas 接口（本局结束或重启后会自动列出所有 Z 层名称与拉瓦兰/太空遗迹）。现在可点击下方按钮直接使用「整层快照」或「以玩家为中心」拉回：","Running game server binary does not expose /admin/map/areas yet (restart/next round enables Z-level names & ruin listing). Use Full Z-Level or Around Player below:"):ve||b("error")}finally{P=!1,ot(),U()}},Se=()=>{if(ae.hidden=l!=="ruin_area",oe.hidden=l!=="around_player",B.disabled=l==="around_player",(l==="full_z"||l==="ruin_area")&&(d="virtual",re.value="virtual"),l==="around_player"){vt();let A=this.liveClients.find(ne=>ne.ckey===te.value);A&&typeof A.z=="number"&&A.z>=1&&(c=A.z,B.value=String(c))}U()},U=()=>{let A=Vt();if(!A){K.textContent=H("请先选择要拉回的目标区域或在线玩家。","Select a target area or online player first."),De.disabled=!0,W();return}let ne=Math.ceil(A.width/_i),ie=Math.ceil(A.height/_i),ve=ne*ie,ge=!e.isLiveSnapshot&&A.x+A.width-1<=e.width&&A.y+A.height-1<=e.height,de=re.querySelector('option[value="current"]');de&&(de.disabled=!ge),!ge&&d==="current"&&(d="virtual",re.value="virtual"),K.textContent=H(`拉取坐标：X ${A.x}..${A.x+A.width-1}, Y ${A.y}..${A.y+A.height-1}, Z=${A.z} (${A.width}×${A.height}，分 ${ve} 块无卡顿拉取)`,`Target: X ${A.x}..${A.x+A.width-1}, Y ${A.y}..${A.y+A.height-1}, Z=${A.z} (${A.width}×${A.height}, ${ve} chunk${ve>1?"s":""})`),De.disabled=L,W()};B.onchange=()=>{c=Number(B.value)||1,Ee(c)},O.onchange=()=>{l=O.value,Se(),T.length===0&&!P&&!g&&Ee(c)},ee.oninput=()=>{k=ee.value,ot()},Ce.onclick=()=>{Ee(c)};let rt=Ut(H("从实机世界拉回地图","Pull Map from Live Server"),p("div","wb-pull-modal stack",w,Tt(pt(H("目标实机 Z 层","Target Live Z-Level"),B),pt(H("拉回方式","Pull Scope"),O)),p("div","wb-pull-body",p("div","wb-pull-controls stack",ae,oe),E),Tt(pt(H("实体过滤","Capture Filter"),Z),pt(H("打开方式","Destination"),re)),K,se,Tt(Xe,De)));rt.classList.add("wb-dialog","wb-pull-dialog"),Xe.onclick=()=>{y?.abort(),rt.close()},rt.addEventListener("close",()=>{y?.abort()}),De.onclick=async()=>{let A=Vt();if(!(!A||L)){L=!0,this.busyAction=!0,y=new AbortController,De.disabled=!0,se.hidden=!1,_e.style.width="0%",ze.textContent=H("准备拉取…","Starting capture…"),this.renderBar();try{let{tiles:ne,capturedCount:ie}=await this.captureRectChunked({x:A.x,y:A.y,z:A.z,width:A.width,height:A.height,stripRuntimeNoise:h,cancelSignal:y.signal,onProgress:(ve,ge)=>{let de=ge>0?Math.round(ve/ge*100):100;_e.style.width=`${de}%`,ze.textContent=H(`正在拉回区块 ${ve} / ${ge} (${de}%)…`,`Capturing chunk ${ve} / ${ge} (${de}%)…`)}});if(this.signal.aborted||y.signal.aborted)return;if(d==="virtual"&&this.cb.onAdoptVirtualDoc){let ve=t.find(de=>de.z===A.z),ge=ht.createLiveSnapshot({width:A.width,height:A.height,liveZ:A.z,liveOriginX:A.x,liveOriginY:A.y,title:`${A.label} (${A.x},${A.y} Z${A.z})`,zLabel:ve?`Z${A.z} · ${ve.name}`:`Live Z${A.z}`,tiles:ne});await this.cb.onAdoptVirtualDoc(ge),j(H(`已将实机 Z${A.z} (${A.width}×${A.height}，${ie} 格) 打开为只读导出快照`,`Opened live Z${A.z} (${A.width}×${A.height}, ${ie} tiles) as export-only snapshot`))}else{let ve=this.resolveEditorZ(A.z,e.z),ge=0;e.beginBatch("live_capture");try{for(let de=0;de<A.height;de++)for(let je=0;je<A.width;je++){let Oe=ne[de*A.width+je];Oe&&e.hasZLoaded(ve)&&e.setTileStack(A.x+je,A.y+de,Oe,ve)&&ge++}}finally{e.commitBatch()}ge>0&&this.cb.onDocMutated(),j(H(`已拉回 ${ge} 格到当前画布 (X ${A.x}..${A.x+A.width-1}, Y ${A.y}..${A.y+A.height-1}, Z${A.z})`,`Pulled ${ge} tiles into canvas (X ${A.x}..${A.x+A.width-1}, Y ${A.y}..${A.y+A.height-1}, Z${A.z})`))}rt.close()}catch(ne){!this.signal.aborted&&!y.signal.aborted&&j(ne.message||b("error"),!0)}finally{L=!1,this.busyAction=!1,y=null,se.hidden=!0,De.disabled=!1,this.renderBar()}}},Se(),Ee(c)}async captureFromLive(){this.openLivePullDialog()}applyCaptureResponse(e,t,i,n,r,o,s){if(!t||typeof t!="object")return 0;let c=0;e.beginBatch("live_capture");try{let l=Array.isArray(t.tiles)?t.tiles:Array.isArray(t.edits)?t.edits:null;if(l)for(let d=0;d<l.length;d++){let h=l[d];if(h){if(!Array.isArray(h)&&typeof h=="object"&&"stack"in h){let f=h,v=Number(f.x),x=Number(f.y),k=f.z!==void 0?this.resolveEditorZ(Number(f.z),r):r,g=(Array.isArray(f.stack)?f.stack:[]).map(as).filter(T=>T!==null);Number.isFinite(v)&&Number.isFinite(x)&&g.length>0&&e.hasZLoaded(k)&&e.setTileStack(v,x,g,k)&&c++;continue}if(Array.isArray(h)&&d<o*s){let f=d%o,v=Math.floor(d/o),x=i+f,k=n+v,P=h.map(as).filter(g=>g!==null);P.length>0&&e.hasZLoaded(r)&&e.setTileStack(x,k,P,r)&&c++}}}}finally{e.commitBatch()}return c}async setLiveVar(e,t,i){if(t.trim())try{if(await Y.request("atelier/live/vv/set",{method:"POST",body:{id:/^\d+$/.test(e)?Number(e):e,var:t.trim(),value:i},signal:this.signal}),this.signal.aborted)return;j(`VV ${t.trim()} = ${i}`),await this.inspectLiveObj(e)}catch(n){this.signal.aborted||j(n.message||b("error"),!0)}}async spawnActiveBrushLive(){if(!this.vvTile)return;let e=this.cb.getActiveBrush();try{let t=this.resolveLiveTileCoords(this.vvTile.x,this.vvTile.y,this.vvTile.z);if(await Y.request("atelier/live/vv/spawn",{method:"POST",body:{path:e.path,x:t.x,y:t.y,z:t.z,...e.vars.length?{vars:e.vars}:{}},signal:this.signal}),this.signal.aborted)return;j(b("liveVvSpawned").replace("{path}",e.path)),await this.inspectLiveTile(this.vvTile.x,this.vvTile.y,this.vvTile.z)}catch(t){this.signal.aborted||j(t.message||b("error"),!0)}}async deleteLiveAtom(e){try{if(await Y.request("atelier/live/vv/delete",{method:"POST",body:{id:typeof e=="string"&&/^\d+$/.test(e)?Number(e):e},signal:this.signal}),this.signal.aborted)return;this.vvSelectedId===String(e)&&(this.vvSelectedId=null,this.vvSelectedObj=null),j(b("liveVvDeleted").replace("{id}",String(e))),this.vvTile&&await this.inspectLiveTile(this.vvTile.x,this.vvTile.y,this.vvTile.z)}catch(t){this.signal.aborted||j(t.message||b("error"),!0)}}renderBar(e=!0){if(!e&&this.renderedPhase===this.phase){let X=document.activeElement,K=X!==null&&this.barEl.contains(X)&&(X instanceof HTMLInputElement||X instanceof HTMLSelectElement);if(this.phase==="ready"&&K&&this.statusPillEl){let se=(this.paused?b("livePausedStatus"):b("liveRunningStatus")).replace("{tick}",String(this.tick));if(this.statusPillEl.textContent=se,this.statusPillEl.className=`wb-live-pill ${this.paused?"is-paused":"is-running"} mono`,this.pushBtnEl){let _e=this.cb.getDoc().totalChangedTiles,ze=_e>0?`${b("livePushMap")} (${_e})`:b("livePushMap");this.pushBtnEl.textContent="↑ "+ze}return}if(this.phase==="booting"&&this.bootTailEl){this.bootPillEl&&(this.bootPillEl.textContent=this.formatBootPillText()),this.bootTailEl.textContent=this.bootLogs[this.bootLogs.length-1]??"",this.bootLogsEl&&(this.bootLogsEl.textContent=this.bootLogs.length?this.bootLogs.join(`
`):b("liveBootingWait"),this.bootLogsEl.scrollTop=this.bootLogsEl.scrollHeight);return}}if(this.renderedPhase=this.phase,this.statusPillEl=null,this.pushBtnEl=null,this.bootPillEl=null,this.bootTailEl=null,this.bootLogsEl=null,this.barEl.dataset.phase=this.phase,this.phase==="idle"){let X=this.studioInstances.length>0,K=[];if(X){if(this.studioInstances.length>1){let Ee=p("select","wb-live-snap-sel mono");for(let Se of this.studioInstances)Ee.add(new Option(Se.name||Se.id,Se.id));Ee.value=this.selectedStudioInstanceId||this.studioInstances[0].id,Ee.onchange=()=>{this.selectedStudioInstanceId=Ee.value},K.push(Ee)}let W=this.studioInstances.find(Ee=>Ee.id===this.selectedStudioInstanceId)??this.studioInstances[0],At=this.studioInstances.length===1&&W?.name?`${b("liveLinkStudioBtn")}: ${W.name}`:b("liveLinkStudioBtn"),ot=p("button","wb-live-btn primary",At);ot.type="button",ot.title=b("liveLinkStudioTip"),ot.disabled=this.busyAction,ot.onclick=()=>{this.attachStudioInstance(W?.id)},K.push(ot,p("span","wb2-sep"))}let se=p("button",`wb-live-btn ${X?"":"primary"}`,b("liveLaunchManaged"));se.type="button",se.disabled=this.busyAction,se.onclick=()=>{this.startManaged()};let _e=le(this.attachUrlValue,"text");_e.className="wb-live-url-inp mono",_e.placeholder="http://127.0.0.1:8380",_e.oninput=()=>{this.attachUrlValue=_e.value};let ze=le(this.attachTokenValue,"password");ze.className="wb-live-tok-inp mono",ze.placeholder=b("liveAdminTokenOpt"),ze.oninput=()=>{this.attachTokenValue=ze.value};let De=p("button","wb-live-btn",b("liveAttachBtn"));De.type="button",De.disabled=this.busyAction,De.onclick=()=>{this.attachExisting()},_e.onkeydown=ze.onkeydown=W=>{W.key==="Enter"&&(W.preventDefault(),this.attachExisting())};let Xe=p("button","wb-icon-mini","×");Xe.type="button",Xe.title=b("close"),Xe.onclick=()=>{this.barOpen=!1,this.barEl.hidden=!0,this.cb.onStateChanged()};let vt=this.cb.getIndex()?.dme,Vt=vt?p("span","wb-live-dme-hint mono",vt.split(/[\\/]/).at(-1)||vt):null;this.barEl.replaceChildren(p("div","wb-live-bar-row",p("span","wb-live-pill is-idle",b("liveMode")),...K,se,Vt,p("span","wb2-sep"),p("span","wb-live-lbl",b("liveAttachLabel")),_e,ze,De,p("span","wb-live-spacer"),Xe));return}if(this.phase==="booting"){let X=p("button","wb-live-btn",this.logsExpanded?b("liveHideLogs"):b("liveShowLogs"));X.type="button",X.onclick=()=>{this.logsExpanded=!this.logsExpanded,this.renderBar()};let K=p("button","wb-live-btn danger",b("liveStop"));K.type="button",K.disabled=this.stopping,K.onclick=()=>{this.stop()};let se=p("span","wb-live-pill is-booting",this.formatBootPillText()),_e=this.bootLogs.length?this.bootLogs.join(`
`):b("liveBootingWait"),ze=p("span","wb-live-boot-tail mono",this.bootLogs[this.bootLogs.length-1]??""),De=this.logsExpanded?p("pre","wb-live-logs mono",_e):null;this.bootPillEl=se,this.bootTailEl=ze,this.bootLogsEl=De;let Xe=p("div","wb-live-bar-row",p("span","wb-live-spinner"),se,ze,p("span","wb-live-spacer"),X,K);De?this.barEl.replaceChildren(Xe,De):this.barEl.replaceChildren(Xe),De&&(De.scrollTop=De.scrollHeight);return}if(this.phase==="error"){let X=p("button","wb-live-btn primary",b("liveRetry"));X.type="button",X.onclick=()=>{this.startManaged()};let K=p("button","wb-live-btn",b("liveBackIdle"));K.type="button",K.onclick=()=>{this.phase="idle",this.errorMsg="",this.renderBar(),this.cb.onStateChanged()};let se=this.bootLogs.length?p("pre","wb-live-logs mono",this.bootLogs.slice(-30).join(`
`)):null,_e=p("div","wb-live-bar-row",p("span","wb-live-pill is-error",b("liveError")),p("span","wb-live-err-msg",this.errorMsg),p("span","wb-live-spacer"),X,K);se?this.barEl.replaceChildren(_e,se):this.barEl.replaceChildren(_e);return}let t=(this.paused?b("livePausedStatus"):b("liveRunningStatus")).replace("{tick}",String(this.tick)),i=p("span",`wb-live-pill ${this.paused?this.isAttachedExternal()?"is-error":"is-paused":"is-running"} mono`,this.paused&&this.isAttachedExternal()?H(`⚠ 在线服已暂停 · ${t}`,`⚠ LIVE SERVER PAUSED · ${t}`):t);this.statusPillEl=i;let n=p("button",`wb-live-btn ${this.paused?"primary":""}`,this.paused&&this.isAttachedExternal()?H("立即恢复运行","Resume Live Server"):this.paused?b("liveResume"):b("livePause"));n.type="button",n.disabled=this.busyAction,n.onclick=()=>{this.togglePauseResume()};let r=p("button","wb-live-btn mono","+1");r.type="button",r.title=b("liveStep1Tip"),r.disabled=this.busyAction,r.onclick=()=>{this.stepTicks(1)};let o=p("button","wb-live-btn mono","+10");o.type="button",o.title=b("liveStep10Tip"),o.disabled=this.busyAction,o.onclick=()=>{this.stepTicks(10)};let s=le(this.checkpointInputValue,"text");s.className="wb-live-ck-inp mono",s.placeholder=`pre-test-${this.checkpointSeq}`,s.oninput=()=>{this.checkpointInputValue=s.value};let c=p("button","wb-live-btn",b("liveSaveCheckpoint"));c.type="button",c.disabled=this.busyAction,c.onclick=()=>{this.saveCheckpoint()};let l=p("select","wb-live-snap-sel mono");if(this.snapshots.length===0)l.add(new Option(b("liveNoSnapshotsOpt"),"")),l.disabled=!0;else{for(let X of this.snapshots)l.add(new Option(X,X));(!this.selectedSnapshot||!this.snapshots.includes(this.selectedSnapshot))&&(this.selectedSnapshot=this.snapshots[this.snapshots.length-1]),l.value=this.selectedSnapshot,l.onchange=()=>{this.selectedSnapshot=l.value}}let d=p("button","wb-live-btn wb-live-rewind",b("liveRewind"));d.type="button",d.disabled=this.busyAction||this.snapshots.length===0,d.onclick=()=>{this.rewindCheckpoint()};let h=this.cb.getDoc().totalChangedTiles,f=h>0?`${b("livePushMap")} (${h})`:b("livePushMap"),v=p("button",`wb-live-btn ${h>0?"primary":""}`,"↑ "+f);v.type="button",v.title=b("livePushTip"),v.disabled=this.busyAction,v.onclick=()=>{this.pushEditsToLive()},this.pushBtnEl=v;let x=p("button","wb-live-btn","↓ "+b("liveCaptureMap"));x.type="button",x.title=b("liveCaptureTip"),x.disabled=this.busyAction,x.onclick=()=>{this.captureFromLive()};let k=this.liveClients.length>0?` (${this.liveClients.length})`:"",P=p("button","wb-live-btn",H(`角色工具${k}`,`Actor Tools${k}`)+(this.actorToolsOpen?" ▴":" ▾"));P.type="button",P.setAttribute("aria-pressed",String(this.actorToolsOpen)),P.title=H("按指定玩家执行定位、传送、观察者切换或生成测试角色（不会误操作其他在线玩家）","Locate, teleport, switch ghost, or spawn a test character for an explicitly selected player"),P.onclick=()=>{this.actorToolsOpen=!this.actorToolsOpen,this.actorToolsOpen&&this.refreshLiveClients(!0),this.renderBar(!0),this.cb.onStateChanged()};let g=rs(this.httpUrl),T=Yn()?p("button","wb-live-btn wb-live-ctrl-native",H("原生窗口","Native Window")):null;T&&(T.type="button",T.title=g?H("当前远程实例仅绑定回环地址 127.0.0.1，未配置公开 URL（请在服主台设置 public_url）","Remote target is bound to loopback without a public_url (configure public_url in Operator)"):H("在独立原生 wgpu 客户端窗口中运行实时映射测试","Open Live Mapping in native wgpu client window"),T.disabled=!this.httpUrl||g,T.onclick=()=>this.openNativeGameWindow());let L=p("button","wb-live-btn",b("liveSplitToggle"));L.type="button",L.setAttribute("aria-pressed",String(this.splitOpen)),L.disabled=!this.httpUrl,L.onclick=()=>this.setSplitOpen(!this.splitOpen);let y=p("a","wb-live-btn wb-live-link","↗ "+b("liveOpenTab"));this.httpUrl&&!g?(y.href=El(this.httpUrl),y.target="_blank",y.rel="noopener noreferrer",y.onclick=X=>{if(Yn()){X.preventDefault();let K=y.href;if(K){let se=window.location.origin&&window.location.origin!=="null"?window.location.origin:"*";window.parent.postMessage({type:"dmrun:open-external-url",url:K},se)}}}):(y.setAttribute("aria-disabled","true"),g&&(y.title=H("当前实例仅绑定回环地址 127.0.0.1，未配置公开 URL（请在服主台设置 public_url）","Target is bound to loopback without a public_url (configure public_url in Operator)")));let w=p("button","wb-live-btn",b("liveVvBtn"));w.type="button",w.onclick=()=>{this.cb.onRequestVvFocus();let X=this.cb.getSelectedTile();X&&this.inspectLiveTile(X.x,X.y,this.cb.getDoc().z)};let _=p("button","wb-live-btn danger",this.sessionMode==="attached"?b("liveDetach"):b("liveStop"));_.type="button",_.disabled=this.busyAction,_.onclick=()=>{this.stop()};let M=this.instanceName?p("span","wb-live-dme-hint mono",this.instanceName):null,C=this.liveCurrentMap?.map_files?.filter(X=>!!(X&&X.trim()))??[],E=C.length>0&&this.cb.onOpenWorkspaceMap?(()=>{let X=this.liveCurrentMap?.name||C[0].split("/").at(-1)||C[0],K=p("button","wb-live-btn",H(`打开实机图: ${X}`,`Open Live Map: ${X}`));return K.type="button",K.disabled=this.busyAction,K.title=H(`打开实机当前加载的源码地图：${C[0]}`,`Open the active live station source map: ${C[0]}`),K.onclick=()=>{this.openLiveServerMap()},K})():null,N=this.liveMaxZ>1?p("span","wb-live-dme-hint mono",H(`${this.liveMaxZ} 层 Z`,`${this.liveMaxZ} Z-lvls`)):null,B=p("div","wb-live-bar-row",i,M,N,E,p("div","wb-live-grp",v,x),p("span","wb2-sep"),p("div","wb-live-grp",L,y,T,w),p("span","wb2-sep"),p("div","wb-live-grp",n,r,o),p("span","wb2-sep"),p("div","wb-live-grp",s,c,l,d),p("span","wb2-sep"),p("div","wb-live-grp",P,_));if(!this.actorToolsOpen){this.barEl.replaceChildren(B);return}let O=p("select","wb-live-snap-sel wb-live-client-sel mono");O.add(new Option(this.liveClients.length===0?H("暂无在线客户端","No connected clients"):H("— 请选择目标玩家 —","— Select target player —"),""));for(let X of this.liveClients){let K=typeof X.x=="number"&&typeof X.y=="number"&&typeof X.z=="number"?` (${X.x},${X.y},Z${X.z})`:"",se=X.mob_name?` · ${X.mob_name}`:"";O.add(new Option(`${X.key||X.ckey}${se}${K}`,X.ckey))}O.value=this.selectedClientCkey,O.onchange=()=>{this.selectedClientCkey=O.value,this.renderBar(!0),this.renderVvPanel()};let Z=p("button","wb-live-btn","↻");Z.type="button",Z.title=H("刷新在线玩家列表","Refresh connected clients"),Z.onclick=()=>{this.refreshLiveClients(!0)};let re=this.getSelectedClientInfo(),ae=!this.busyAction&&!!this.httpUrl&&(!!this.selectedClientCkey||this.sessionMode==="managed"&&this.liveClients.length<=1),ee=p("button","wb-live-btn",H("定位到地图","Locate on Map"));ee.type="button",ee.disabled=!re,ee.title=re?H(`将 2D 地图视角跳转到 ${re.key||re.ckey} 当前位置（只读）`,`Pan map editor to ${re.key||re.ckey} (read-only)`):H("先选择一名在线玩家","Select an online player first"),ee.onclick=()=>this.locateSelectedClientOnMap();let ye=p("button","wb-live-btn wb-live-ctrl-tp",H("传送目标至此格","Teleport Here"));ye.type="button",ye.disabled=!ae,ye.onclick=()=>{this.teleportToSelectedTile()};let Ce=p("button","wb-live-btn wb-live-ctrl-ghost",H("切为自由视角","Free Ghost"));Ce.type="button",Ce.disabled=!ae,Ce.onclick=()=>{this.controlGhostAtTarget()};let ue=p("button","wb-live-btn wb-live-ctrl-human",H("生成并操控角色","Spawn Human"));ue.type="button",ue.disabled=!ae,ue.onclick=()=>{this.controlHumanAtTarget()};let oe=()=>{let X=this.resolveControlTargetCoords(),K=this.resolveLiveTileCoords(X.x,X.y,X.z),se=re?re.key||re.ckey:H("当前目标玩家","selected player"),_e=H("请先在左侧选择目标玩家","Select a target player on the left first");ye.title=ae?H(`将 ${se} 传送到 (${K.x}, ${K.y}, Z${K.z})`,`Teleport ${se} to (${K.x}, ${K.y}, Z${K.z})`):_e,Ce.title=ae?H(`将 ${se} 切换为自由观察者视角 @ (${K.x}, ${K.y}, Z${K.z})`,`Switch ${se} to Free Ghost camera @ (${K.x}, ${K.y}, Z${K.z})`):_e,ue.title=ae?H(`在 (${K.x}, ${K.y}, Z${K.z}) 为 ${se} 生成可操控角色（将脱离其原身体）`,`Spawn & control a new human for ${se} at (${K.x}, ${K.y}, Z${K.z})`):_e};oe(),ue.onmouseenter=Ce.onmouseenter=ye.onmouseenter=oe;let te=p("div","wb-live-bar-row wb-live-actor-row",p("span","wb-live-lbl",H("目标玩家:","Target:")),O,Z,p("span","wb2-sep"),p("div","wb-live-grp",ee,ye,Ce,ue),!re&&this.liveClients.length>0?p("span","wb-live-dme-hint",H("需显式选择目标玩家才可执行角色操作","Select a target player before running actor actions")):null);this.barEl.replaceChildren(B,te)}refreshLocale(){this.renderBar(!0),this.renderVvPanel()}renderVvPanel(){if(this.phase!=="ready"){let k=p("button","wb-mini-btn primary",b("liveOpenControls"));k.type="button",k.onclick=()=>this.openBar(),this.vvHeadEl.replaceChildren(p("div","wb-insp-head-top",p("strong","",b("liveVvTitle"))),We(b("liveVvInactiveHint"))),this.vvAtomsEl.replaceChildren(k),this.vvVarsEl.replaceChildren();return}let e=this.vvTile??(this.cb.getSelectedTile()?{...this.cb.getSelectedTile(),z:this.cb.getDoc().z}:null),t=p("button","wb-mini-btn","↻");t.type="button",t.title=b("liveVvRefresh"),t.disabled=!e||this.vvTileLoading,t.onclick=()=>{e&&this.inspectLiveTile(e.x,e.y,e.z)};let i=p("button","wb-mini-btn primary-ghost","+ "+b("liveVvSpawnBrush"));i.type="button",i.title=this.cb.getActiveBrush().path,i.disabled=!e,i.onclick=()=>{this.spawnActiveBrushLive()};let n=e?this.resolveLiveTileCoords(e.x,e.y,e.z):null;this.vvHeadEl.replaceChildren(p("div","wb-insp-head-top",p("strong","",b("liveVvTitle")),e&&n?ii(n.x!==e.x||n.y!==e.y?`(${n.x}, ${n.y}, Z${n.z})`:n.z!==e.z?`(${e.x}, ${e.y}, Z${e.z}→${n.z})`:`(${e.x}, ${e.y}, Z${e.z})`):We(b("selectTileHint"))),p("div","wb-insp-head-meta",t,i));let r=p("div","wb-stack-list wb-vv-atom-list");if(this.vvTileLoading)r.append(We(b("loading")));else if(this.vvError)r.append(p("div","wb-vv-err",this.vvError));else if(!e)r.append(We(b("liveVvClickTileHint")));else if(this.vvAtoms.length===0)r.append(We(b("liveVvEmptyTile")));else for(let k of this.vvAtoms){let P=String(k.id),g=k.path||k.type||"/datum",T=k.kind||bt(g),L=P===this.vvSelectedId,w=T!=="turf"&&T!=="area"?p("button","wb-icon-mini danger","×"):null;w&&(w.type="button",w.title=b("liveVvDeleteTip"),w.onclick=M=>{M.stopPropagation(),this.deleteLiveAtom(k.id)});let _=p("div","wb-stack-item wb-vv-atom"+(L?" is-selected":""),p("span","wb-vv-id mono",`#${P}`),p("div","wb-stack-info",p("div","wb-stack-name",k.name||g.split("/").at(-1)||g),p("div","wb-stack-path mono",g)),w);_.onclick=()=>{this.inspectLiveObj(P)},r.append(_)}if(this.vvAtomsEl.replaceChildren(p("div","wb-section-bar",p("h3","",`${b("liveVvAtoms")} (${this.vvAtoms.length})`)),r),!this.vvSelectedId){this.vvVarsEl.replaceChildren(We(b("liveVvPickAtomHint")));return}let o=this.vvSelectedObj,s=le(this.vvVarFilter,"search");s.className="wb-var-filter",s.placeholder=b("filterVars"),s.oninput=()=>{this.vvVarFilter=s.value,this.renderVvVarRows(l)};let c=p("button","wb-icon-mini","↻");c.type="button",c.title=b("liveVvRefresh"),c.onclick=()=>{this.vvSelectedId&&this.inspectLiveObj(this.vvSelectedId)};let l=p("div","wb-var-rows");this.vvObjLoading&&!o?l.append(We(b("loading"))):this.renderVvVarRows(l);let d=le("","text");d.className="mono",d.placeholder=b("varKey");let h=le("","text");h.className="mono",h.placeholder=b("varValue");let f=p("button","wb-mini-btn primary","✓");f.type="button",f.title=b("liveVvSetVar");let v=()=>{if(!this.vvSelectedId)return;let k=d.value.trim();if(!/^[A-Za-z_][A-Za-z0-9_]*$/.test(k)){j(b("invalidVarName"),!0);return}this.setLiveVar(this.vvSelectedId,k,h.value.trim()||"null"),d.value="",h.value=""};f.onclick=v,h.onkeydown=k=>{k.key==="Enter"&&(k.preventDefault(),v())};let x=[p("div","wb-section-bar",p("h3","",`${b("liveVvVars")} #${this.vvSelectedId}`),c)];if(o?.path&&x.push(p("div","wb-var-target mono",o.path)),o&&(o.path.startsWith("/mob")||o.kind==="mob")){let k=this.getSelectedClientInfo(),P=k?H(`附身控制（${k.key||k.ckey}）`,`Possess (${k.key||k.ckey})`):H("附身控制（需先选目标玩家）","Possess (select target first)"),g=p("button","wb-live-btn wb-live-possess-btn",P);g.type="button",g.title=k?H(`将 ${k.key||k.ckey} 切换到此生物 #${o.id} (${o.path})`,`Switch ${k.key||k.ckey} to possess #${o.id} (${o.path})`):H("点击前请先在「角色工具」中选择目标玩家，避免影响其他在线玩家","Choose a target player in Actor Tools first so other online players are not affected"),g.disabled=this.busyAction||!Number.isFinite(Number(o.id)),g.onclick=()=>{this.possessLiveMob(o.id)},x.push(p("div","wb-live-vv-actions",g))}x.push(s,l,p("div","wb-var-add-row",d,h,f)),this.vvVarsEl.replaceChildren(...x)}renderVvVarRows(e){let t=this.vvSelectedObj;if(!t){e.replaceChildren(We(b("loading")));return}let i=this.vvVarFilter.trim().toLowerCase(),n=i?t.vars.filter(l=>l.name.toLowerCase().includes(i)||l.value.toLowerCase().includes(i)):t.vars,r=n.filter(l=>l.isOwn),o=n.filter(l=>!l.isOwn),s=document.createDocumentFragment(),c=l=>{let d=le(l.value,"text");d.className="mono wb-vv-val-inp";let h=p("button","wb-icon-mini","✓");h.type="button",h.title=b("liveVvSetVar");let f=()=>{if(!this.vvSelectedId)return;let x=d.value.trim();x!==l.value&&this.setLiveVar(this.vvSelectedId,l.name,x||"null")};h.onclick=f,d.onkeydown=x=>{x.key==="Enter"&&(x.preventDefault(),f())};let v=p("div","wb-var-row"+(l.isOwn?" is-edited":""),p("div","wb-var-head",p("span","wb-var-name mono",l.name),l.defaultValue!==void 0&&l.isOwn?p("span","wb-var-def mono",`= ${l.defaultValue}`):null),p("div","wb-var-ctrl wb-vv-var-ctrl",d,h));s.append(v)};if(r.length>0){s.append(p("div","wb-var-group-title",`${b("liveVvOwnVars")} (${r.length})`));for(let l of r)c(l)}if(o.length>0){s.append(p("div","wb-var-group-title",`${b("liveVvDefaultVars")} (${o.length})`));let l=i?120:60;for(let d of o.slice(0,l))c(d);o.length>l&&s.append(We(b("moreVarsHint").replace("{n}",String(o.length-l))))}n.length===0&&s.append(We(b("noMatchingVars"))),e.replaceChildren(s)}wireSplitResizer(){let e=!1,t=0,i=0;this.splitResizerEl.addEventListener("pointerdown",r=>{r.button===0&&(e=!0,t=r.clientX,i=this.splitPaneEl.getBoundingClientRect().width||420,this.splitResizerEl.setPointerCapture(r.pointerId),this.splitResizerEl.classList.add("is-dragging"),this.iframeEl.style.pointerEvents="none")},{signal:this.signal}),this.splitResizerEl.addEventListener("pointermove",r=>{if(!e)return;let o=this.splitPaneEl.closest(".wb2");if(!o)return;let s=t-r.clientX,c=Math.max(320,Math.round(o.getBoundingClientRect().width*.65)),l=Math.max(260,Math.min(c,Math.round(i+s)));o.style.setProperty("--wb-live-w",`${l}px`)},{signal:this.signal});let n=()=>{e&&(e=!1,this.splitResizerEl.classList.remove("is-dragging"),this.iframeEl.style.pointerEvents="")};this.splitResizerEl.addEventListener("pointerup",n,{signal:this.signal}),this.splitResizerEl.addEventListener("pointercancel",n,{signal:this.signal})}};var Kn="dmrun.world2.autosave",ss="dmrun.world2.maps",ea=class{constructor(e){this.storage=e}storage;raw(e){return this.attempt(t=>t.getItem(os(e)))??null}read(e){return op(this.raw(e))}write(e,t){return this.attempt(i=>(i.setItem(os(e),JSON.stringify(t.toDraftSnapshot())),!0))??!1}drop(e){this.attempt(t=>t.removeItem(os(e)))}ids(){return this.attempt(e=>{let t=[];for(let i=0;i<e.length;i++){let n=e.key(i);n===Kn?t.unshift(""):n?.startsWith(Kn+".")&&t.push(n.slice(Kn.length+1))}return t.filter(i=>this.read(i))})??[]}notes(){try{let{active:e,maps:t}=JSON.parse(this.attempt(i=>i.getItem(ss))??"");return{active:String(e),maps:t.filter(lp).slice(0,32)}}catch{return{active:"",maps:[]}}}remember(e){this.attempt(t=>t.setItem(ss,JSON.stringify(e)))}clear(){for(let e of this.ids())this.drop(e);this.attempt(e=>e.removeItem(ss))}attempt(e){try{return this.storage&&e(this.storage)}catch{return}}};function Al(){try{return sessionStorage}catch{return}}function os(a){return a?`${Kn}.${a}`:Kn}function op(a){try{let e=JSON.parse(a??"");return e.format==="dmrun-world-doc-v2"&&e.edits?.length>0?e:void 0}catch{return}}function lp(a){return typeof a?.id=="string"&&Number.isInteger(a.z)&&(a.path===null||typeof a.path=="string")}function Dl(a,e,t){let i=a.getStack(e.x,e.y,e.z),n=a.getStack(t.x,t.y,e.z),r=i?.[e.index];if(!i||!n||!r||r.kind==="area")return;if(t.x===e.x&&t.y===e.y)return e;let o=i.filter((l,d)=>d!==e.index);r.kind==="turf"&&!o.some(ta)&&o.splice(cs(o),0,$l());let s=r.kind==="turf"?n.filter(l=>!ta(l)):[...n],c=cs(s);return s.splice(c,0,r),a.setTileStack(e.x,e.y,o,e.z),a.setTileStack(t.x,t.y,s,e.z),{...t,z:e.z,index:c}}function Rl(a,e,t,i){let n=a.getStack(e.x,e.y,e.z),r=n?.[e.index];if(!n||!r)return!1;let o=n.map(me);return o[e.index]=Il(Il(r,"pixel_x",t.x,i),"pixel_y",t.y,i),a.setTileStack(e.x,e.y,o,e.z)}function zl(a,e,t){let i=(n,r,o,s)=>Math.max(1-r,Math.min(s-o-r+1,n));return{x:i(t.x,e.x,e.width,a.width),y:i(t.y,e.y,e.height,a.height)}}function Bl(a,e,t,i,n,r){if(!t.x&&!t.y)return!1;let o=l=>{let d=r?.types[l.path];return mt(l,n,d)&&!dt(l,n,d)},s=[];for(let l=e.y;l<e.y+e.height;l++)for(let d=e.x;d<e.x+e.width;d++){let h=a.getStack(d,l,i);h&&s.push({x:d,y:l,items:h.filter(o)})}for(let{x:l,y:d}of s)a.setTileStack(l,d,cp(a.getStack(l,d,i).filter(h=>!o(h))),i);let c=!1;for(let{x:l,y:d,items:h}of s){let f=a.getStack(l+t.x,d+t.y,i);if(!f)continue;let v=g=>h.some(T=>T.kind===g),k=[...f.filter(g=>ls(g)?!v(g.kind):!o(g)),...h],P=[...k.filter(g=>!ls(g)),...k.filter(ta),...k.filter(g=>g.kind==="area")];c=a.setTileStack(l+t.x,d+t.y,P,i)||c}return c}var ta=a=>a.kind==="turf",ls=a=>a.kind==="turf"||a.kind==="area",$l=()=>$("/turf/open/space");function cs(a){let e=a.findIndex(ls);return e<0?a.length:e}function cp(a){let e=[...a];return e.some(ta)||e.splice(cs(e),0,$l()),e.some(t=>t.kind==="area")||e.push($("/area/space")),e}function Il(a,e,t,i){let n=i?.types[a.path],r=a.vars.some(l=>l.key===e),o=r?ut(a,e):n?.[e]??0;if(!t||o===void 0)return a;let s=o+t,c=s===(n?.[e]??0)&&!!(n||!r);return st(a,e,c?null:String(s))}var na=class{constructor(e){this.drafts=e}drafts;list=[];active;get unsaved(){return this.list.filter(e=>this.dirty(e))}add(e,t=!1){let i=this.spare(e,t);return this.list.splice(this.active?this.list.indexOf(this.active)+1:this.list.length,0,i),i}spare(e,t=!1){let i=this.freeId();return{...ia(i,Jn(i,e)),doc:e,multiZ:e.zLevels.length>1,fresh:t}}replace(e,t){let{id:i}=e;Object.assign(e,ia(i,Jn(i,t)),{hits:void 0,camera:void 0},{doc:t,multiZ:t.zLevels.length>1})}restore(e,t){let i={...ia(e,Jn(e,t)),doc:t,multiZ:t.zLevels.length>1};return this.list=this.list.filter(n=>n===this.active||n.id!==e),this.list.splice(Math.max(0,this.list.indexOf(this.active)),this.active?1:0,i),this.active=i}close(e){let t=this.list.indexOf(e);return t<0?this.active:(this.list.splice(t,1),this.drafts.drop(e.id),this.active===e&&(this.active=void 0),this.active??this.list[Math.min(t,this.list.length-1)])}byPath(e){return this.list.find(t=>dp(t)===e)}dirty(e){return e.doc?e.doc.dirty:e.drafted}replaceable(e){let{doc:t,fresh:i}=e;return i&&!!t&&!t.dirty&&!t.canUndo&&!t.canRedo}keep(e){!e.touched||!e.doc||(e.touched=!1,e.draftFailed=!1,e.doc.dirty?e.draftFailed=!this.drafts.write(e.id,e.doc):this.drafts.drop(e.id))}remember(){let e=this.list.filter(t=>!this.replaceable(t));this.drafts.remember({active:this.active?.id??"",maps:e.map(t=>t.note=t.doc?Jn(t.id,t.doc,t.camera):t.note)})}recover(){let{active:e,maps:t}=this.drafts.notes(),i=new Set(this.list.map(o=>o.id));for(let o of this.drafts.ids()){let s=this.drafts.read(o);s&&!t.some(c=>c.id===o)&&t.push({id:o,path:s.path,title:s.title,z:s.z||1})}let n=new Set(this.drafts.ids()),r=t.filter(({id:o,path:s})=>!i.has(o)&&(s||n.has(o)));return this.list.push(...r.map(o=>({...ia(o.id,o),drafted:n.has(o.id)}))),this.list.find(o=>o.id===e)??this.list[0]}forget(){this.list=[],this.active=void 0,this.drafts.clear()}freeId(){let e=new Set([...this.list.map(i=>i.id),...this.drafts.ids(),...this.drafts.notes().maps.map(i=>i.id)]);if(!e.has(""))return"";let t=2;for(;e.has(`m${t}`);)t++;return`m${t}`}};function dp({doc:a,note:e}){return a?a.path:e.path}function fi({doc:a,note:e}){let{path:t,title:i}=a?Jn("",a):e;return i||t?.split(/[\\/]/).at(-1)||""}function Jn(a,e,t){return{id:a,path:e.path,z:e.z,...e.displayTitle&&{title:e.displayTitle},...t&&{camera:{...t}}}}function ia(a,e){return{id:a,note:e,camera:e.camera,selection:null,tile:null,tileChosen:!1,multiZ:!1,lint:[],lintDone:!1,saving:!1,fresh:!1,touched:!1,drafted:!1,draftFailed:!1}}var Ol={right:"M9 6l6 6-6 6",down:"M6 9l6 6 6-6",pages:"M8 9l4-4 4 4M8 15l4 4 4-4",plus:"M12 5v14M5 12h14",close:"M6 6l12 12M18 6L6 18",search:"M17 10.5a6.5 6.5 0 1 1-13 0a6.5 6.5 0 0 1 13 0M15.5 15.5L21 21",gear:"M4 7h9M17 7h3M4 17h3M11 17h9M17 7a2 2 0 1 1-4 0a2 2 0 0 1 4 0M11 17a2 2 0 1 1-4 0a2 2 0 0 1 4 0",user:"M16 8a4 4 0 1 1-8 0a4 4 0 0 1 8 0M4 21c0-4.5 3.5-7 8-7s8 2.5 8 7",map:"M3 6l6-2l6 2l6-2v14l-6 2l-6-2l-6 2zM9 4v14M15 6v14",image:"M4 4h16v16H4zM4 17l5-5l4 4l3-3l4 4M10 8.5a1.5 1.5 0 1 1-3 0a1.5 1.5 0 0 1 3 0",palette:"M12 3a9 9 0 1 0 0 18c2 0 2-1.500 1.500-2.500c-.7-1.500 0-3 2-3H18a3 3 0 0 0 3-3C21 7 17 3 12 3M8 10h.01M12 7h.01M16 10h.01",region:"M3 8V3h5M16 3h5v5M21 16v5h-5M8 21H3v-5M9 9h6v6H9z",server:"M3 4h18v6H3zM3 14h18v6H3zM7 7h.01M7 17h.01",code:"M8 7l-5 5l5 5M16 7l5 5l-5 5M14 4l-4 16",access:"M14 9a5 5 0 1 1-10 0a5 5 0 0 1 10 0M13 12l8 8M17 16l-2 2M20 19l-2 2",home:"M4 11l8-7l8 7v9H4zM10 20v-6h4v6",folder:"M3 19V5h6l2 3h10v11z",tree:"M4 4h5v5H4zM15 8h5v4h-5zM15 16h5v4h-5zM6.500 9v9H15M6.500 10H15",blocks:"M4 10h10v10H4zM14 3h7v7h-7z",star:"M12 3.500l2.600 5.400l5.900.8l-4.300 4.100l1.100 5.900L12 16.800l-5.300 2.900l1.100-5.900l-4.300-4.100l5.900-.8z",clock:"M21 12a9 9 0 1 1-18 0a9 9 0 0 1 18 0M12 7v5l3.500 2",more:"M5 12h.01M12 12h.01M19 12h.01",pick:"M13 7l4 4M15.500 4.500a2.500 2.500 0 0 1 4 4L10 18H6v-4zM6 18l-3 3",copy:"M9 9h11v11H9zM5 15H4V4h11v1",paste:"M8 4H5v16h6M16 9V4h-3M8 3h5v3H8zM12 11h8v10h-8z",trash:"M4 7h16M9 7V4h6v3M6 7l1 14h10l1-14M10 11v6M14 11v6",up:"M12 20V5M6 11l6-6l6 6",arrowDown:"M12 4v15M6 13l6 6l6-6",arrowLeft:"M20 12H5M11 6l-6 6l6 6",arrowRight:"M4 12h15M13 6l6 6l-6 6",rotate:"M20 12a8 8 0 1 1-2.500-5.800M20 3v5h-5",reset:"M4 12a8 8 0 1 0 2.500-5.800M4 3v5h5",clean:"M4 20L15 9M17 3v4M15 5h4M20 12v3M18.500 13.500h3M8 4v3M6.500 5.500h3",replace:"M4 4h7v7H4zM13 13h7v7h-7zM15 5h4v4M9 19H5v-4",duplicate:"M4 4h12v12H4zM8 20h12V8M10 7v6M7 10h6",sliders:"M4 6h10M18 6h2M4 12h3M11 12h9M4 18h8M16 18h4M16 4v4M9 10v4M14 16v4",pulse:"M3 12h4l3-8l4 16l3-8h4",warning:"M12 4L2.500 20h19zM12 10v4M12 17h.01",terminal:"M4 6l6 6l-6 6M13 18h7",check:"M5 12.500l4.500 4.500L19 7",external:"M14 4h6v6M20 4l-9 9M18 14v6H4V6h6",dock:"M3 4h18v16H3zM9 4v16",dockRight:"M3 4h18v16H3zM15 4v16",hidden:"M4 4l16 16M9.500 5.500A10 10 0 0 1 22 12a15 15 0 0 1-3 3.700M6 7.500A15 15 0 0 0 2 12c2 4 6 7 10 7c1.500 0 3-.4 4.300-1",lock:"M5 11h14v9H5zM8 11V8a4 4 0 0 1 8 0v3",download:"M12 4v11M7 11l5 5l5-5M4 20h16",open:"M3 19V5h6l2 3h8v3M3 19l3-8h16l-3 8z",next:"M12 5v14M6 13l6 6l6-6",full:"M9 4H4v5M15 4h5v5M9 20H4v-5M15 20h5v-5",target:"M12 3v5M12 16v5M3 12h5M16 12h5M15 12a3 3 0 1 1-6 0a3 3 0 0 1 6 0",swap:"M4 8h14M14 4l4 4l-4 4M20 16H6M10 12l-4 4l4 4"};function Ue(a,e=15){let t="http://www.w3.org/2000/svg",i=document.createElementNS(t,"svg"),n=document.createElementNS(t,"path");return i.setAttribute("viewBox","0 0 24 24"),i.setAttribute("width",String(e)),i.setAttribute("height",String(e)),i.setAttribute("aria-hidden","true"),i.classList.add("dk-i"),i.classList.toggle("dk-dots",a==="more"),n.setAttribute("d",Ol[a]??Ol.more),i.append(n),i}var up={brush:"B",line:"L",connect:"C",rect:"R",rect_outline:"",fill:"F",erase:"E",select:"S",paste:"V",move:"M",inspect:"I",pick:"P",pan:"Space",rotate:"Q",mirrorH:"H",mirrorV:"J",grid:"G",fit:"0",open:"Ctrl O",save:"Ctrl S",undo:"Ctrl Z",redo:"Ctrl Y",copy:"Ctrl C",find:"Ctrl F",palette:"Ctrl K",slot:"",level:"",next:"",previous:"",goto:"",deselect:"Esc",reset:"",holdPick:"Alt",holdErase:"X"},pp={brush:"1",rect:"2",select:"3",move:"4",slot:"Shift",level:"Ctrl Up",next:"F3",previous:"Shift F3",goto:"Ctrl G",deselect:"Ctrl D",reset:"F5",holdPick:"S",holdErase:"D"},Ei=(a,e)=>(a==="strongdmm"?pp[e]:void 0)??up[e],Vl={KeyS:"pick",KeyD:"delete",KeyR:"replace"};function Hl(a){let e=a.ctrlKey||a.metaKey,t=Number(/^Digit([1-9])$/.exec(a.code)?.[1]??0);if(a.key==="F3")return{do:"hit",step:a.shiftKey?-1:1};if(a.key==="F5"&&!e)return{do:"reset"};if(e)return t>=1&&t<=4?{do:"layers",index:t-1}:a.key==="ArrowUp"?{do:"level",step:1}:a.key==="ArrowDown"?{do:"level",step:-1}:a.code==="KeyG"?{do:"goto"}:a.code==="KeyD"?{do:"deselect"}:void 0;if(t&&a.shiftKey)return{do:"slot",index:t-1};if(t===1)return{do:"tool",tool:"brush"};if(t===2)return{do:"tool",tool:"rect"};if(t===3)return{do:"tool",tool:"select"};if(t===4)return{do:"tool",tool:"move"};if(t)return{do:"nothing"};let i=ds(a.code);return i&&{do:"hold",held:i}}var ds=a=>Object.hasOwn(Vl,a)?Vl[a]:void 0;var hp={left:[200,460],right:[280,520],bottom:[120,560],overview:[90,360]};var fp=()=>({left:240,right:318,bottom:220,overview:174,leftOpen:!0,rightOpen:!0,overviewOpen:!0,list:null,leftTab:"types",rightTab:"inspector",sections:{}});function us(a,e){let[t,i]=hp[a];return typeof e=="number"&&Number.isFinite(e)?Math.round(Math.max(t,Math.min(i,e))):fp()[a]}function Yt(a,e,t={}){let i=Et("div","dk-menu-list");i.setAttribute("role","menu");let n=Et("div","dk-menu");t.width&&(n.style.width=`${t.width}px`);let r="",o=-1,s=[];if(t.search){let x=Et("label","dk-in"),k=document.createElement("input");k.type="search",k.placeholder=t.search,k.setAttribute("aria-label",t.search),k.spellcheck=!1,k.oninput=()=>{r=k.value,c()},x.append(Ue("search",14),k),n.append(x)}else n.tabIndex=-1;n.append(i),n.addEventListener("keydown",x=>{if(x.stopPropagation(),x.key==="ArrowDown")d(o+1);else if(x.key==="ArrowUp")d(o-1);else if(x.key==="Enter")h(s[o]?.item);else if(x.key==="Tab")v();else return;x.preventDefault()});function c(){let x=r.trim().toLowerCase(),k=typeof e=="function"?e(r.trim()):e,P=x&&typeof e!="function"?k.filter(T=>T.run&&T.label?.toLowerCase().includes(x)):k;s=[];let g=P.map(l);t.title&&!x&&g.unshift(l(t.title),Et("hr")),P.length||g.push(Et("div","dk-menu-empty",t.empty??"")),i.replaceChildren(...g),o=-1,(t.search||x)&&d(0),f()}function l(x){if(x.line)return Et("hr");let k=x.on?Ue("check"):typeof x.icon=="string"?Ue(x.icon):x.icon??Et("span");if(x.head||!x.run)return Et("div",x.head?"dk-menu-head":"dk-menu-title",k,Et("span","dk-cut",x.label??""));let P=Et("button","dk-mi",k,Et("span","dk-cut",x.label??""));if(x.note&&P.append(Et("span","dk-note",x.note)),x.key&&P.append(Et("kbd","",x.key)),P.type="button",P.setAttribute("role",x.on===void 0?"menuitem":"menuitemradio"),x.on!==void 0&&P.setAttribute("aria-checked",String(x.on)),x.note&&(P.title=`${x.label} ${x.note}`),P.disabled=!!x.off,P.onclick=()=>h(x),!x.off){let g=s.push({item:x,row:P})-1;P.onpointermove=()=>o!==g&&d(g,!1)}return P}function d(x,k=!0){s.length&&(s[o]?.row.classList.remove("on"),o=(x+s.length)%s.length,s[o].row.classList.add("on"),k&&s[o].row.scrollIntoView?.({block:"nearest"}))}function h(x){!x?.run||x.off||(v(),x.run())}let f=()=>Fl(n,a,t.end),v=Nl(n,a);return c(),(n.querySelector("input")??n).focus({preventScroll:!0}),{close:v,refresh:()=>n.isConnected&&c()}}function jl(a,e){let t=Et("div","dk-menu dk-panel",e);t.tabIndex=-1;let i=Nl(t,a);return Fl(t,a,!0),t.focus({preventScroll:!0}),i}var ps;var hs;function Nl(a,e){ps?.();let t=document.activeElement,i=new AbortController,n=()=>{if(i.signal.aborted)return;i.abort();let o=a.contains(document.activeElement);a.remove(),ps=void 0,e instanceof HTMLElement&&e.setAttribute("aria-expanded","false"),o&&t instanceof HTMLElement&&t.isConnected&&t.focus({preventScroll:!0})};ps=n,e instanceof HTMLElement&&e.setAttribute("aria-expanded","true"),document.body.append(a);let{signal:r}=i;return document.addEventListener("pointerdown",o=>{let s=o.target;a.contains(s)||s.closest?.(".dm-cselect-menu")||(hs=e instanceof HTMLElement&&e.contains(s)?e:void 0,n())},{capture:!0,signal:r}),window.addEventListener("keydown",o=>{o.key==="Escape"&&(o.preventDefault(),o.stopImmediatePropagation(),n())},{capture:!0,signal:r}),window.addEventListener("resize",n,{signal:r}),window.addEventListener("blur",n,{signal:r}),n}function ri(a,e){a.setAttribute("aria-haspopup","true"),a.addEventListener("click",()=>{let t=hs===a;hs=void 0,t||e()})}function Fl(a,e,t=!1){let{width:i,height:n}=a.getBoundingClientRect(),r,o,s;if(e instanceof HTMLElement){let c=e.getBoundingClientRect();r=t?c.right-i:c.left,o=c.bottom+4,s=c.top-4-n}else r=e.x,o=e.y,s=innerHeight-n-6;o+n>innerHeight-6&&(o=Math.max(6,s)),a.style.left=`${Math.max(6,Math.min(r,innerWidth-i-6))}px`,a.style.top=`${o}px`}function Et(a,e="",...t){let i=document.createElement(a);return e&&(i.className=e),i.append(...t),i}function fs(a,e,t,i,n=a==="row"?-1:1){let r=p("div",`dk-sash dk-sash-${a}`);r.tabIndex=0,r.setAttribute("role","separator"),r.setAttribute("aria-orientation",a==="column"?"vertical":"horizontal");let o=d=>a==="column"?d.clientX:d.clientY,s=0,c=0,l=!1;r.addEventListener("pointerdown",d=>{d.button===0&&(l=!0,s=o(d),c=e(),r.setPointerCapture(d.pointerId))}),r.addEventListener("mousedown",d=>d.preventDefault()),r.addEventListener("pointermove",d=>{l&&t(c+(o(d)-s)*n)});for(let d of["pointerup","pointercancel"])r.addEventListener(d,()=>l=!1);return r.addEventListener("dblclick",i),r.addEventListener("keydown",d=>{let[h,f]=a==="column"?["ArrowLeft","ArrowRight"]:["ArrowUp","ArrowDown"];if(d.key==="Enter")i();else if(d.key===h)t(e()-16*n);else if(d.key===f)t(e()+16*n);else return;d.preventDefault(),d.stopPropagation()}),r}var ms=500,mp={maps:"atelier/dmm/list",sprites:"atelier/dmi/tree"};function Zl(a){let e=le("","search"),t=p("div","dk-tray full"),i=p("div","dk-files-list"),n=p("div","dk-pane dk-files",p("div","dk-pane-head",p("label","dk-in",Ue("search",14),e)),p("div","dk-pane-head",t),i),r="maps",o=0,s=0;return e.spellcheck=!1,e.oninput=()=>{clearTimeout(o),o=window.setTimeout(l,160)},a.signal.addEventListener("abort",()=>clearTimeout(o),{once:!0}),c(),{root:n,refresh:c};function c(){e.placeholder=R("dk_findFile"),e.setAttribute("aria-label",e.placeholder),t.replaceChildren(...["maps","sprites"].map(h=>{let f=p("button","",R("dk_"+h));return f.type="button",f.setAttribute("aria-pressed",String(r===h)),f.onclick=()=>{r=h,c()},f})),a.desk.layout.leftTab==="files"&&l()}async function l(){let h=++s;if(Y.demo){i.replaceChildren(p("p","dk-empty",R("dk_noFiles")));return}try{let f=await Y.request(mp[r],{query:{q:e.value.trim(),limit:ms},wrap:"files",signal:a.signal});h===s&&i.replaceChildren(...d(f.map(v=>v.path)))}catch(f){h===s&&!a.signal.aborted&&i.replaceChildren(p("p","dk-empty",f.message))}}function d(h){if(!h.length)return[p("p","dk-empty",R("dk_noFiles"))];let f="",v=h.sort((x,k)=>x.localeCompare(k)).flatMap(x=>{let k=x.lastIndexOf("/"),P=x.slice(0,Math.max(0,k)),g=P!==f?[p("div","dk-folder dk-cut",P||"/")]:[];f=P;let T=p("button","dk-li dk-li-name",Ue(r==="maps"?"map":"image",14),p("span","dk-cut",x.slice(k+1)));return T.type="button",T.title=x,T.onclick=()=>r==="maps"?a.act.openMap(x):a.desk.openSprite(x),g[0]&&(g[0].title=P),[...g,T]});return h.length>=ms&&v.push(p("p","dk-empty",R("dk_filesLimit",{n:ms}))),v}}var Wl=new WeakMap,Zi=64;function Ai(a,e){a.width!==Zi&&(a.width=a.height=Zi),a.classList.toggle("dk-blank",!e);let t=a.getContext("2d");if(!t||(t.clearRect(0,0,Zi,Zi),t.imageSmoothingEnabled=!1,!e||e.sw<=0||e.sh<=0))return;let i=bp(e)??{x:0,y:0,w:e.sw,h:e.sh},n=Math.max(i.w,i.h,16),r=Zi/n;try{t.drawImage(e.source,e.sx+i.x,e.sy+i.y,i.w,i.h,(Zi-i.w*r)/2,(Zi-i.h*r)/2,i.w*r,i.h*r)}catch{a.classList.add("dk-blank")}}function bp(a){let e=Wl.get(a.source);e||Wl.set(a.source,e=new Map);let t=[a.sx,a.sy,a.sw,a.sh].join(),i=e.get(t);return i===void 0&&e.set(t,i=gp(a)),i}function gp({source:a,sx:e,sy:t,sw:i,sh:n}){let r=document.createElement("canvas");r.width=i,r.height=n;let o=r.getContext("2d",{willReadFrequently:!0});if(!o)return null;try{o.drawImage(a,e,t,i,n,0,0,i,n);let{data:s}=o.getImageData(0,0,i,n),c=i,l=n,d=-1,h=-1;for(let f=3,v=0;f<s.length;f+=4,v++){if(s[f]<16)continue;let x=v%i,k=(v-x)/i;c=Math.min(c,x),d=Math.max(d,x),l=Math.min(l,k),h=k}return d<0?null:{x:c,y:l,w:d-c+1,h:h-l+1}}catch{return null}}function Qn(a,e){let t=a.resolveVisual(e);return t?a.getSprite(t):a.getTypeThumbnail(e.path)}function Ii(a,e,t="dk-thumb"){let i=p("canvas",t),n=typeof e=="string"?$(e):e,r=()=>{let o=Qn(a,n);return Ai(i,o),!!o};if(!r()){let o=a.watch(()=>{(!i.isConnected||r())&&o()})}return i}function Ne(a,e,t,i=15){let n=p("button","dk-ib");return n.type="button",n.append(Ue(a,i)),n.title=e,n.setAttribute("aria-label",e),t&&(n.onclick=t),n}function bs(a,e,t,i="dk-btn"){let n=p("button",i,p("span","",e));return n.type="button",a&&n.prepend(Ue(a,14)),n.onclick=t,n}var vp=500,yp={error:"close",warning:"warning",info:"more"};function Ul(a){let e=le("","search"),t=p("div","dk-rows"),i=p("div","dk-list-bar"),n=p("p","dk-list-note"),r=p("div","dk-problems",i,n,t);return e.spellcheck=!1,e.oninput=c,o(),{root:r,refresh:o,warn:s,count:()=>a.state().lintDone?xp(a.state().lint):""};function o(){let{lint:l,lintBusy:d}=a.state();e.placeholder=R("dk_filterProblems"),e.setAttribute("aria-label",e.placeholder);let h=bs("warning",R(d?"dk_checking":"dk_check"),a.act.runLint);h.disabled=d;let f=bs("",R("dk_clearMarks"),a.act.clearLint);f.disabled=!l.length,i.replaceChildren(p("label","dk-in",Ue("search",14),e),h,f,p("span","dk-gap"),Ne("close",R("dk_close"),()=>a.desk.showList(null))),s(),c()}function s(){n.hidden=!a.state().lintMissesEdits,n.textContent=R("dk_lintSavedFile")}function c(){let{lint:l,lintDone:d}=a.state(),h=e.value.trim().toLowerCase(),f=l.filter(v=>!h||`${v.message} ${v.code} ${v.path??""}`.toLowerCase().includes(h));if(!f.length){t.replaceChildren(p("p","dk-empty",R(d?l.length?"dk_nothingFound":"dk_noProblems":"dk_notChecked")));return}t.replaceChildren(...f.slice(0,vp).map(v=>{let x=p("button",`dk-row-line sev-${v.severity}`,Ue(yp[v.severity]??"more",13),p("span","dk-cut",v.message),p("span","dk-note dk-cut",v.code),p("span","dk-note",`${v.x}, ${v.y}, ${v.z}`));return x.type="button",x.title=v.message,x.onclick=()=>a.act.jump(v.x,v.y,v.z),x}))}}function xp(a){let e=i=>a.filter(n=>n.severity===i).length;return[["error","dk_errors"],["warning","dk_warnings"],["info","dk_notes"]].map(([i,n])=>[e(i),n]).filter(([i])=>i).map(([i,n])=>R(n,{n:i})).join(", ")||"0"}function Xl(a){let e=p("div","dk-search-steps"),t=p("div","dk-search",a.search.root,e);return a.search.root.prepend(p("div","wb-srch-side",...a.search.root.querySelectorAll(".wb-srch-form, .wb-srch-replace"))),i(),{root:t,refresh:i,count:()=>a.search.hitCount?String(a.search.hitCount):""};function i(){let n=(s,c)=>{let l=Ei(a.desk.keys,c);return l?`${R(s)} (${l})`:R(s)},r=Ne("up",n("dk_previousHit","previous"),()=>a.search.step(-1)),o=Ne("next",n("dk_nextHit","next"),()=>a.search.step(1));r.disabled=o.disabled=!a.search.hitCount,e.replaceChildren(r,o,Ne("close",R("dk_close"),()=>a.desk.showList(null)))}}function er(a,e,t){let{doc:i,filter:n,index:r}=a.state(),o=i.getStack(e,t)??[],s=l=>mt(l,n,r?.types[l.path]),c=o.map(l=>l.kind!=="turf"&&l.kind!=="area"&&s(l)).lastIndexOf(!0);return c>=0?c:Math.max(0,o.findIndex(l=>l.kind==="turf"))}function ra(a,e,t,i){let{doc:n,index:r,clipboard:o,brush:s,filter:c}=a.state(),l=n.getStack(e,t),d=l?.[i];if(!l||!d)return[];let h=r?.types[d.path],f=a.desk.keys,v=d.kind==="turf"||d.kind==="area",x=l.map((T,L)=>L).filter(T=>l[T].kind!=="turf"&&l[T].kind!=="area"),k=dt(d,c,h),P=/^'(.*)'$/.exec(d.vars.find(T=>T.key==="icon")?.value.trim()??"")?.[1]??h?.icon,g=(T,L=i)=>{T&&(a.inspector.select(L),a.act.mutated())};return[{label:R("dk_useAsBrush"),icon:"pick",key:Ei(f,"pick"),run:()=>a.act.setBrush(d)},{label:R("dk_copyTile"),icon:"copy",key:Ei(f,"copy"),run:()=>a.act.copyTile(e,t)},{label:R("dk_paste"),icon:"paste",off:!o,run:()=>a.act.pasteAt(e,t)},{label:R("dk_duplicate"),icon:"duplicate",off:v,run:()=>g(n.duplicateStackItem(e,t,i),i+1)},{label:R("dk_delete"),icon:"trash",key:"Del",off:v&&l.filter(T=>T.kind===d.kind).length<2,run:()=>g(n.deleteStackItem(e,t,i),Math.max(0,i-1))},{line:!0},{label:R("dk_moveUp"),icon:"up",off:v||i===x.at(-1),run:()=>g(n.reorderStack(e,t,i,i+1),i+1)},{label:R("dk_moveDown"),icon:"arrowDown",off:v||i===x[0],run:()=>g(n.reorderStack(e,t,i,i-1),i-1)},{label:R("dk_rotate"),icon:"rotate",run:()=>{let T=l.map(me);T[i]=Fn(d,r),g(n.setTileStack(e,t,T))}},{label:R("dk_clean"),icon:"clean",off:!d.vars.length,run:()=>{Kl(a,e,t,[i])}},{line:!0},{label:R("dk_findAll"),icon:"search",run:()=>a.act.findAll(d.path)},{label:R("dk_replaceAll"),icon:"replace",off:k||s.kind!==d.kind||!!a.state().stamp,run:()=>{wp(a,d.path,s)}},{label:R("dk_showInTypes"),icon:"tree",run:()=>a.act.showInTypes(d.path)},{label:R("dk_openIcon"),icon:"image",off:!P,run:()=>P&&a.desk.openSprite(P)},{line:!0},{label:R("dk_saveTile"),icon:"blocks",run:()=>a.act.saveTile(e,t)}]}function Gl(a,e,t,i){let{doc:n,index:r}=a.state(),o=n.getStack(e,t)?.[i];return o?{label:r?.types[o.path]?.name||o.path.split("/").at(-1),icon:Ii(a.atlas,o)}:{label:""}}function ql(a,e,t){let{doc:i,clipboard:n}=a.state(),r=i.getStack(e,t)??[];return[{label:R("dk_tileAsBrush"),icon:"pick",run:()=>a.act.stampTile(e,t)},{label:R("dk_copyTile"),icon:"copy",key:Ei(a.desk.keys,"copy"),run:()=>a.act.copyTile(e,t)},{label:R("dk_paste"),icon:"paste",off:!n,run:()=>a.act.pasteAt(e,t)},{label:R("dk_saveTile"),icon:"blocks",run:()=>a.act.saveTile(e,t)},{line:!0},{label:R("dk_cleanTile"),icon:"clean",run:()=>{Kl(a,e,t,r.map((o,s)=>s))}}]}async function Kl(a,e,t,i){let{doc:n}=a.state(),r=n.getStack(e,t);if(!r)return;let o=await a.inspector.defaultsFor(i.map(c=>r[c].path));if(a.state().doc!==n||n.getStack(e,t)!==r)return;let s=0;n.beginBatch("clean");for(let c of i)s+=n.sanitizePrefab(e,t,c,o(r[c].path)??{});n.commitBatch(),s&&a.act.mutated(),j(a.tr(s?"sanitizedCount":"sanitizeNone").replace("{n}",String(s)))}async function wp(a,e,t){let{doc:i}=a.state(),n=i.z,r=i.countPath(e),o=R("dk_replaceAllAsk",{n:r,from:Yl(e),to:Yl(t.path)});if(!await Pi(o,{title:R("dk_replaceAll"),confirmLabel:R("dk_replace"),signal:a.signal})||a.state().doc!==i||i.z!==n)return;let s=i.replacePath(e,t);s&&a.act.mutated(),j(R("dk_replaced",{n:s}))}var Yl=a=>a.split("/").slice(-2).join("/");var kp=[["brush","line","connect","rect","rect_outline","fill"],["erase"],["select","move","paste"],["inspect","pick","pan"]],Sp=[["area"],["turf"],["cables","pipes","disposals","decals","objects"],["mobs"]];function Jl(a){let{desk:e,parts:t,act:i,signal:n}=a,r,o=()=>e.keys==="strongdmm",s=V=>Ei(e.keys,V),c=Ul(a),l=Xl(a),d=Zl(a),h=p("button","dk-brush"),f=p("canvas","dk-thumb"),v=p("span","dk-cut"),x=Ne("pages",""),k=p("kbd","dk-slot-hint"),P=p("div","dk-slots",a.hotbar.slotsEl),g=p("div","dk-options",t.connectBar,t.pasteMode),T=p("div","dk-row",t.layers,t.grid,t.areaTint,t.multiZ,t.zSelect),L=p("div","dk-mapbar",h,k,P,x,g,p("span","dk-sep"),t.smart,p("span","dk-gap"),T),y=p("div","dk-tools"),w=p("button","wb2-tool-btn",Ue("pick")),_=p("div","dk-loading");_.hidden=!0;let M=p("div","dk-center",L,t.liveBar,t.banner,p("div","dk-map",y,t.viewport,_)),C=p("span","dk-count"),E=p("button","dk-sec-head"),N=p("div","dk-minimap",t.minimap),B=fs("row",()=>e.layout.overview,V=>{e.saveLayout({overview:us("overview",V)}),i.redraw()},()=>rt()),O=p("section","dk-overview",p("header","",E),N),Z=Ee("left",[{id:"types",icon:"tree",label:"dk_types",body:a.tree.root},{id:"prefabs",icon:"blocks",label:"dk_prefabs",body:t.prefabs,show:i.loadPrefabs},{id:"files",icon:"folder",label:"dk_files",body:d.root,show:d.refresh}],[B,O]),re=Ee("right",[{id:"inspector",icon:"sliders",label:"dk_inspector",body:a.inspector.root},{id:"live",icon:"pulse",label:"dk_live",body:t.live}],[]),ae=V=>(V==="left"?Z:re).root.getBoundingClientRect().width,ee=V=>fs("column",()=>ae(V),q=>e.saveLayout({[V]:us(V,q)}),()=>U(V,!1),V==="left"?1:-1),ye=ee("left"),Ce=ee("right"),ue=p("span","dk-hint dk-cut"),oe=p("span","dk-state dk-cut"),te=p("button","dk-coords"),X=p("span","dk-area dk-cut"),K=p("button","dk-ib","-"),se=p("button","dk-zoom"),_e=p("button","dk-ib","+"),ze=Ne("target","",i.fit),De=Ne("full","",A),Xe=p("div","dk-row",ue,oe,te,X,p("span","dk-row dk-zooms",K,se,_e),ze,De);for(let V of[h,w,E,te,K,se,_e])V.type="button";K.onclick=()=>i.zoom(1/1.25),_e.onclick=()=>i.zoom(1.25),se.onclick=i.zoomReset,ri(te,yt),ri(h,()=>Yt(h,xe(),{width:280})),ri(x,()=>Yt(x,he(),{width:220})),w.onclick=i.pickOnce,E.onclick=rt,h.append(f,v,Ue("down",12));let vt=Ne("down","",i.exportDialog,12),Vt={maps:a.maps,showMap:i.showMap,closeMap:i.closeMap,project:()=>a.state().index?.dme?.split(/[\\/]/).at(-1)?.replace(/\.dme$/i,"")??"",lists:{problems:c.root,search:l.root},counts:()=>({problems:c.count(),search:l.count()}),onList(V){V==="search"&&!a.search.isOpen&&i.openSearch(),V==="problems"&&!a.state().lintDone&&!a.state().lintBusy&&i.runLint()},top:{live:p("div","dk-row",t.goLive),history:p("div","dk-row",t.undo,t.redo),save:p("div","dk-row dk-save",t.save,vt)},status:Xe,openMenu:()=>[{label:R("dk_openMap"),icon:"open",key:s("open"),run:()=>Pt(i.openDialog)},{label:R("dk_newMap"),icon:"map",run:()=>Pt(i.newDialog)}],projectMenu:Be,find:V=>a.tree.find(V,12).map(({path:q,name:pe})=>({label:pe||q.split("/").at(-1),note:q,icon:Ii(a.atlas,q),run:()=>Pt(()=>i.showInTypes(q))})),commands:Gt,openMap:V=>i.openMap(V.path,V.width?V:void 0)};t.workspace.replaceChildren(Z.root,ye,M,t.splitSash,t.split,Ce,re.root),t.frame.classList.add("dk-frame"),t.frame.replaceChildren(t.workspace),ve(),ge(),e.attach(Vt,n),window.addEventListener("dmrun-desk-keys",ge,{signal:n}),window.addEventListener("dmrun-desk-layout",Se,{signal:n});let W=new ResizeObserver(ie);W.observe(N);let At=0,ot=a.atlas.watch(()=>{At||=requestAnimationFrame(()=>{At=0,je()})});return n.addEventListener("abort",()=>{ot(),W.disconnect(),cancelAnimationFrame(At)},{once:!0}),{sync:de,status:Oe,relabel:ge,showInspector:ne,keydown:xt,keyup:It,release:sr,problems(){c.refresh(),e.changed()},hits(){l.refresh(),e.changed()},menuAt(V,q,pe){let Ve=er(a,V.x,V.y);i.selectTile(V.x,V.y,Ve),Yt({x:q,y:pe},ra(a,V.x,V.y,Ve),{width:262,search:R("dk_search"),title:Gl(a,V.x,V.y,Ve)})},busy(V){_.textContent=V&&R("dk_opening",{name:V}),_.hidden=!V,e.changed()},get held(){return r},get strong(){return o()}};function Ee(V,q,pe){let Ve=p("div","dk-dock-tabs"),Ge=p("div","dk-rail"),at=p("aside",`dk-dock dk-dock-${V}`,Ve,...q.map(et=>et.body),...pe,Ge);Ve.setAttribute("role","tablist");let wt=et=>{e.saveLayout(V==="left"?{leftTab:et,leftOpen:!0}:{rightTab:et,rightOpen:!0}),Se()};return{root:at,choose:wt,draw(et,qt){at.classList.toggle("dk-folded",!qt),Ve.replaceChildren(...q.map(lt=>{let Ct=p("button","dk-dock-tab",Ue(lt.icon,14),p("span","dk-cut",R(lt.label)));return Ct.type="button",Ct.setAttribute("role","tab"),Ct.setAttribute("aria-selected",String(lt.id===et)),Ct.onclick=()=>wt(lt.id),Ct}),p("span","dk-gap"),Ne(V==="left"?"dock":"dockRight",R("dk_foldPanel"),()=>U(V,!1),14)),Ge.replaceChildren(...q.map(lt=>Ne(lt.icon,R(lt.label),()=>wt(lt.id))));for(let lt of q){let Ct=!qt||lt.id!==et;lt.body.hidden&&!Ct&&lt.show?.(),lt.body.hidden=Ct}for(let lt of pe)lt.hidden=!qt}}}function Se(){let{leftTab:V,rightTab:q,leftOpen:pe,rightOpen:Ve,overviewOpen:Ge}=e.layout;Z.draw(V,pe),re.draw(q,Ve),ye.hidden=!pe,Ce.hidden=!Ve,B.hidden=!pe||!Ge,N.hidden=!Ge,E.setAttribute("aria-expanded",String(Ge)),E.replaceChildren(Ue(Ge?"down":"right",12),p("b","",R("dk_overview")),C),i.redraw()}function U(V,q){e.saveLayout(V==="left"?{leftOpen:q}:{rightOpen:q}),Se()}function rt(){e.saveLayout({overviewOpen:!e.layout.overviewOpen}),Se()}function A(){let{leftOpen:V,rightOpen:q}=e.layout,pe=!V&&!q;e.saveLayout({leftOpen:pe,rightOpen:pe}),Se()}function ne(V){re.choose(V)}function ie(){let{width:V,height:q}=N.getBoundingClientRect();V<1||q<1||t.minimap.width===Math.round(V)&&t.minimap.height===Math.round(q)||(t.minimap.width=Math.round(V),t.minimap.height=Math.round(q),i.redraw())}function ve(){let V={pick:w};for(let q of kp)y.append(...q.map(pe=>V[pe]??t.tools.get(pe)),p("hr"));y.append(t.rotate,t.mirrorH,t.mirrorV)}function ge(){for(let[q,pe]of t.tools)tr(pe,R("dk_tool_"+q),s(q));tr(w,R("dk_tool_pick"),s("pick")),tr(t.rotate,R("dk_rotate"),s("rotate")),tr(t.mirrorH,R("dk_mirrorH"),s("mirrorH")),tr(t.mirrorV,R("dk_mirrorV"),s("mirrorV")),gt(t.undo,R("dk_undo"),s("undo")),gt(t.redo,R("dk_redo"),s("redo")),gt(t.smart,R("dk_smartReplace")),gt(t.layers,R("dk_layers")),gt(t.grid,R("dk_grid"),s("grid")),gt(t.areaTint,R("dk_areaColors")),gt(t.multiZ,R("dk_levelsBelow")),gt(x,R("dk_slotPages"),"[ ]"),gt(te,R("dk_goTo"),s("goto")),gt(se,R("dk_zoomReset")),gt(_e,R("dk_zoomIn")),gt(K,R("dk_zoomOut")),gt(ze,R("dk_wholeMap"),s("fit")),gt(De,R("dk_mapOnly")),gt(vt,R("dk_saveOptions")),gt(t.zSelect,R("dk_level"),s("level"));let V=t.goLive.querySelector("span");V&&(V.textContent=R("dk_goLive")),k.textContent=s("slot"),k.hidden=!s("slot"),a.tree.refreshLocale(),a.inspector.refresh(),c.refresh(),l.refresh(),d.refresh(),Se(),de(),e.changed()}function de(){let{doc:V,brush:q,stamp:pe,tool:Ve,clipboard:Ge}=a.state();je(),v.textContent=pe?R("dk_tileBrush",{n:pe.length}):Ht(q.path),h.title=pe?R("dk_brush"):`${R("dk_brush")}, ${q.path}`,C.textContent=`${V.width} x ${V.height}`,t.pasteMode.hidden=Ve!=="paste"||!Ge;let at=Ve==="connect"||!t.pasteMode.hidden;g.hidden=!at,c.warn(),P.hidden=x.hidden=at,k.hidden=at||!s("slot"),e.changed(),Oe()}function je(){let{brush:V,stamp:q}=a.state(),pe=q?.find(Ve=>Ve.kind==="obj"||Ve.kind==="mob")??q?.[0]??V;Ai(f,Qn(a.atlas,pe))}function Oe(){let{doc:V,hover:q,tile:pe,camera:Ve,index:Ge,readonly:at,draftFailed:wt}=a.state(),et=q??pe;ir(te,et?`${et.x}, ${et.y}`:`${V.width} x ${V.height}`);let qt=et&&V.getStack(et.x,et.y)?.find(Kt=>Kt.kind==="area");ir(X,qt?Ge?.types[qt.path]?.name||Ht(qt.path):""),ir(se,`${Math.round(Ve.zoom/32*100)}%`);let{sheetsLoaded:lt,spritesCached:Ct}=a.atlas.getStats();X.title=qt?.path??"",se.title=`${R("dk_zoomReset")}, ${lt} DMI, ${Ct} spr`;let hn=V.totalChangedTiles;ir(oe,[hn?R("dk_tilesChanged",{n:hn}):"",wt?R("dk_draftFailed"):"",V.isLiveSnapshot?R("dk_snapshot"):at?R("dk_readonly"):""].filter(Boolean).join(", ")),oe.title=oe.textContent??"",ir(ue,Je()),ue.title=ue.textContent??""}function Je(){if(r==="delete")return R(aa?"dk_held_deleteTile":"dk_held_delete");if(r==="replace")return R("dk_held_replace");if(r==="pick"||t.frame.dataset.mod==="pick")return R("dk_held_pick");if(t.frame.dataset.mod==="erase")return R("dk_held_delete");let{tool:V,selection:q}=a.state();return V==="move"?R("dk_hintMove"):V==="select"&&q?R("dk_hintSelection",{key:s("deselect")}):o()?R("dk_hintStrong"):V==="brush"?R("dk_hintBrush",{pick:s("holdPick"),erase:s("holdErase")}):""}function Ht(V){return a.state().index?.types[V]?.name?.replace(/\\(?:improper|proper)\s?/g,"")||V.split("/").at(-1)||V}function xe(){let{brush:V}=a.state(),q=a.tree.recentPaths().slice(0,12);return[{label:R("dk_storeSlot"),icon:"download",run:()=>a.hotbar.storeCurrentBrush()},{label:R("dk_showInTypes"),icon:"tree",run:()=>i.showInTypes(V.path)},...q.length?[{label:R("dk_recent"),head:!0}]:[],...q.map(pe=>({label:Ht(pe),note:pe,icon:Ii(a.atlas,pe),run:()=>i.showInTypes(pe)}))]}function he(){let V=a.hotbar.pageList(),q=V.findIndex(pe=>pe.active);return[...V.map((pe,Ve)=>({label:pe.name,on:pe.active,run:()=>a.hotbar.showPage(Ve)})),{line:!0},{label:R("dk_newPage"),icon:"plus",run:()=>a.hotbar.addCustomPage()},{label:R("dk_removePage"),icon:"trash",off:V[q]?.builtin!==!1||V.length<2,run:()=>a.hotbar.removePage(q)},{label:R("dk_storeSlot"),icon:"download",run:()=>a.hotbar.storeCurrentBrush()}]}function Be(){let{index:V,canSwitchProject:q}=a.state(),pe=V&&(V.type_count??Object.keys(V.types).length);return[{label:V?V.dme||".dme":R("dk_noProject"),head:!0},...pe?[{label:R("dk_typeCount",{n:pe}),head:!0}]:[],{label:R("dk_rescan"),icon:"reset",run:i.rescan},...q?[{label:R("dk_switchProject"),icon:"folder",run:i.switchProject}]:[]]}function Gt(){return[{label:R("dk_list_search"),icon:"search",key:s("find"),run:()=>Pt(i.openSearch)},{label:R("dk_check"),icon:"warning",run:()=>Pt(i.runLint)},{label:R("dk_goTo"),icon:"target",key:s("goto"),run:()=>Pt(yt)},{label:R("dk_wholeMap"),icon:"full",key:s("fit"),run:()=>Pt(i.fit)},{label:R("dk_saveOptions"),icon:"download",run:()=>Pt(i.exportDialog)},{label:R("dk_resetLayout"),icon:"dock",key:s("reset"),run:e.resetLayout}]}function Pt(V){e.showMap(),V()}function yt(){let{doc:V,tile:q}=a.state(),pe=le(q?`${q.x}, ${q.y}, ${V.z}`:"","text");pe.setAttribute("aria-label",R("dk_goTo"));let Ve=jl(te,Rn(R("dk_go"),[pe],()=>{let[Ge,at,wt=V.z]=(pe.value.match(/\d+/g)??[]).map(Number);if(!V.contains(Ge,at)||!V.zLevels.includes(wt)){pe.select();return}Ve(),i.jump(Ge,at,wt)}));pe.focus(),pe.select()}function xt(V){if(aa=V.altKey,V.key==="Delete"&&!V.ctrlKey&&!V.metaKey&&!a.state().selection)return Qe(V);if(!o())return!1;let q=Hl(V);return q?(V.preventDefault(),V.repeat&&q.do!=="hit"&&q.do!=="level"||(q.do==="tool"?i.setTool(q.tool):q.do==="slot"?a.hotbar.selectSlot(q.index):q.do==="layers"?i.toggleLayers(Sp[q.index]):q.do==="level"?i.stepLevel(q.step):q.do==="hit"?a.search.step(q.step):q.do==="goto"?yt():q.do==="deselect"?i.deselect():q.do==="reset"?e.resetLayout():q.do==="hold"&&Lt(q.held)),!0):(V.key==="Alt"&&Oe(),!1)}function Qe(V){let q=a.inspector.selected;return!q||!a.state().tileChosen?!1:(V.preventDefault(),a.state().doc.deleteStackItem(q.x,q.y,q.index)&&(a.inspector.select(Math.max(0,q.index-1)),i.mutated()),!0)}function It(V){aa=V.altKey,r&&ds(V.code)===r?Lt(void 0):V.key==="Alt"&&Oe()}function Lt(V){r=V,r==="pick"?t.frame.dataset.mod="pick":r==="delete"?t.frame.dataset.mod="erase":delete t.frame.dataset.mod,Oe(),i.redraw()}function sr(){aa=!1,r&&Lt(void 0)}}var aa=!1;function tr(a,e,t){let i=a.querySelector("kbd");i||a.append(i=p("kbd")),i.textContent=t.length<3?t:"",gt(a,e,t)}function gt(a,e,t=""){a.title=t?`${e} (${t})`:e,a.setAttribute("aria-label",e)}function ir(a,e){a.textContent!==e&&(a.textContent=e)}var Mp=/^"((?:[^"\\]|\\.)*)"$/s,nr=a=>Mp.exec(a.trim())?.[1].replace(/\\([\s\S])/g,(e,t)=>t==='"'?t:e);function rr(a){if(a.trim()==="null")return"null";let e="",t=!1;for(let i of a.replace(/\r?\n/g,"\\n"))i==='"'&&!t&&(e+="\\"),e+=i,t=i==="\\"&&!t;return`"${e}${t?"\\":""}"`}var Ql=["dir","pixel_x","pixel_y","layer","plane","density","anchored","piping_layer"],ec=["icon","icon_state","color","alpha","opacity"],Tp=[[1,"up"],[2,"arrowDown"],[4,"arrowRight"],[8,"arrowLeft"]],tc=[[5,"NE"],[6,"SE"],[9,"NW"],[10,"SW"]],Pp=150,sa=class extends dn{constructor(t,i,n){super(t,i,n);this.desk=i;this.root.className="wb-insp-panel dk-insp",this.root.replaceChildren(this.scroller,this.foot)}desk;scroller=p("div","dk-insp-scroll");foot=p("div","dk-insp-foot");chosen;select(t){this.selectedStackIdx=t,this.chosen=this.selected,this.render()}get selected(){let t=this.tile&&this.desk.getDoc().getStack(this.tile.x,this.tile.y);return this.tile&&t?.[this.selectedStackIdx]?{...this.tile,index:this.selectedStackIdx}:void 0}async defaultsFor(t){return await Promise.all(t.map(i=>this.ensureTypeVars(i))),i=>this.getDefaultsMap(i)}render(){let t=this.root.contains(document.activeElement)?document.activeElement.dataset.var:void 0,i=this.scroller.scrollTop;this.draw(),this.scroller.scrollTop=i,t&&this.root.querySelector(`[data-var="${CSS.escape(t)}"]`)?.focus({preventScroll:!0})}refreshThumbs(){for(let t of this.scroller.querySelectorAll("canvas[data-stack-idx]")){let i=this.tile&&this.desk.getDoc().getStack(this.tile.x,this.tile.y)?.[Number(t.dataset.stackIdx)];i&&Ai(t,Qn(this.atlas,i))}}draw(){let t=this.desk.getDoc(),i=this.tile&&t.getStack(this.tile.x,this.tile.y);if(this.foot.hidden=!i?.length,!this.tile||!i?.length){this.scroller.replaceChildren(p("p","dk-empty",R("dk_selectTile")));return}this.selectedStackIdx=Math.max(0,Math.min(this.selectedStackIdx,i.length-1));let n=i[this.selectedStackIdx],r=this.typeVarsCache.get(n.path);r||this.ensureTypeVars(n.path).then(()=>{!this.signal.aborted&&this.typeVarsCache.has(n.path)&&this.render()});let o=r??Zr(n.path,this.desk.getIndex()?.types[n.path]),s={...this.tile,index:this.selectedStackIdx,prefab:n,schema:new Map(o.map(l=>[l.name,l])),changed:new Map(n.vars.map(l=>[l.key,l.value]))},c=p("div","dk-groups");this.scroller.replaceChildren(this.head(s),this.tileSection(s,i),this.finder(s,()=>this.drawGroups(c,s)),c),this.drawGroups(c,s),this.foot.replaceChildren(...this.addVariable(s))}head({x:t,y:i,index:n,prefab:r}){let o=p("button","dk-btn",Ue("pick",14),p("span","",R("dk_useAsBrush")));o.type="button",o.onclick=()=>this.desk.onPickPrefab(r);let s=Ne("star",R("dk_star"),()=>{this.desk.onStar(r.path),this.render()});s.setAttribute("aria-pressed",String(this.desk.isStarred(r.path))),s.classList.add("dk-star");let c=Ne("more",R("dk_more"));ri(c,()=>Yt(c,this.desk.objectMenu(t,i,n),{end:!0,width:262,search:R("dk_search")}));let l=p("div","dk-path",r.path);return l.title=r.path,p("header","dk-insp-head",this.thumb(r,n),p("div","dk-insp-title",p("b","dk-cut",this.typeName(r)),p("div","dk-row",o,p("span","dk-gap"),s,c)),l)}typeName(t){let i=t.vars.find(r=>r.key==="name")?.value;return(i&&nr(i)||this.desk.getIndex()?.types[t.path]?.name||t.path.split("/").at(-1)||t.path).replace(/\\(?:improper|proper|the|The)\s?/g,"")}thumb(t,i){let n=Ii(this.atlas,t);return n.dataset.stackIdx=String(i),n}tileSection({x:t,y:i},n){let r=this.desk.getDoc(),o=Ne("plus",R("dk_addToTile"));ri(o,()=>Yt(o,[{label:R("dk_addBrush"),icon:"pick",note:this.typeName(this.desk.getActiveBrush()),run:()=>this.add(t,i,this.desk.getActiveBrush())},{label:R("dk_addPath"),icon:"tree",run:()=>this.askPath(t,i)}],{end:!0,width:280}));let s=Ne("more",R("dk_more"));ri(s,()=>Yt(s,this.desk.tileMenu(t,i),{end:!0,width:280}));let c=p("div","dk-list"),l=n.map((v,x)=>x).filter(v=>n[v].kind!=="turf"&&n[v].kind!=="area").reverse(),d=["turf","area"].flatMap(v=>n.map((x,k)=>k).filter(x=>n[x].kind===v));for(let v of[...l,...d])c.append(this.stackRow(t,i,n,v));let h=r.diffTiles.has(r.tileIndex(t,i)),f=[R("dk_objects",{n:n.length}),h&&R("dk_changedTile")].filter(Boolean).join(", ");return this.section("tile",R("dk_tile",{x:t,y:i}),f,()=>[c],[o,s])}stackRow(t,i,n,r){let o=this.desk.getDoc(),s=n[r],c=this.desk.getIndex()?.types[s.path],l=s.kind==="turf"||s.kind==="area",d=p("button","dk-li-name",this.thumb(s,r),p("span","dk-cut",this.typeName(s)));d.type="button",d.title=s.path,d.onclick=()=>this.select(r);let h=p("div","dk-li"+(r===this.selectedStackIdx?" on":""),d);h.oncontextmenu=v=>{v.preventDefault(),this.select(r),Yt({x:v.clientX,y:v.clientY},this.desk.objectMenu(t,i,r),{width:262,search:R("dk_search")})};let f=(v,x)=>{let k=p("span","dk-sign",Ue(v,13));k.title=x,h.append(k)};if(mt(s,this.desk.getFilter(),c)||f("hidden",R("dk_hidden")),dt(s,this.desk.getFilter(),c)&&f("lock",R("dk_locked")),r===this.selectedStackIdx){let v=Ne("duplicate",R("dk_duplicate"),()=>this.change(o.duplicateStackItem(t,i,r),r+1)),x=Ne("trash",R("dk_delete"),()=>this.change(o.deleteStackItem(t,i,r),r-1));v.disabled=l,x.disabled=l&&n.filter(k=>k.kind===s.kind).length<2,h.append(Ne("pick",R("dk_useAsBrush"),()=>this.desk.onPickPrefab(s)),v,x)}else l&&h.append(p("span","dk-note",s.kind));return l||this.allowOrder(h,t,i,r),h}allowOrder(t,i,n,r){let o="application/x-dmrun-stack";t.draggable=!0,t.ondragstart=s=>s.dataTransfer?.setData(o,String(r)),t.ondragover=s=>{s.dataTransfer?.types.includes(o)&&(s.preventDefault(),t.classList.add("dk-drop"))},t.ondragleave=()=>t.classList.remove("dk-drop"),t.ondrop=s=>{s.preventDefault(),t.classList.remove("dk-drop");let c=Number(s.dataTransfer?.getData(o)||NaN);Number.isInteger(c)&&this.change(this.desk.getDoc().reorderStack(i,n,c,r),r)}}add(t,i,n){let r=this.desk.getDoc(),o=r.addStackItem(t,i,n);this.change(o,(r.getStack(t,i)??[]).map(s=>s.path).lastIndexOf(n.path))}askPath(t,i){let n=le("","text"),r=p("form","dk-add-path",n,p("button","dk-btn",R("dk_add")));n.placeholder="/obj/structure/table",n.spellcheck=!1,r.onsubmit=o=>{o.preventDefault();let s=n.value.trim();/^\/(?:obj|mob|turf|area)(?:\/\w+)+$/.test(s)?this.add(t,i,$(s)):n.focus()},this.scroller.querySelector(".dk-list")?.after(r),n.focus()}change(t,i){t&&(this.select(Math.max(0,i)),this.desk.onMutated())}finder(t,i){let n=le(this.varFilter,"search");return n.placeholder=R("dk_findVariables",{n:new Set([...t.schema.keys(),...t.changed.keys()]).size}),n.setAttribute("aria-label",n.placeholder),n.dataset.var=" find",n.oninput=()=>{this.varFilter=n.value,i()},p("div","dk-insp-find",p("label","dk-in",Ue("search",14),n))}drawGroups(t,i){let{schema:n,changed:r,x:o,y:s,index:c}=i,l=[...new Set([...r.keys(),...n.keys()])],d=g=>g.map(T=>this.variable(T,i)),h=this.varFilter.trim().toLowerCase();if(h){let g=l.filter(L=>`${L} ${r.get(L)??n.get(L)?.default}`.toLowerCase().includes(h)).sort((L,y)=>Number(y.includes(h))-Number(L.includes(h))),T=p("div","dk-sec",...d(g.slice(0,Pp)));g.length||T.append(p("p","dk-empty",R("dk_nothingFound"))),t.replaceChildren(T);return}let f=[];if(r.size){let g=Ne("reset",R("dk_resetAll"),()=>{let T=this.desk.getDoc();T.beginBatch("reset");for(let L of r.keys())T.mutateVar(o,s,c,L,null);T.commitBatch(),this.desk.onMutated()});f.push(this.section("changed",R("dk_changed"),String(r.size),()=>d([...r.keys()]),[g]))}let v=g=>g.filter(T=>n.has(T));f.push(this.section("placement",R("dk_placement"),"",()=>this.placement(v(Ql),i)),this.section("appearance",R("dk_appearance"),"",()=>d(v(ec))));let x=new Set([...Ql,...ec]),k=new Map;for(let g of n.values()){if(x.has(g.name))continue;let T=g.declared_on||i.prefab.path;k.set(T,[...k.get(T)??[],g.name])}let P=[...k].sort(([g],[T])=>T.split("/").length-g.split("/").length||g.localeCompare(T));for(let[g,T]of P)f.push(this.section(`type:${g}`,g,String(T.length),()=>d(T.sort()),[],!1));t.replaceChildren(...f)}section(t,i,n,r,o=[],s=!0){let c=p("button","dk-sec-head",p("b","dk-cut",i),n?p("span","dk-count",n):null);c.type="button",c.title=i;let l=p("section","dk-sec",p("header","",c,...o)),d=h=>{for(c.setAttribute("aria-expanded",String(h)),c.querySelector("svg")?.remove(),c.prepend(Ue(h?"down":"right",12));l.children.length>1;)l.lastChild.remove();h&&l.append(...r())};return c.onclick=()=>{let h=c.getAttribute("aria-expanded")!=="true";this.desk.onSection(t,h),d(h)},d(this.desk.sections()[t]??s),l}placement(t,i){let n=t.includes("pixel_x")&&t.includes("pixel_y");return t.flatMap(r=>{if(!n||!r.startsWith("pixel_"))return[this.variable(r,i)];if(r==="pixel_y")return[];let o=p("div","dk-two",this.plain("pixel_x",i,"X","x"),this.plain("pixel_y",i,"Y","y"));return[this.line("pixel_x, pixel_y",o,i.changed.has("pixel_x")||i.changed.has("pixel_y"))]})}variable(t,i){let{schema:n,changed:r}=i,o=n.get(t),s=r.has(t),c=s?Ne("reset",R("dk_reset"),()=>this.set(i,t,null),13):void 0,l=this.value(t,i),d=nr(l);if(d!==void 0&&d.length>34&&t!=="icon_state"){let f=p("textarea","");f.value=d,f.rows=Math.min(6,Math.ceil(d.length/36)),f.spellcheck=!1,f.dataset.var=t,f.onchange=()=>this.set(i,t,rr(f.value));let v=p("span","dk-var-name",t),x=p("div","dk-long"+(s?" ch":""),v,c??null,f);return o&&(v.title=`${t}, ${o.declared_on}`),x}let h=this.line(t,this.control(t,l,i),s,o?.declared_on);return c&&h.append(c),h}line(t,i,n,r){let o=p("span","dk-var-name dk-cut",t);return o.title=r?`${t}, ${r}`:t,p("div","dk-fl"+(n?" ch":""),o,i)}control(t,i,n){let r=n.schema.get(t)?.val_type;return t==="dir"||r==="dir"?this.direction(t,i,n):r==="bool"&&/^(?:0|1|true|false)$/i.test(i.trim())?this.checkbox(t,i,n):t==="color"||r==="color"?this.color(t,i,n):t==="icon"?this.iconFile(t,i,n):t==="icon_state"?this.iconState(t,n):t==="piping_layer"?this.pipeLayer(t,i,n):nr(i)!==void 0||r==="text"&&i.trim()==="null"?this.plain(t,n,"T","text"):/^-?[\d.]+(?:e[+-]?\d+)?$/i.test(i.trim())||r==="number"?this.plain(t,n,"f","num"):r==="path"||/^\/\w/.test(i)?this.plain(t,n,"/","path"):r==="list"||/^list\(/.test(i)?this.plain(t,n,"[ ]","list"):this.plain(t,n,"","")}plain(t,i,n,r){let o=this.value(t,i),s=nr(o),c=s!==void 0||r==="text",l=le(s??(r==="text"?"":o),"text");return l.spellcheck=!1,l.dataset.var=t,l.title=o,r==="text"&&s===void 0&&(l.placeholder="null"),l.onchange=()=>{let d=l.value.trim();c?this.set(i,t,d||s!==void 0?rr(l.value):null):this.set(i,t,d||null)},p("label","dk-in dk-val",n?p("span",`dk-chip t-${r}`,n):null,l)}direction(t,i,n){let r=Number(i),o=p("div","dk-tray full");for(let[l,d]of Tp){let h=Ne(d,`${t} ${l}`,()=>this.set(n,t,String(l)));h.setAttribute("aria-pressed",String(r===l)),o.append(h)}let s=Ne("more",R("dk_otherDirs")),c=tc.find(([l])=>l===r);return c&&s.replaceChildren(c[1]),s.setAttribute("aria-pressed",String(!!c)),ri(s,()=>Yt(s,tc.map(([l,d])=>({label:`${d}, ${l}`,on:l===r,run:()=>this.set(n,t,String(l))})),{end:!0,width:120})),o.append(s),o}checkbox(t,i,n){let r=le("","checkbox");return r.checked=/^(?:1|true)$/i.test(i.trim()),r.className="dk-check",r.dataset.var=t,r.setAttribute("aria-label",t),r.onchange=()=>this.set(n,t,r.checked?"1":"0"),r}color(t,i,n){let r=le(Ua(i),"color");r.className="dk-swatch",r.setAttribute("aria-label",t),r.onchange=()=>this.set(n,t,`"${r.value}"`);let o=this.plain(t,n,"","text");return o.prepend(r),o}pipeLayer(t,i,n){let r=p("div","dk-tray full");for(let o of["1","2","3","4","5"]){let s=p("button","",o);s.type="button",s.setAttribute("aria-pressed",String(i.trim()===o)),s.onclick=()=>this.set(n,t,o),r.append(s)}return r}iconFile(t,i,n){let r=/^'(.*)'$/.exec(i.trim())?.[1],o=le(r??i,"text");o.spellcheck=!1,o.dataset.var=t,o.title=i,o.onchange=()=>{let c=o.value.trim().replace(/^'|'$/g,"");this.set(n,t,c?c==="null"?c:`'${c}'`:null)};let s=Ne("external",R("dk_openIcon"),()=>r&&this.desk.onOpenIcon(r),13);return s.disabled=!r,p("span","dk-in dk-val",p("span","dk-chip t-path",Ue("image",12)),o,s)}iconState(t,i){let n=/^'(.*)'$/.exec(this.value("icon",i).trim())?.[1]??this.desk.getIndex()?.types[i.prefab.path]?.icon,r=this.plain(t,i,"","text");r.prepend(this.thumb(i.prefab,i.index));let o=n?this.atlas.getSheetStates(n):void 0,s=Ne("down",R("dk_chooseState"),void 0,12);return s.disabled=!n,ri(s,()=>Yt(r,c=>{let l=c.toLowerCase();return(n&&this.atlas.getSheetStates(n)||o||[]).filter(h=>h.toLowerCase().includes(l)).slice(0,80).map(h=>({label:h||'""',icon:Ii(this.atlas,st(i.prefab,"icon_state",rr(h))),run:()=>this.set(i,t,rr(h))}))},{search:R("dk_search"),width:260,end:!0,empty:R("dk_nothingFound")})),r.append(s),r}addVariable(t){let i=le("","text"),n=le("","text");i.placeholder=R("dk_variable"),n.placeholder=R("dk_value"),i.spellcheck=n.spellcheck=!1;let r=()=>{let o=i.value.trim();if(!/^[A-Za-z_]\w*$/.test(o)){i.focus();return}this.set(t,o,n.value.trim()||"null"),j(`${o} = ${n.value.trim()||"null"}`)};for(let o of[i,n])o.setAttribute("aria-label",o.placeholder),o.onkeydown=s=>{s.key==="Enter"&&r()};return[p("label","dk-in",i),p("label","dk-in",n),Ne("plus",R("dk_addVariable"),r)]}value(t,{schema:i,changed:n}){return n.get(t)??i.get(t)?.default??""}set({x:t,y:i,index:n},r,o){this.desk.getDoc().mutateVar(t,i,n,r,o)&&this.desk.onMutated()}};var ic=`/* DMRun World Studio 2.0 — 3-Pane SS13 Map Editor Workbench */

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
`;document.head.append(p("style","",ic));var gs="dmrun.world2.prefabs.local",Cp="dmrun.world2.minimap.pos.v1",_p="dmrun.world2.hotbar.pos.v1",Ep={1:"↑",2:"↓",4:"→",8:"←",5:"↗",6:"↘",9:"↖",10:"↙"},nc={brush:"M19 3c2-1 3 0 2 2L11 16l-4-4z M7 12c-4 0-3 6-5 8 3 0 8 1 9-4",line:"M5 17 17 5 M3 17h4v4H3z M17 3h4v4h-4z",connect:"M4 6h7v6h2v6h7 M4 6m-2 0a2 2 0 1 0 4 0a2 2 0 1 0-4 0 M20 18m-2 0a2 2 0 1 0 4 0a2 2 0 1 0-4 0 M11 12h4",rect:"M3 5h18v14H3z",rect_outline:"M4 5h16v14H4z M8 9h8v6H8z",fill:"m3 12 9-9 9 9-9 9z M6 2l7 7 M6 14h12 M21 16v5",erase:"m3 14 11-11 7 7-11 11H8z M8 9l7 7 M9 21h12",select:"M3 6V3h3M10 3h4M18 3h3v3M3 10v4M21 10v4M3 18v3h3M10 21h4M18 21h3v-3",paste:"M9 9h12v12H9z M15 6V3H3v12h3",moveObject:"M3 12h9v9H3z M13 11l8-8 M15 3h6v6",inspect:"M19 11a8 8 0 1 0-16 0 8 8 0 0 0 16 0ZM17 17l5 5M8 11h6M11 8v6",pan:"M12 2v20M2 12h20M9 5l3-3 3 3M19 9l3 3-3 3M9 19l3 3 3-3M5 9l-3 3 3 3",undo:"m8 4-6 6 6 6 M3 10h12a6 6 0 0 1 6 6v3",redo:"m16 4 6 6-6 6 M21 10H9a6 6 0 0 0-6 6v3",rotate:"M3 4v6h6 M3 10a9 9 0 1 1 3 9",mirrorH:"M12 3v18 M4 8l5 4-5 4z M20 8l-5 4 5 4z",mirrorV:"M3 12h18 M8 4l4 5 4-5z M8 20l4-5 4 5z",grid:"M3 3h18v18H3z M9 3v18M15 3v18M3 9h18M3 15h18",layers:"M12 3 2 8l10 5 10-5-10-5z M2 13l10 5 10-5 M2 18l10 5 10-5",search:"M11 19a8 8 0 1 0 0-16 8 8 0 0 0 0 16z M21 21l-4.3-4.3",lint:"M12 2 2 20h20L12 2z M12 9v5 M12 17h.01",fit:"M9 3H3v6 M15 3h6v6 M9 21H3v-6 M15 21h6v-6",expand:"M3 9V3h6M15 3h6v6M3 15v6h6M15 21h6v-6",open:"M3 19V5h7l3 3h7v3M3 19l3-8h16l-3 8z",folder:"M3 7a2 2 0 0 1 2-2h5l2 2h7a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z",new:"M4 12h16M12 4v16",save:"M5 3h11l5 5v13H3V3h2z M7 3v6h9V3 M7 21v-7h10v7",export:"M12 3v12 M7 10l5 5 5-5 M4 17v4h16v-4",play:"M6 4v16l14-8z",panelLeft:"M3 4h18v16H3z M9 4v16",panelRight:"M3 4h18v16H3z M15 4v16",smart:"M13 2 3 14h7l-1 8 10-12h-7l1-8z",areaTint:"M12 3a9 9 0 1 0 9 9c0-1.5-1-2.5-2.5-2.5H16a2 2 0 0 1 0-4h2"};function Fe(a,e=16){let t=nn.services.svg;return t("svg",{viewBox:"0 0 24 24",width:String(e),height:String(e),stroke:"currentColor","stroke-width":"1.75","stroke-linecap":"round","stroke-linejoin":"round",fill:a==="play"?"currentColor":"none","aria-hidden":"true"},t("path",{d:nc[a]??nc.new}))}function ca(a,e){let t=typeof e=="string"?new Blob([e],{type:"application/octet-stream"}):e,i=URL.createObjectURL(t),n=p("a");n.download=a,n.href=i,document.body.append(n),n.click(),n.remove(),setTimeout(()=>URL.revokeObjectURL(i),6e4)}var Ap=new Intl.Collator(void 0,{numeric:!0,sensitivity:"base"}).compare;function ar(a){if(a.path)return a.path.split(/[\\/]/).at(-1)?.replace(/\.dmm$/i,"")??"map";if(a.displayTitle){let e=a.displayTitle.replace(/[^\w.-]+/g,"_").replace(/^_+|_+$/g,"");if(e)return e}return"untitled"}function sc(a){let e=a.toDraftSnapshot();ca(`${ar(a)}.draft.json`,JSON.stringify(e,null,2))}function oc(a){a.doc?sc(a.doc):ca(`${fi(a).replace(/\.dmm$/i,"")||"map"}.draft.json`,ce.drafts.raw(a.id)??"")}function rc(a,e){let t=[];for(let n=1;n<=a.height&&t.length<500;n++)for(let r=1;r<=a.width&&t.length<500;r++){let o=a.getStack(r,n);if(!o||o.length===0)continue;let s=0,c=0;for(let l of o)l.kind==="turf"&&s++,l.kind==="area"&&c++,e&&!e.types[l.path]&&l.path!=="/turf"&&l.path!=="/area"&&t.push({code:"unknown_type",severity:"warning",message:`Type not found in .dme index: ${l.path}`,x:r,y:n,z:a.z,path:l.path});s===0?t.push({code:"missing_turf",severity:"error",message:"Tile is missing a /turf",x:r,y:n,z:a.z}):s>1&&t.push({code:"duplicate_turf",severity:"warning",message:`Tile has ${s} /turf atoms`,x:r,y:n,z:a.z}),c===0?t.push({code:"missing_area",severity:"error",message:"Tile is missing an /area",x:r,y:n,z:a.z}):c>1&&t.push({code:"duplicate_area",severity:"warning",message:`Tile has ${c} /area atoms`,x:r,y:n,z:a.z})}return t}var ce=new na(new ea(Al())),Di,oa=!1;Y.worldDraft={confirmSwitch:()=>!ce.unsaved.length||Pi(b("discard"),{danger:!0}),forget:()=>{ce.forget(),delete document.documentElement.dataset.worldDirty},recovery:()=>{let{unsaved:a}=ce,e=a.map(t=>Nt(a.length>1?`${b("exportDraft")}: ${fi(t)||b("untitled")}`:b("exportDraft"),()=>oc(t)));return e.length>1?p("div","stack",...e):e[0]}};window.addEventListener("beforeunload",a=>{if(Y.desk)for(let e of ce.list)ce.keep(e);ce.unsaved.length&&(a.preventDefault(),a.returnValue=!0)});function Ip(a){if(!(a instanceof HTMLElement))return!1;let e=a.tagName;return e==="INPUT"||e==="TEXTAREA"||e==="SELECT"||a.isContentEditable}var vs=!1;async function la(a,e){if(Y.demo)return null;if(vs)return{cancelled:!0};vs=!0;try{let t=await Y.request("system/pick-path",{method:"POST",body:a,signal:e});return!t||typeof t!="object"?null:{path:t.path,relative_path:t.relative_path??null,in_workspace:!!t.in_workspace,cancelled:!!t.cancelled}}catch(t){let i=t.status;if(i===403||i===404||i===501)return null;throw t}finally{vs=!1}}function lc(a,e,t){let i=!!ce.active?.doc,n=Y.desk&&ce.recover(),r=i||!n?void 0:n;i||(ce.active=r?void 0:ce.add(ht.createStarterStation(),!0));let o=ce.active??ce.spare(ht.createStarterStation()),s=o.doc,c=Di,l=Po(),d="brush",h=!0,f=!1,v=s.zLevels.length>1,x=!0,k=!1,P="replace",g=$("/turf/closed/wall"),T=null,L=null,y=null,w=null,_=!1,M=null,C=!1,E=!1,N=!1,B=!1,O=Y.desk,Z;O?.keys==="strongdmm"&&(h=!1);let re=!1,ae=!1,ee="types",ye="inspector",Ce=!1,ue=[],oe=[],te=!1,X=!1,K=!1,se=!1,_e=()=>!!document.documentElement.lang?.toLowerCase().startsWith("zh"),ze=qr(c),De="cable",Xe={cable:0,pipe:0,disposal:0},vt=ze.pipe[0]?.pipingLayer??2;function Vt(){let u=ze[De],m=Math.max(0,Math.min(u.length-1,Xe[De]??0)),S=u[m]??u[0];return{...S,pipingLayer:De==="pipe"?vt:S.pipingLayer}}let W=i&&o.camera?{...o.camera}:{x:s.width/2+.5,y:s.height/2+.5,zoom:32},At=0,ot=0,Ee=p("canvas","wb-canvas wb-map");Ee.tabIndex=0,Ee.setAttribute("role","application");let Se=()=>Ee.focus({preventScroll:!0}),U=(u=!1)=>{At||e.aborted||(At=requestAnimationFrame(()=>{At=0,!e.aborted&&Cc()}))},rt=new Er(()=>U());c&&rt.setIndex(c);let A=new jr(Ee,rt),ne=()=>{o.touched=!0,clearTimeout(ot),ot=window.setTimeout(()=>{ce.keep(o),kt()},1200)},ie=new Fr(rt,{onSelect:u=>{T=null,g=$(u),d==="inspect"||d==="pan"||d==="paste"||d==="select"||d==="connect"?tt("brush"):Ae(),Se()},onPinToHotbar:u=>{je.pinPath(u)}},e,O&&{rowHeight:26,thumb:Ai,mark:u=>Ue({open:"down",closed:"right",star:"star",pin:"plus",favorites:"star",recent:"clock"}[u],13),placeholder:u=>R("dk_searchTypes",{n:u})}),ve={getDoc:()=>s,getFilter:()=>l,getIndex:()=>c,getActiveBrush:()=>me(g),onMutated:()=>{He()},onPickPrefab:u=>{T=null,g=me(u),ie.revealPath(u.path),tt("brush"),Ae(),Se()},onCopyTileStamp:(u,m)=>{let S=_t(s.getStack(u,m));S&&(T=S,tt("brush"),j(`${b("stamp")} (${u}, ${m})`),Ae(),Se())}},ge=O&&new sa(rt,{...ve,sections:()=>O.layout.sections,onSection:(u,m)=>O.saveLayout({sections:{...O.layout.sections,[u]:m}}),isStarred:u=>ie.isFavorite(u),onStar:u=>ie.toggleFavorite(u),onOpenIcon:O.openSprite,objectMenu:(u,m,S)=>ra(jt,u,m,S),tileMenu:(u,m)=>ql(jt,u,m)},e),de=ge??new dn(rt,ve,e),je=new Ur(rt,{getIndex:()=>c,captureCurrent:()=>{if(T)return{kind:"stamp",stack:_t(T)??[],label:`${b("stamp")}(${T.length})`};let u=g.path.slice(g.path.lastIndexOf("/")+1)||g.path;return{kind:"prefab",prefab:me(g),label:u.length>10?u.slice(0,9)+"…":u}},onActivateSlot:u=>{u.kind==="prefab"?(T=null,g=me(u.prefab),ie.setActivePath(g.path,!0)):T=_t(u.stack),d==="inspect"||d==="pan"||d==="erase"||d==="paste"||d==="connect"?tt("brush"):Ae(),Se()}},e,O&&{thumb:Ai}),Oe=new Yr({getDoc:()=>s,onJumpTo:(u,m,S)=>{vr(u,m,S)},onHighlightsChanged:()=>{U(!0),Z?.hits()},onMutated:()=>He(),onVisibility:u=>{u&&O?.layout.list!=="search"?O?.showList("search"):!u&&O?.layout.list==="search"&&O.showList(null)}},e);function Je(){let u=Ee.getBoundingClientRect(),m=u.width||640,S=u.height||480,I=m/Math.max(4,W.zoom)*.5,D=S/Math.max(4,W.zoom)*.5;return{minX:Math.max(1,Math.floor(W.x-I)),maxX:Math.min(s.width,Math.ceil(W.x+I)),minY:Math.max(1,Math.floor(W.y-D)),maxY:Math.min(s.height,Math.ceil(W.y+D))}}function Ht(){if(_&&w){let u=Je();if(w.x>=u.minX&&w.x<=u.maxX&&w.y>=u.minY&&w.y<=u.maxY)return{x:Math.max(1,Math.min(s.width,Math.round(w.x))),y:Math.max(1,Math.min(s.height,Math.round(w.y))),z:s.z}}return{x:Math.max(1,Math.min(s.width,Math.round(W.x))),y:Math.max(1,Math.min(s.height,Math.round(W.y))),z:s.z}}function xe(){if(y)return{x:Math.max(1,Math.min(s.width,y.x)),y:Math.max(1,Math.min(s.height,y.y)),z:s.z,width:Math.max(1,Math.min(64,y.width)),height:Math.max(1,Math.min(64,y.height))};let{minX:u,maxX:m,minY:S,maxY:I}=Je();if(m-u+1>64){let D=Math.max(1,Math.min(s.width,Math.round(W.x)));u=Math.max(1,Math.min(s.width-63,D-32)),m=Math.min(s.width,u+63)}if(I-S+1>64){let D=Math.max(1,Math.min(s.height,Math.round(W.y)));S=Math.max(1,Math.min(s.height-63,D-32)),I=Math.min(s.height,S+63)}return{x:u,y:S,z:s.z,width:Math.max(1,Math.min(64,m-u+1)),height:Math.max(1,Math.min(64,I-S+1))}}let he=new Kr({getDoc:()=>s,getIndex:()=>c,getActiveBrush:()=>me(g),getSelectedTile:()=>w?{...w}:null,isSelectedTileExplicit:()=>_,getControlTargetTile:()=>Ht(),getSelectionRect:()=>y?{...y}:null,getViewportCaptureBounds:()=>xe(),onDocMutated:()=>He(),onStateChanged:()=>{Ae(),U(!0)},onRequestVvFocus:()=>{Z&&Z.showInspector("live"),ae&&(ae=!1,Be.classList.remove("wb2-right-collapsed"),et.setAttribute("aria-pressed","true")),ua("live_vv")},onJumpToTile:(u,m,S)=>{vr(u,m,S)},onOpenWorkspaceMap:async u=>{await Zt()&&(e.aborted||(await wi(u,1),ft()))},onAdoptVirtualDoc:async u=>{await Zt()&&(e.aborted||(ki(u),ft()))},isWorkspaceReadonly:()=>se},e),Be=p("section","wb wb2"),Gt=p("strong","wb-title"),Pt=p("span","wb2-chip mono"),yt=$t([["1","Z1"]],"1");yt.className="wb2-z-select mono",yt.setAttribute("aria-label","Z-Level"),yt.onchange=()=>{let u=Number(yt.value);Number.isFinite(u)&&gr(u)};let xt=p("button","wb2-chip-btn",Fe("layers",14),p("span","",b("multiZPreview")));xt.type="button",xt.dataset.action="multiZPreview",xt.title=b("multiZPreviewTip"),xt.hidden=s.zLevels.length<=1,xt.onclick=()=>{v=!v,v&&br(),Ae(),U(!1),Se()};let Qe=p("button","wb2-dme-badge mono",b("dmeIndexing"));Qe.type="button",Qe.title=b("reindexDme"),Qe.onclick=()=>{zi(!0)};let It=p("span","wb2-ro-badge mono");It.hidden=!0;let Lt=p("button","wb2-icon-btn",Fe("folder",15));Lt.type="button",Lt.dataset.action="switchWorkspace",Lt.title=b("switchWorkspace"),Lt.setAttribute("aria-label",b("switchWorkspace")),Lt.hidden=!!Y.demo,Lt.onclick=()=>{mr()};let sr=p("span","",b("saveMap")),V=p("button","wb2-cmd primary",Fe("save",15),sr);V.type="button",V.dataset.action="save",V.title=`${b("saveMap")} (Ctrl+S)`,V.onclick=()=>{xa()};let q=p("button","wb2-cmd",Fe("open",15),p("span","",b("openMap")));q.type="button",q.dataset.action="openMap",q.title=`${b("openMap")} (Ctrl+O)`,q.onclick=()=>wa();let pe=p("button","wb2-cmd",Fe("new",15),p("span","",b("new")));pe.type="button",pe.dataset.action="newMap",pe.onclick=()=>Ds();let Ve=p("button","wb2-cmd",Fe("export",15),p("span","",b("exportDmm")));Ve.type="button",Ve.dataset.action="export",Ve.onclick=()=>yr();let Ge=p("button","wb2-cmd wb2-live-btn",Fe("play",14),p("span","",b("liveMode")));Ge.type="button",Ge.dataset.action="live",Ge.onclick=()=>xc();let at=p("button","wb2-icon-btn",Fe("expand",16));at.type="button",at.dataset.action="expand",at.title=b("expand"),at.onclick=()=>{Be.classList.toggle("wb-focus"),at.setAttribute("aria-pressed",String(Be.classList.contains("wb-focus"))),U(!1),Se()};let wt=p("button","wb2-icon-btn",Fe("panelLeft",16));wt.type="button",wt.title=b("toggleLeft"),wt.onclick=()=>{re=!re,Be.classList.toggle("wb2-left-collapsed",re),wt.setAttribute("aria-pressed",String(!re)),U(!1)};let et=p("button","wb2-icon-btn",Fe("panelRight",16));et.type="button",et.title=b("toggleRight"),et.onclick=()=>{ae=!ae,Be.classList.toggle("wb2-right-collapsed",ae),et.setAttribute("aria-pressed",String(!ae)),U(!1)};let qt=p("header","wb2-topbar",p("div","wb2-top-left",wt,Gt,Pt,yt,xt,Qe,It,Lt),p("div","wb2-top-right",q,pe,V,Ve,Ge,at,et)),lt=[{id:"brush",icon:"brush",labelKey:"brush",key:"B"},{id:"line",icon:"line",labelKey:"line",key:"L"},{id:"connect",icon:"connect",labelKey:"connectTool",key:"C"},{id:"rect",icon:"rect",labelKey:"rect",key:"R"},{id:"rect_outline",icon:"rect_outline",labelKey:"rectOutline",key:""},{id:"fill",icon:"fill",labelKey:"fill",key:"F"},{id:"erase",icon:"erase",labelKey:"erase",key:"E"},{id:"select",icon:"select",labelKey:"selectBox",key:"S"},{id:"paste",icon:"paste",labelKey:"pasteSlot",key:"V"},...O?[{id:"move",icon:"moveObject",labelKey:"dk_tool_move",key:"M"}]:[],{id:"inspect",icon:"inspect",labelKey:"inspect",key:"I"},{id:"pan",icon:"pan",labelKey:"pan",key:"Space"}],Ct=new Map,hn=p("div","wb2-tgroup");for(let u of lt){let m=p("button","wb2-tool-btn",Fe(u.icon,15));m.type="button",m.dataset.tool=u.id,m.title=`${b(u.labelKey)}${u.key?` (${u.key})`:""}`,m.setAttribute("aria-label",b(u.labelKey)),m.onclick=()=>{if(u.id==="paste"&&!L){j(b("blockHint"));return}tt(u.id),Se()},Ct.set(u.id,m),hn.append(m)}let Kt=p("button","wb2-tool-btn",Fe("undo",15));Kt.type="button",Kt.dataset.action="undo",Kt.title=`${b("undo")} (Ctrl+Z)`,Kt.onclick=()=>{s.undo()&&He(),Se()};let mi=p("button","wb2-tool-btn",Fe("redo",15));mi.type="button",mi.dataset.action="redo",mi.title=`${b("redo")} (Ctrl+Y)`,mi.onclick=()=>{s.redo()&&He(),Se()};let Wi=p("button","wb2-tool-btn",Fe("rotate",15));Wi.type="button",Wi.title=`${b("rotate")} (Q / R)`,Wi.onclick=()=>{ka(),Se()};let Ui=p("button","wb2-tool-btn",Fe("mirrorH",15));Ui.type="button",Ui.title=`${b("mirrorH")} (H)`,Ui.onclick=()=>{wr("h"),Se()};let Xi=p("button","wb2-tool-btn",Fe("mirrorV",15));Xi.type="button",Xi.title=`${b("mirrorV")} (J)`,Xi.onclick=()=>{wr("v"),Se()};let Ri=p("button","wb2-chip-btn",b("pasteModeReplace"));Ri.type="button",Ri.hidden=!0,Ri.onclick=()=>{P=P==="replace"?"overlay":"replace",Ae()};let bi=p("button","wb2-chip-btn",Fe("smart",14),p("span","",b("smartReplace")));bi.type="button",bi.title=b("smartReplaceTip"),bi.onclick=()=>{h=!h,Ae(),Se()};let gi=p("button","wb2-chip-btn",Fe("grid",14),p("span","",b("grid")));gi.type="button",gi.title=`${b("grid")} (G)`,gi.onclick=()=>{f=!f,Ae(),U(!1),Se()};let Yi=p("button","wb2-chip-btn",Fe("areaTint",14),p("span","",b("areaTint")));Yi.type="button",Yi.onclick=()=>{l.areaTint=!l.areaTint,l.areaLabels=l.areaTint,Ae(),Pn(),U(!1),Se()};let Dt=p("div","wb2-layer-popover");Dt.hidden=!0;let Jt=p("button","wb2-chip-btn",Fe("layers",14),p("span","",b("layerFilter")));Jt.type="button",Jt.onclick=u=>{u.stopPropagation(),Dt.hidden=!Dt.hidden,Jt.setAttribute("aria-pressed",String(!Dt.hidden)),Dt.hidden||Pn()};let Gi=p("button","wb2-chip-btn",Fe("search",14),p("span","",b("globalSearch")));Gi.type="button",Gi.title=`${b("globalSearch")} (Ctrl+F)`,Gi.onclick=()=>{Oe.toggle(g.path)};let fn=p("button","wb2-chip-btn",Fe("lint",14),p("span","",b("lintMap")));fn.type="button",fn.dataset.action="lint",fn.onclick=()=>{ma()};let qi=p("button","wb2-tool-btn",Fe("fit",15));qi.type="button",qi.dataset.action="fit",qi.title=`${b("fit")} (0)`,qi.onclick=()=>{ft(),Se()};let cc=p("div","wb2-toolbar",hn,p("span","wb2-sep"),p("div","wb2-tgroup",Kt,mi),p("span","wb2-sep"),p("div","wb2-tgroup",Wi,Ui,Xi,Ri),p("span","wb2-sep"),p("div","wb2-tgroup",bi,gi,Yi,Jt,Gi,fn,qi)),mn=p("div","wb2-connect-bar");mn.hidden=!0;function vi(){let u=[{id:"cable",labelKey:"connectKindCable"},{id:"pipe",labelKey:"connectKindPipe"},{id:"disposal",labelKey:"connectKindDisposal"}],m=p("div","wb2-connect-kinds");for(let Q of u){let J=p("button","wb2-connect-kind",b(Q.labelKey));J.type="button",J.setAttribute("aria-pressed",String(De===Q.id)),J.onclick=()=>{De=Q.id,vi(),kt(),U(!1),Se()},m.append(J)}let S=ze[De],I=Math.max(0,Math.min(S.length-1,Xe[De]??0));Xe[De]=I;let D=p("select","wb2-connect-preset mono");D.setAttribute("aria-label",b("connectPreset")),S.forEach((Q,J)=>{let Re=Q.label?`${Q.label} (${Q.basePath.split("/").slice(-2).join("/")})`:Q.basePath;D.add(new Option(Re,String(J)))}),D.value=String(I),D.onchange=()=>{let Q=Number(D.value)||0;Xe[De]=Q;let J=S[Q];De==="pipe"&&J?.pipingLayer&&(vt=J.pipingLayer),vi(),kt(),U(!1),Se()};let z=null;if(De==="pipe"){z=p("div","wb2-connect-layers",p("span","wb2-connect-lbl",b("connectLayer")));for(let Q of[1,2,3,4,5]){let J=p("button","wb-pipe-pill"+(vt===Q?" is-active":""),`L${Q}`);J.type="button",J.onclick=()=>{vt=Q,vi(),kt(),U(!1),Se()},z.append(J)}}let G=[p("span","wb2-connect-lbl",b("connectTool")),m,D];z&&G.push(z),G.push(p("span","wb2-connect-hint",b("connectHint"))),mn.replaceChildren(...G)}vi();let Ki=p("span","wb2-tab-badge mono","");Ki.hidden=!0;let bn=p("button","wb2-tab is-active",b("tabTypes")),gn=p("button","wb2-tab",b("tabPrefabs")),vn=p("button","wb2-tab",b("tabLint"),Ki);bn.type=gn.type=vn.type="button";let yn=p("div","wb2-side-pane wb2-prefabs-pane"),or=p("div","wb2-side-pane wb2-lint-pane");yn.hidden=!0,or.hidden=!0;let lr=u=>{ee=u,bn.classList.toggle("is-active",u==="types"),gn.classList.toggle("is-active",u==="prefabs"),vn.classList.toggle("is-active",u==="lint"),ie.root.hidden=u!=="types",yn.hidden=u!=="prefabs",or.hidden=u!=="lint",u==="prefabs"&&yi(),u==="lint"&&Ji()};bn.onclick=()=>lr("types"),gn.onclick=()=>{lr("prefabs"),Ps()},vn.onclick=()=>lr("lint");let dc=p("aside","wb2-left",p("div","wb2-side-tabs",bn,gn,vn),ie.root,yn,or),ys=p("div","wb2-resizer"),xs=p("div","wb2-resizer wb2-right-resizer");ac(ys,"--wb-left-w",210,460,1,e),ac(xs,"--wb-right-w",240,480,-1,e);let Rt=p("canvas","wb2-minimap-canvas");Rt.width=164,Rt.height=164;let xn=p("button","wb2-minimap-toggle","−");xn.type="button",xn.title="Minimap";let da=p("div","wb2-minimap-bar",p("span","wb2-minimap-label",Wr(),p("span","mono","MAP")),xn);da.title=b("dragPanelTip");let ws=p("div","wb2-minimap",da,Rt);xn.onclick=()=>{Ce=!Ce,Rt.hidden=Ce,xn.textContent=Ce?"+":"−",Ce||U(!0)};let cr=!1,ks=u=>{let m=Rt.getBoundingClientRect();if(m.width<=0||m.height<=0)return;let S=Math.min(m.width/s.width,m.height/s.height),I=s.width*S,D=s.height*S,z=(m.width-I)*.5,G=(m.height-D)*.5,Q=Math.max(0,Math.min(1,(u.clientX-m.left-z)/Math.max(1,I))),J=Math.max(0,Math.min(1,(u.clientY-m.top-G)/Math.max(1,D)));W.x=1+Q*Math.max(0,s.width-1),W.y=1+(1-J)*Math.max(0,s.height-1),U(!1)};Rt.addEventListener("pointerdown",u=>{u.button===0&&(cr=!0,Rt.setPointerCapture(u.pointerId),ks(u))},{signal:e}),Rt.addEventListener("pointermove",u=>{cr&&ks(u)},{signal:e}),Rt.addEventListener("pointerup",()=>{cr=!1},{signal:e}),Rt.addEventListener("pointercancel",()=>{cr=!1},{signal:e});let dr=p("div","wb2-viewport",Ee,Dt,Oe.root,ws,je.root);Xa(ws,da,dr,Cp,e),Xa(je.root,je.headEl,dr,_p,e);let wn=p("button","wb2-tab is-active",b("tabInspector")),ur=p("span","wb2-tab-badge mono","LIVE");ur.hidden=!0;let kn=p("button","wb2-tab",b("tabLiveVv"),ur);wn.type=kn.type="button",he.vvPanelEl.hidden=!0;function ua(u){ye=u,wn.classList.toggle("is-active",u==="inspector"),kn.classList.toggle("is-active",u==="live_vv"),de.root.hidden=u!=="inspector",he.vvPanelEl.hidden=u!=="live_vv",u==="live_vv"&&w&&he.isReady&&he.inspectLiveTile(w.x,w.y,s.z)}wn.onclick=()=>ua("inspector"),kn.onclick=()=>ua("live_vv");let uc=p("aside","wb2-right",p("div","wb2-side-tabs",wn,kn),de.root,he.vvPanelEl),Ss=p("div","wb2-workspace",dc,ys,dr,he.splitResizerEl,he.splitPaneEl,xs,uc),Ms=p("span","wb2-stat mono","X 1 Y 1 Z 1"),pa=p("button","wb2-stat-btn","−"),Sn=p("button","wb2-stat-btn mono","100%"),ha=p("button","wb2-stat-btn","+");pa.type=Sn.type=ha.type="button",pa.onclick=()=>xr(1/1.25),ha.onclick=()=>xr(1.25),Sn.onclick=()=>{W.zoom=32,kt(),U(!1)};let Mn=p("span","wb2-stat wb2-backend mono",A.backend.toUpperCase());Mn.title=A.backend==="webgl2"?b("backendWebgl2Tip"):b("backendCanvas2dTip");let pr=p("span","wb2-stat wb2-brush-stat mono",""),ai=p("span","wb2-mod-pill","");ai.hidden=!0;let fa=p("span","wb2-stat mono",""),Ts=p("span","wb2-stat mono",""),pc=p("footer","wb2-statusbar",p("div","wb2-stat-group",Ms,p("div","wb2-zoom-ctrl",pa,Sn,ha),Mn),p("div","wb2-stat-group",ai,pr),p("div","wb2-stat-group",fa,Ts)),Ft=p("div","wb-nodme-banner");Ft.setAttribute("role","status"),Ft.hidden=!0;let Tn=p("button","wb-nodme-dismiss","×");Tn.type="button",Tn.title=b("noDmeBannerDismiss"),Tn.setAttribute("aria-label",b("noDmeBannerDismiss")),Tn.onclick=()=>{oa=!0,Ft.hidden=!0,U(!1)};let hr=p("button","wb-mini-btn primary",Fe("folder",13),p("span","",b("switchWorkspace")));hr.type="button",hr.hidden=!!Y.demo,hr.onclick=()=>{mr()},Ft.append(p("span","wb-nodme-pill mono",b("noDmeBannerTitle")),p("span","wb-nodme-msg",b("noDmeBannerBody")),hr,Tn);let jt=O&&ge&&{desk:O,signal:e,atlas:rt,tr:b,hotbar:je,tree:ie,inspector:ge,search:Oe,state:()=>({doc:s,filter:l,camera:W,tool:d,clipboard:L,selection:y,lintDone:K,index:c,brush:g,stamp:T,tile:w,tileChosen:_,hover:M,readonly:se,lint:oe,lintBusy:te,lintMissesEdits:s.dirty&&Cs(s)&&!X,canSwitchProject:!Y.demo&&!se,draftFailed:o.draftFailed}),maps:()=>ce.list.map(u=>({id:u.id,name:fi(u)||b("untitled"),path:u.doc?.path??u.note.path??"",dirty:ce.dirty(u),active:u===(ce.active??en),fixed:ce.list.length===1&&ce.replaceable(u)})),parts:{frame:Be,connectBar:mn,zSelect:yt,workspace:Ss,viewport:dr,liveBar:he.barEl,banner:Ft,prefabs:yn,live:he.vvPanelEl,splitSash:he.splitResizerEl,split:he.splitPaneEl,undo:Kt,redo:mi,save:V,goLive:Ge,rotate:Wi,mirrorH:Ui,mirrorV:Xi,pasteMode:Ri,smart:bi,grid:gi,areaTint:Yi,layers:Jt,multiZ:xt,minimap:Rt,tools:Ct},act:{mutated:()=>He(),setTool:u=>tt(u),setBrush:u=>ve.onPickPrefab(u),pickOnce:()=>{B=!B,si(),U(!1)},stampTile:(u,m)=>ve.onCopyTileStamp(u,m),copyTile:(u,m)=>{L=s.copyRegion(u,m,u,m),Ae(),ee==="prefabs"&&yi()},pasteAt:(u,m)=>{L&&s.pasteBlock(u,m,L,P,c)>0&&He()},saveTile:(u,m)=>{Ls(s.copyRegion(u,m,u,m))},findAll:u=>Oe.find(u,"exact"),openSearch:()=>Oe.open(g.path),showInTypes:u=>{O.saveLayout({leftTab:"types",leftOpen:!0}),Z?.relabel(),T=null,g=$(u),ie.revealPath(u),tt("brush")},openMap:(u,m)=>rn(async()=>{await Zt()&&await wi(u,m?.z??1,m&&{centerX:m.x+m.width/2,centerY:m.y+m.height/2,zoom:32})}),showMap:u=>{let m=ce.list.find(S=>S.id===u);m&&Bi(m)},closeMap:u=>{let m=ce.list.find(S=>S.id===u);m&&rn(()=>gc(m))},openDialog:()=>wa(),newDialog:()=>Ds(),exportDialog:()=>yr(),rescan:()=>{zi(!0)},switchProject:()=>{mr()},runLint:()=>{ma()},clearLint:()=>{oe=[],K=!1,Ln(),Ji()},jump:(u,m,S)=>{O.showMap(),vr(u,m,S)},stepLevel:u=>{let m=s.zLevels[s.zLevels.indexOf(s.z)+u];m!==void 0&&gr(m)},zoom:u=>xr(u),zoomReset:()=>Sn.click(),fit:()=>ft(),toggleLayers:u=>{let m=!u.some(S=>l.visible[S]);for(let S of u)l.visible[S]=m;Pn(),de.refresh(),U(!0)},deselect:()=>{y=null,Ae(),U(!1)},selectTile:(u,m,S)=>{Ma(u,m),ge.select(S)},loadPrefabs:()=>{ee="prefabs",yi(),Ps()},redraw:()=>U(!0)}};jt||Be.append(qt,cc,mn,he.barEl,Ft,Ss,pc),a.replaceChildren(Be);function Pn(){let u=p("div","wb2-lp-presets"),m=["all","structure","atmos","power","areas","playview"];for(let z of m){let G=p("button","wb-mini-btn",b(`preset_${z}`));G.type="button",G.onclick=()=>{l=Lo(z,l),Pn(),Ae(),U(!0)},u.append(G)}let S=p("div","wb2-lp-table");S.append(p("div","wb2-lp-head",p("span","",b("layerFilter")),p("span","",b("visibleCol")),p("span","",b("lockedCol"))));for(let z of To){let G=le("","checkbox");G.checked=l.visible[z],G.onchange=()=>{l.visible[z]=G.checked,U(!0),de.refresh()};let Q=le("","checkbox");Q.checked=l.locked[z],Q.onchange=()=>{l.locked[z]=Q.checked,de.refresh()},S.append(p("div","wb2-lp-row",p("span","",b(`cat_${z}`)),G,Q))}let I=p("div","wb2-lp-pipes");for(let z of[1,2,3,4,5]){let G=p("button","wb-pipe-pill"+(l.pipeLayers[z]?" is-active":""),`L${z}`);G.type="button",G.onclick=()=>{l.pipeLayers[z]=!l.pipeLayers[z],Pn(),U(!1)},I.append(G)}let D=p("button","wb-icon-mini","×");D.type="button",D.onclick=()=>{Dt.hidden=!0,Jt.setAttribute("aria-pressed","false")},Dt.replaceChildren(p("div","wb2-lp-top",p("strong","",b("layerFilter")),D),p("div","wb2-lp-sec-label",b("layerPreset")),u,S,p("div","wb2-lp-sec-label",b("pipeLayersLabel")),I)}document.addEventListener("pointerdown",u=>{!Dt.hidden&&!Dt.contains(u.target)&&!Jt.contains(u.target)&&(Dt.hidden=!0,Jt.setAttribute("aria-pressed","false"))},{signal:e});async function Ps(){if(!Y.demo)try{let u=await Y.request("atelier/prefabs/list",{signal:e}),m=Array.isArray(u)?u:u?.prefabs;if(Array.isArray(m)){ue=m,yi();return}}catch{}try{let u=localStorage.getItem(gs);ue=u?JSON.parse(u):[]}catch{ue=[]}yi()}async function Ls(u=L){if(!u){j(b("blockHint"),!0);return}let m=u.label||`Prefab ${u.width}x${u.height}`,S=O?await hc(m):prompt(b("prefabNamePrompt"),m);if(!S||!S.trim())return;let I={id:`pf-${Date.now()}-${Math.random().toString(36).slice(2,7)}`,name:S.trim(),width:u.width,height:u.height,created_at:Date.now(),tiles:u.tiles.map(z=>_t(z))},D=!1;if(!Y.demo)try{let z=await Y.request("atelier/prefabs/save",{method:"POST",body:{id:I.id,name:I.name,width:I.width,height:I.height,tiles:I.tiles},signal:e}),G=z&&"prefab"in z&&z.prefab?z.prefab:z;G?.id&&(I.id=G.id,I.created_at=G.created_at??I.created_at),D=!0}catch{}if(ue.unshift(I),!D)try{localStorage.setItem(gs,JSON.stringify(ue.slice(0,50)))}catch{}j(b("prefabSaved")),yi()}function hc(u){return new Promise(m=>{let S=le(u),I=Ut("dk_saveTile",Rn("dk_save",[pt("dk_name",S)],()=>{m(S.value),I.close()}));I.addEventListener("close",()=>m(void 0),{once:!0}),S.select()})}async function fc(u){if(!Y.demo)try{await Y.request("atelier/prefabs/delete",{method:"POST",body:{id:u},signal:e})}catch{}ue=ue.filter(m=>m.id!==u);try{localStorage.setItem(gs,JSON.stringify(ue.slice(0,50)))}catch{}j(b("prefabDeleted")),yi()}function yi(){let u=p("button","primary wb-mini-btn","+ "+b("savePrefabBtn"));u.type="button",u.disabled=!L,u.onclick=()=>{Ls()};let m=p("div","wb2-prefab-list");if(!ue.length)m.append(We(b("prefabsEmpty")));else for(let S of ue){let I=p("button","wb-icon-mini danger","×");I.type="button",I.title=b("remove"),I.onclick=z=>{z.stopPropagation(),fc(S.id)};let D=p("div","wb2-prefab-card",p("div","wb2-prefab-info",p("strong","",S.name),ii(`${S.width}×${S.height}`)),I);D.onclick=()=>{L={width:S.width,height:S.height,tiles:S.tiles.map(z=>_t(z)),label:S.name},tt("paste"),Se()},m.append(D)}yn.replaceChildren(p("div","wb2-pane-head",u),m)}function Cs(u){return!!(!Y.demo&&u.path&&u.sha256&&!u.isMerged)}async function ma(){if(te)return;let u=o,m=o.doc,S=[];te=!0,O?O.showList("problems"):lr("lint"),re&&(re=!1,Be.classList.remove("wb2-left-collapsed")),Ji();try{if(X=!1,Cs(m))try{S=(await Y.request("atelier/dmm/lint",{method:"POST",body:{path:m.path,z:m.z,...c?.dme?{dme:c.dme}:{},max_issues:500},signal:e})).issues??[]}catch{X=!0,S=rc(m,c)}else S=rc(m,c);if(o!==u||o.doc!==m){u.doc===m&&Object.assign(u,{lint:S,lintDone:!0});return}oe=S,Ln(),K=!0}finally{te=!1,Ji()}}function Ln(){s.lintHighlights.clear();let u={info:1,warning:2,error:3};for(let m of oe){if(m.z!==s.z||!s.contains(m.x,m.y))continue;let S=s.tileIndex(m.x,m.y),I=s.lintHighlights.get(S),D=m.severity==="error"||m.severity==="warning"?m.severity:"info";(!I||u[D]>u[I])&&s.lintHighlights.set(S,D)}oe.length>0?(Ki.textContent=String(oe.length),Ki.hidden=!1):Ki.hidden=!0,U(!0)}function Ji(){if(Z){Z.problems();return}let u=p("button","primary wb-mini-btn",te?b("lintRunning"):b("lintMap"));u.type="button",u.disabled=te,u.onclick=()=>{ma()};let m=p("button","wb-mini-btn",b("clearHighlight"));m.type="button",m.disabled=oe.length===0,m.onclick=()=>{oe=[],Ln(),Ji()};let S=0,I=0,D=0;for(let Q of oe)Q.severity==="error"?S++:Q.severity==="warning"?I++:D++;let z=oe.length===0?b("lintClean"):b("lintSummary").replace("{e}",String(S)).replace("{w}",String(I)).replace("{i}",String(D)),G=p("div","wb2-lint-list");for(let Q of oe.slice(0,300)){let J=p("button",`wb2-lint-item sev-${Q.severity}`,p("div","wb2-lint-top",ii(`(${Q.x},${Q.y},Z${Q.z})`),p("span","mono",Q.code)),p("div","wb2-lint-msg",Q.message));J.type="button",J.onclick=()=>{vr(Q.x,Q.y,Q.z)},G.append(J)}or.replaceChildren(p("div","wb2-pane-head",u,m),p("div","wb2-lint-summary mono",z),G)}async function zi(u=!1){if(Y.demo){Ft.hidden=!0,Qe.textContent=b("dmeFallback"),xi();return}if(!u&&Di&&Di.types&&typeof Di.types=="object"){let m=Di;c=m,Ft.hidden=!0,rt.setIndex(m),Qe.textContent=b("dmeReady").replace("{n}",String(m.type_count??Object.keys(m.types).length)).replace("{ms}",String(m.parse_ms??0)),Qe.title=`${m.dme||".dme"} · ${b("reindexDme")}`,Qe.classList.add("is-ready"),ze=qr(m),vi(),xi();return}u&&(oa=!1),Qe.textContent=b("dmeIndexing");try{let m=await Y.request("atelier/project/dmes",{signal:e});if(e.aborted)return;if(Array.isArray(m?.dmes)&&m.dmes.length===0){c=void 0,Di=void 0,Qe.textContent=b("dmeFallback"),Qe.title=b("reindexDme"),Qe.classList.remove("is-ready"),Ft.hidden=oa,xi(),U(!1);return}Ft.hidden=!0}catch{}try{let m=await Y.request("atelier/project/index",{query:u?{refresh:1}:void 0,signal:e});if(e.aborted)return;if(m&&m.types&&typeof m.types=="object"){c=m,Di=m,Ft.hidden=!0,rt.setIndex(m),de.clearTypeVarsCache(),Qe.textContent=b("dmeReady").replace("{n}",String(m.type_count??Object.keys(m.types).length)).replace("{ms}",String(m.parse_ms??0)),Qe.title=`${m.dme||".dme"} · ${b("reindexDme")}`,Qe.classList.add("is-ready"),ze=qr(m),Xe.cable=Math.min(Xe.cable,Math.max(0,ze.cable.length-1)),Xe.pipe=Math.min(Xe.pipe,Math.max(0,ze.pipe.length-1)),Xe.disposal=Math.min(Xe.disposal,Math.max(0,ze.disposal.length-1)),vt=ze.pipe[Xe.pipe]?.pipingLayer??vt,vi(),xi(),A.invalidateAll(),U(!0);return}}catch{}e.aborted||(Qe.textContent=b("dmeFallback"),Qe.classList.remove("is-ready"),xi())}function xi(){let u=s.collectAllPaths();ie.setData(c,u),ie.setActivePath(g.path);let m=new Set(u);if(c?.types)for(let S of Object.keys(c.types))m.add(S);je.syncAvailablePaths(m),Z?.sync()}async function fr(u){let m=await Y.request("system/workspace",{method:"POST",body:{path:u},signal:e});return c=void 0,Di=void 0,oa=!1,rt.setIndex(void 0),de.clearTypeVarsCache(),A.invalidateAll(),m}async function mr(u){try{let m=await la({kind:"folder",title:b("switchWorkspace")},e);if(m===null)return j(b("pickerUnavailable"),!0),!1;if(m.cancelled||!m.path)return!1;let S=await fr(m.path);return await zi(!0),j(b("workspaceSwitched").replace("{path}",S.workspace_root)),u?.(),!0}catch(m){return m instanceof DOMException&&m.name==="AbortError"||j(m.message||b("error"),!0),!1}}function _s(u){let m=le("","file");m.accept=".dmm",m.multiple=!0,m.hidden=!0,m.addEventListener("cancel",()=>m.remove(),{once:!0}),m.onchange=async()=>{let S=Array.from(m.files??[]);if(m.remove(),S.length!==0)try{if(!await Zt())return;if(S.length===1){let I=S[0],D=await I.text(),z=Ir(D,I.name),G=ht.fromFullMap(z[0]);for(let Q=1;Q<z.length;Q++)G.loadZLevel(z[Q],{switchTo:!1,targetZ:z[Q].z});G.switchZ(z[0].z),G.savedRevision=G.revision,ki(G),ft(),j(`${I.name} (${s.width}×${s.height} · Z${s.z})`)}else{S.sort((z,G)=>Ap(z.name,G.name));let I=await Promise.all(S.map(async z=>({name:z.name,text:await z.text()}))),D=ht.mergeParsedMaps(I);ki(D),ft(),j(b("mergeOpenedToast").replace("{n}",String(S.length)).replace("{w}",String(s.width)).replace("{h}",String(s.height)).replace("{z}",String(s.zLevels.length)))}u?.()}catch(I){j(I.message||b("error"),!0)}},document.body.append(m),m.click()}let Es=new WeakMap;async function Cn(u,m){return Y.request("atelier/dmm/map",{method:"POST",body:{path:u,z:m},signal:e})}async function Qi(u,m=s){if(m.hasZLoaded(u))return!0;if(!m.zLevels.includes(u)||Y.demo)return!1;let S=Es.get(m)??new Map;Es.set(m,S);let I=S.get(u);if(I)return I;let D=m.zSources?.get(u),z=D?D.path:m.path,G=D?D.sourceZ:u;if(!z)return!1;let Q=(async()=>{try{let J=await Cn(z,G);return e.aborted||O&&!D&&m.sha256&&J.sha256!==m.sha256?!1:(D?m.loadZLevelPadded(J,u,!1):m.loadZLevel(J,{switchTo:!1,targetZ:u}),m===s&&U(!0),!0)}catch{return!1}finally{S.delete(u)}})();return S.set(u,Q),Q}function br(){let u=s;if(!v||s.z<=1||Y.demo)return;let m=s.z-1,S=s.z-2,I=s.zLevels.includes(m)&&!s.hasZLoaded(m),D=S>=1&&s.zLevels.includes(S)&&!s.hasZLoaded(S);!I&&!D||s.hasOpenspaceTurf(s.z)&&(I?Qi(m).then(z=>{z&&u===s&&v&&s.z===m+1&&s.z>2&&s.zLevels.includes(S)&&!s.hasZLoaded(S)&&s.hasOpenspaceTurf(m)&&Qi(S)}):D&&s.hasOpenspaceTurf(m)&&Qi(S))}async function As(u){if(!(!u.zSources||u.zSources.size===0)){for(let m of u.zLevels)if(!u.hasZLoaded(m)&&!await Qi(m,u))throw new Error(`Failed to load Z${m}`)}}async function wi(u,m=1,S){let I=O&&ce.byPath(u);if(I)await Bi(I);else{let D=await Cn(u,m);if(e.aborted)return;let z=O&&ce.byPath(u);z?await Bi(z):ki(ht.fromFullMap(D))}e.aborted||s.path!==u||(S?(s.z!==m&&await gr(m),W.x=Math.max(1,Math.min(s.width,S.centerX)),W.y=Math.max(1,Math.min(s.height,S.centerY)),W.zoom=S.zoom??32,U(!0)):I||ft(),I||j(`${u} (${s.width}×${s.height} · Z${s.z})`))}async function Is(u,m,S){if(u.length===0)return;if(u.length===1&&(!S||S.length===0)){await wi(u[0],1);return}let I=await Y.request("atelier/dmm/merge",{method:"POST",body:{paths:u},signal:e});e.aborted||(ki(ht.fromMergedMap(I,m,S)),ft(),j(b("mergeOpenedToast").replace("{n}",String(u.length)).replace("{w}",String(s.width)).replace("{h}",String(s.height)).replace("{z}",String(s.zLevels.length))))}async function gr(u){let m=s;if(s.hasZLoaded(u))s.switchZ(u);else if(!Y.demo&&(s.zSources?.has(u)||s.path)){let S=await Qi(u);if(e.aborted||m!==s)return;if(!S||!s.switchZ(u)){j(b("error"),!0),yt.value=String(s.z);return}}else return;br(),Oe.syncHighlightsForActiveZ(),Ln(),xi(),de.refresh(),he.onTileSelected(w),Ae(),U(!0)}async function Zt(){return!!O||!s.dirty||await Pi(b("discard"),{danger:!0,signal:e})}function ki(u){if(O&&ce.active&&!ce.replaceable(o)){ga(),Si(ce.add(u));return}ce.active&&ce.replace(o,u),Si(ce.active??ce.add(u))}let en;async function Bi(u){if(en=u,u===o&&ce.active){ba("");return}u.doc||(ba(fi(u)),await mc(u),(en===u||!en)&&ba("")),!(e.aborted||en!==u||!u.doc||!ce.list.includes(u))&&(ce.active&&ga(),Si(u),u.camera||ft())}function ba(u){Be.inert=!!u,Z?.busy(u)}function ga(){zs(),clearTimeout(ot),O&&ce.keep(o),Object.assign(o,{camera:{...W},selection:y,tile:w,tileChosen:_,multiZ:v,lint:oe,lintDone:K,hits:Oe.memo()})}function Si(u){en=void 0,o=ce.active=u,s=u.doc,s.markAllDirty(),u.camera&&Object.assign(W,u.camera),v=u.multiZ,y=u.selection,w=u.tile??{x:Math.ceil(s.width/2),y:Math.ceil(s.height/2)},_=u.tileChosen,oe=u.lint,K=u.lintDone,u.hits?Oe.recall(u.hits):Oe.clearHighlights(),Ln(),Z?.problems(),A.invalidateAll(),xi(),de.setTile(w),he.onTileSelected(w),Ae(),br(),O&&ce.remember(),U(!0)}let va=new WeakMap;function mc(u){let m=va.get(u)??bc(u).finally(()=>va.delete(u));return va.set(u,m),m}async function bc(u){let m=ce.drafts.read(u.id);try{let S=m?await ya(m):ht.fromFullMap(await Cn(u.note.path,u.note.z));if(e.aborted)return;u.doc=S,u.multiZ=S.zLevels.length>1,m&&j(R(m.sha256!==S.sha256?"dk_fileChanged":"dk_editsBack",{name:fi(u)}))}catch(S){if(e.aborted)return;m?Ut(fi(u),p("p","",R("dk_draftKept")),p("p","muted",S.message),Tt(Nt(b("exportDraft"),()=>oc(u)))):j(`${fi(u)}: ${S.message}`,!0)}}async function ya(u){if(!u.path||Y.demo)return ht.fromDraft(u);let m=ht.fromFullMap(await Cn(u.path,u.z||1));for(let S of Vr(u))m.hasZLoaded(S)||m.loadZLevel(await Cn(u.path,S),{switchTo:!1,targetZ:S});return m.applyDraftSnapshot(u),m}async function gc(u){if(ce.dirty(u)){if(u!==o&&await Bi(u),e.aborted||u.doc&&u!==o)return;let S=await vc(u);if(S==="save"&&await xa(),e.aborted||S==="cancel"||S==="save"&&ce.dirty(u))return}u===o&&(zs(),clearTimeout(ot));let m=ce.close(u);if(m&&m===ce.active){ce.remember(),O?.changed();return}m?.doc?Si(m):m&&await Bi(m),!e.aborted&&(ce.active||Si(ce.add(ht.createStarterStation(),!0)),o.camera||ft())}function vc(u){let{doc:m}=u,S=m?.path&&m.sha256&&!m.isMerged&&!se&&!Y.demo;return new Promise(I=>{let D=(Re,Te,it)=>{let Wt=p("button",Te,Re);return Wt.type="button",Wt.onclick=()=>{I(it),J.close()},Wt},z=m&&D(R(S?"dk_saveAndClose":"dk_download"),"primary","save"),G=D(R("dk_closeWithoutSaving"),"danger","drop"),Q=D(R("cancel"),"","cancel"),J=Ut(R("dk_closeAsk",{name:fi(u)||b("untitled")}),p("p","muted",m?R("dk_tilesChanged",{n:m.totalChangedTiles}):R("dk_unsaved")),p("div","row dk-close-ask",z??"",G,Q));J.addEventListener("close",()=>I("cancel"),{once:!0}),(z??Q).focus()})}async function vr(u,m,S){let I=s;S!==s.z&&await gr(S),I===s&&(W.x=u,W.y=m,W.zoom=Math.max(W.zoom,32),w={x:u,y:m},_=!0,de.setTile(w),he.onTileSelected(w),kt(),U(!0))}async function xa(){let u=o,m=o.doc;if(!u.saving){if(se||m.isLiveSnapshot||!m.path||!m.sha256||m.isMerged||Y.demo){yr();return}if(!m.dirty){j(b("saveNoChanges"));return}u.saving=V.disabled=!0;try{let S=m.tilesNow(),I=m.buildSavePayload({sanitize:x,pruneUnusedKeys:k,dme:c?.dme}),D=await Y.request("atelier/dmm/save",{method:"POST",body:I,signal:e});if(e.aborted)return;m.markSaved(D.sha256,S),u.touched=!0,ce.keep(u),O&&ce.remember(),Ae(),de.refresh(),U(!0),j(b("saveSuccess").replace("{path}",D.path).replace("{n}",String(D.edited_tiles)))}catch(S){S.status===409?(j(b("saveConflict"),!0),u===o&&yr(b("saveConflict"))):j(S.message||b("error"),!0)}finally{u.saving=!1,V.disabled=o.saving}}}async function yc(u){if(Y.demo||!u.path||!u.sha256||u.isMerged){!Y.demo&&u.isMerged&&await As(u),ca(`${ar(u)}.dmm`,u.serializeTgm());return}let m=u.buildExportFullPayload({sanitize:x,pruneUnusedKeys:k,dme:c?.dme}),S=await fetch("/api/v1/atelier/dmm/export-full",{method:"POST",cache:"no-store",credentials:"same-origin",signal:e,body:JSON.stringify(m),headers:{"Content-Type":"application/json",Accept:"application/octet-stream",...Y.token&&{Authorization:"Bearer "+Y.token},...Y.bridgeToken&&{"X-DMRun-Token":Y.bridgeToken}}});if(S.status===401&&Y.onUnauthorized(),S.status===409)throw new Error(b("saveConflict"));if(!S.ok){let D=await S.json().catch(()=>({}));throw new Error(D.error??`HTTP ${S.status}`)}let I=await S.blob();ca(`${ar(u)}.dmm`,I)}function wa(){let u=le("","search");u.placeholder=b("openMapFilter");let m=p("div","wb2-modal-list"),S=p("div","wb2-modal-preview muted",b("loading")),I=$t([["1","Z1"]],"1"),D=p("button","primary",b("openFullMap"));D.type="button",D.disabled=!0;let z="",G=0,Q=[],J=[],Re=p("div","stack");Re.hidden=!0,Re.style.gap="6px",Re.style.padding="8px 10px",Re.style.borderRadius="7px",Re.style.border="1px solid var(--bd)",Re.style.background="var(--s2)";let Te=p("div","stack");Te.hidden=!0,Te.style.gap="6px",Te.style.padding="9px 10px",Te.style.borderRadius="7px",Te.style.border="1px solid color-mix(in srgb, var(--tl) 42%, var(--bd))",Te.style.background="var(--s2)";let it=le("","file");it.accept=".json";let Wt=Nt(b("browseLocalDmm"),async()=>{if(!Y.demo){let Pe=await la({kind:"file",extensions:["dmm"],title:b("browseLocalDmm")},e);if(Pe!==null){if(Pe.cancelled||!Pe.path||!await Zt()||!qe.open||e.aborted)return;if(Pe.in_workspace&&Pe.relative_path){await wi(Pe.relative_path,1),qe.close();return}let Le=await fr(Pe.path);if(await zi(!0),Le.relative_path){await wi(Le.relative_path,1),j(b("workspaceSwitched").replace("{path}",Le.workspace_root)),qe.close();return}}}_s(()=>qe.close())},"wb2-open-browse-btn");Wt.prepend(Fe("open",15));let St=Nt(b("mergeLocalFiles"),()=>{_s(()=>qe.close())});St.prepend(Fe("layers",15));let zt=Y.demo?null:Nt(b("switchWorkspace"),async()=>{await mr(()=>{z="",J.length=0,Bt(),Zs(),Ta()})});zt?.prepend(Fe("folder",15));let qe=Ut(b("openMap"),Tt(Wt,St,zt),Re,p("div","wb2-open-grid",p("div","stack",u,m),p("div","stack",S,pt("Z-Level",I),D,p("hr","wb2-hr"),pt(b("importDraftJson"),it))),Te);qe.classList.add("wb-dialog","wb2-open-dialog");let kr=async Pe=>{z=Pe,D.disabled=!0,S.textContent=b("loading");try{let Le=await Y.request("atelier/dmm/summary",{query:{path:Pe,z:1},wrap:"summary",signal:e});if(!qe.open||z!==Pe)return;I.replaceChildren(...Le.z_levels.map(ct=>new Option(`Z${ct}`,String(ct))));let Ze=p("img","wb2-open-minimap");Ze.src=`data:image/png;base64,${Le.minimap_png_base64}`,S.replaceChildren(Ze,p("div","mono",`${Le.width} × ${Le.height} · ${Le.z_levels.length} Z`)),D.disabled=!1}catch(Le){S.textContent=Le.message||b("error")}},Bt=()=>{if(J.length===0){Te.hidden=!0,Te.replaceChildren();return}Te.hidden=!1;let Pe=p("button","wb-mini-btn",b("mergeClear"));Pe.type="button",Pe.onclick=()=>{J.length=0,Bt(),tn()};let Le=p("button","primary wb-mini-btn",b("mergeOpenBtn").replace("{n}",String(J.length)));Le.type="button",Le.onclick=async()=>{if(J.length!==0&&await Zt()&&!(!qe.open||e.aborted)){Le.disabled=!0;try{await Is([...J]),qe.close()}catch(Ye){j(Ye.message||b("error"),!0),Le.disabled=!1}}};let Ze=p("div","",p("strong","",b("mergeQueueTitle")),p("div","row",Pe,Le));Ze.style.display="flex",Ze.style.alignItems="center",Ze.style.justifyContent="space-between",Ze.style.gap="8px",Ze.style.flexWrap="wrap";let ct=p("div","stack");ct.style.gap="4px",ct.style.maxHeight="156px",ct.style.overflowY="auto",J.forEach((Ye,nt)=>{let Mt=p("span","wb2-chip mono",`Z${nt+1}`);Mt.style.flex="none";let ti=p("span","mono",Ye);ti.title=Ye,ti.style.flex="1",ti.style.minWidth="0",ti.style.overflow="hidden",ti.style.textOverflow="ellipsis",ti.style.whiteSpace="nowrap",ti.style.fontSize="11px";let In=p("button","wb-icon-mini","↑");In.type="button",In.title=b("moveUpShort"),In.disabled=nt===0,In.onclick=()=>{if(nt<=0)return;let Pa=J[nt-1];J[nt-1]=J[nt],J[nt]=Pa,Bt(),tn()};let Dn=p("button","wb-icon-mini","↓");Dn.type="button",Dn.title=b("moveDownShort"),Dn.disabled=nt===J.length-1,Dn.onclick=()=>{if(nt>=J.length-1)return;let Pa=J[nt+1];J[nt+1]=J[nt],J[nt]=Pa,Bt(),tn()};let Sr=p("button","wb-icon-mini danger","×");Sr.type="button",Sr.title=b("remove"),Sr.onclick=()=>{J.splice(nt,1),Bt(),tn()};let Ti=p("div","",Mt,ti,In,Dn,Sr);Ti.style.display="flex",Ti.style.alignItems="center",Ti.style.gap="5px",Ti.style.padding="3px 6px",Ti.style.borderRadius="5px",Ti.style.background="var(--sf)",Ti.style.border="1px solid var(--bd)",ct.append(Ti)}),Te.replaceChildren(Ze,ct)},tn=()=>{Q.length&&m.replaceChildren(...Q.map(Pe=>{let Le=p("button","file-choice"+(Pe.path===z?" current":""),Pe.path);Le.type="button",Le.style.flex="1",Le.style.minWidth="0",Le.onclick=()=>{for(let nt of m.querySelectorAll("button.file-choice"))nt.classList.toggle("current",nt===Le);kr(Pe.path)},Le.ondblclick=()=>{z||(z=Pe.path),D.click()};let Ze=J.indexOf(Pe.path),ct=p("button","wb-mini-btn mono"+(Ze>=0?" primary-ghost":""),Ze>=0?`Z${Ze+1} ✓`:b("mergeAddZ"));ct.type="button",ct.title=b("mergeAddZTip"),ct.setAttribute("aria-pressed",String(Ze>=0)),ct.style.flex="none",ct.onclick=nt=>{nt.stopPropagation();let Mt=J.indexOf(Pe.path);Mt>=0?J.splice(Mt,1):J.length<32&&J.push(Pe.path),Bt(),tn()};let Ye=p("div","",Le,ct);return Ye.style.display="flex",Ye.style.alignItems="center",Ye.style.gap="4px",Ye}))},Zs=async()=>{if(Y.demo){Re.hidden=!0;return}try{let Pe=await Y.request("atelier/dmm/stations",{signal:e});if(!qe.open)return;let Le=Pe?.stations??[];if(Le.length===0){Re.hidden=!0,Re.replaceChildren();return}Re.hidden=!1;let Ze=p("div","");Ze.style.display="flex",Ze.style.flexWrap="wrap",Ze.style.gap="6px",Ze.style.maxHeight="112px",Ze.style.overflowY="auto";for(let Ye of Le){let nt=p("span","wb2-chip mono",Ye.files.length>1?`${Ye.files.length} files · ${Ye.z_levels_hint}Z`:`${Ye.z_levels_hint}Z`),Mt=p("button","wb-mini-btn",p("strong","",Ye.name),nt);Mt.type="button",Mt.title=`${Ye.json_path}
${Ye.files.join(`
`)}`,Mt.style.display="inline-flex",Mt.style.alignItems="center",Mt.style.gap="6px",Mt.onclick=async()=>{if(await Zt()&&!(!qe.open||e.aborted)){Mt.disabled=!0;try{await Is(Ye.files,Ye.name,Ye.z_names),qe.close()}catch(ti){j(ti.message||b("error"),!0),Mt.disabled=!1}}},Ze.append(Mt)}let ct=p("div","wb2-lp-sec-label",b("stationPresetsTitle"));Re.replaceChildren(ct,Ze)}catch{Re.hidden=!0}},Ta=async()=>{if(Y.demo){Q=[],m.replaceChildren(We(b("noAssets")));return}try{let Pe=await Y.request("atelier/dmm/list",{query:{q:u.value.trim(),limit:500},wrap:"files",signal:e});if(!qe.open)return;if(Q=Pe,!Pe.length){m.replaceChildren(We(b("noMatchingTypes")));return}tn(),!z&&Pe[0]&&(m.querySelector("button.file-choice")?.classList.add("current"),kr(Pe[0].path))}catch(Pe){Q=[],m.replaceChildren(We(Pe.message||b("error")))}};u.oninput=()=>{clearTimeout(G),G=window.setTimeout(()=>{Ta()},150)},D.onclick=async()=>{if(z&&await Zt()&&!(!qe.open||e.aborted)){D.disabled=!0;try{await wi(z,Number(I.value)||1),qe.close()}catch(Pe){j(Pe.message||b("error"),!0),D.disabled=!1}}},it.onchange=async()=>{let Pe=it.files?.[0];if(Pe)try{let Le=JSON.parse(await Pe.text());if(Le.format!=="dmrun-world-doc-v2")throw new Error(b("invalid_draft"));if(!await Zt()||!qe.open||e.aborted)return;let Ze=O&&Le.path?ce.byPath(Le.path):void 0;if(Ze){if(await Bi(Ze),s!==Ze.doc)return;for(let Ye of Vr(Le))if(!await Qi(Ye))throw new Error(`Z${Ye}: ${b("error")}`);s.applyDraftSnapshot(Le)}else{let Ye=await ya(Le);if(e.aborted)return;ki(Ye),ft()}let ct=s.totalChangedTiles;He(),j(`${b("resume")} (${ct})`),qe.close()}catch(Le){j(Le.message||b("invalid_draft"),!0)}},qe.addEventListener("close",()=>clearTimeout(G),{once:!0}),Zs(),Ta()}function Ds(){let u=Mr(64,1,512),m=Mr(64,1,512),S=Mr(1,1,16),I=le("/turf/open/space"),D=le("/area/space"),z=le("");z.placeholder="maps/custom_station.dmm",I.className=D.className=z.className="mono";let G=Nt(b("browse"),async()=>{let J=z.value.trim().split(/[\\/]/).at(-1)||"custom_station.dmm",Re=it=>/\.dmm$/i.test(it)?it:`${it}.dmm`,Te=await la({kind:"save_file",extensions:["dmm"],default_name:Re(J),title:b("newMapTitle")},e);if(Te===null){j(b("pickerUnavailable"),!0);return}if(!(Te.cancelled||!Te.path)){if(Te.in_workspace&&Te.relative_path)z.value=Re(Te.relative_path);else if(await Pi(b("switchWorkspaceForSave").replace("{path}",Te.path),{signal:e})){if(e.aborted)return;let it=await fr(Re(Te.path));await zi(!0),it.relative_path&&(z.value=Re(it.relative_path)),j(b("workspaceSwitched").replace("{path}",it.workspace_root))}}}),Q=Ut(b("newMapTitle"),Rn(b("createAndOpen"),[Ca(pt(b("width"),u),pt(b("height"),m)),pt(b("zLevelsCount"),S),Ca(pt(b("turfDefault"),I),pt(b("areaDefault"),D)),!Y.demo&&!se&&pt(b("saveToWorkspace"),Tt(z,G))],async()=>{if(!await Zt()||!Q.open||e.aborted)return;let J=Math.max(1,Math.min(512,Math.floor(u.valueAsNumber||32))),Re=Math.max(1,Math.min(512,Math.floor(m.valueAsNumber||32))),Te=Math.max(1,Math.min(16,Math.floor(S.valueAsNumber||1))),it=I.value.trim()||"/turf/open/space",Wt=D.value.trim()||"/area/space",St=se?"":La(z.value);St&&!Y.demo&&!se?(await Y.request("atelier/dmm/create",{method:"POST",body:{path:St,width:J,height:Re,z_levels:Te,turf:it,area:Wt,tgm:!0},signal:e}),await wi(St,1)):(ki(ht.createBlank(J,Re,Te,it,Wt)),ft()),Q.close()}),Nt(b("demoStation"),async()=>{await Zt()&&(!Q.open||e.aborted||(ki(ht.createStarterStation()),ft(),Q.close()))}));Q.classList.add("wb-dialog")}function yr(u){let m=o,S=o.doc,I=le("","checkbox");I.checked=x,I.onchange=()=>{x=I.checked};let D=le("","checkbox");D.checked=k,D.onchange=()=>{k=D.checked};let z=null,G=se||S.isLiveSnapshot?p("div","wb-ro-export-note",S.isLiveSnapshot?_e()?"当前为实机拉回的虚拟快照，仅支持导出 .dmm 或通过「推送到实机」写入运行内存，不会覆盖服务器原图。":"This is a virtual live snapshot. Export as .dmm or push edits to live VM memory; workspace files on disk are never overwritten.":_e()?"当前服务器工作区已开启「生产服只读保护」，禁止直接写盘覆盖仓库地图。请点击下方「导出 .dmm」下载本地，或使用「推送到实机」修改运行内存。":"Production Read-Only Workspace protection is enabled. Direct disk saves are disabled to keep the server git repo clean; export .dmm locally or Push to Live."):null;if(!Y.demo&&!se&&!S.isLiveSnapshot&&(!S.path||!S.sha256||S.isMerged)){let J=le(S.suggestedSavePath||`_maps/${ar(S)}.dmm`);J.className="mono",J.placeholder="_maps/merged_station.dmm";let Re=le("","checkbox"),Te=St=>/\.dmm$/i.test(St)?St:`${St}.dmm`,it=Nt(b("browse"),async()=>{let St=J.value.trim().split(/[\\/]/).at(-1)||`${ar(S)}.dmm`,zt=await la({kind:"save_file",extensions:["dmm"],default_name:Te(St),title:b("saveMergedWorkspace")},e);if(zt===null){j(b("pickerUnavailable"),!0);return}if(!(zt.cancelled||!zt.path)){if(zt.in_workspace&&zt.relative_path)J.value=Te(zt.relative_path);else if(await Pi(b("switchWorkspaceForSave").replace("{path}",zt.path),{signal:e})){if(e.aborted)return;let qe=await fr(Te(zt.path));await zi(!0),qe.relative_path&&(J.value=Te(qe.relative_path)),j(b("workspaceSwitched").replace("{path}",qe.workspace_root))}}}),Wt=Nt(b("saveMergedBtn"),async()=>{let St=La(J.value);if(!St){j(b("saveMergedPathHint"),!0);return}let zt=Te(St);await As(S);let qe=S.tilesNow(),kr=S.serializeTgm(),Bt=await Y.request("atelier/dmm/save-merged",{method:"POST",body:{path:zt,content:kr,overwrite:Re.checked},signal:e});e.aborted||(S.path=Bt.path,S.sha256=Bt.sha256,S.zSources=void 0,S.displayTitle=void 0,S.suggestedSavePath=Bt.path,S.markSaved(Bt.sha256,qe),m.touched=!0,ce.keep(m),O&&ce.remember(),Ae(),de.refresh(),U(!0),j(b("saveMergedSuccess").replace("{path}",Bt.path).replace("{z}",String(Bt.z_levels.length))),Q.close())},"primary");z=p("div","stack",pt(b("saveMergedWorkspace"),Tt(J,it)),p("label","check",Re,b("saveMergedOverwrite")),Tt(Wt),p("hr","wb2-hr")),z.style.gap="8px"}let Q=Ut(b("export"),u?p("div","wb-feedback",u):null,G,z,p("label","check",I,b("sanitizeOnSave")),p("label","check",D,b("pruneKeysOnSave")),Tt(Nt(b("exportDmm"),async()=>{await yc(S),Q.close()},z?"":"primary"),Nt(b("exportDraft"),()=>{sc(S),Q.close()})));Q.classList.add("wb-dialog")}function xc(){let u=window.__dmrunLiveMapping;if(u?.open){u.open({doc:s,camera:W});return}he.toggleBar()}function ft(){let u=Ee.getBoundingClientRect(),m=u.width||640,S=u.height||480;W.x=s.width/2+.5,W.y=s.height/2+.5;let I=Math.min(m*.92/s.width,S*.92/s.height);W.zoom=Math.max(4,Math.min(64,I)),kt(),U(!0)}function xr(u,m,S){let I=Ee.getBoundingClientRect(),D=Math.max(4,Math.min(192,W.zoom*u));if(D!==W.zoom){if(m!==void 0&&S!==void 0&&I.width>0&&I.height>0){let z=m-(I.left+I.width/2),G=S-(I.top+I.height/2),Q=W.x+z/W.zoom,J=W.y-G/W.zoom;W.zoom=D,W.x=Q-z/D,W.y=J+G/D}else W.zoom=D;kt(),U(!1)}}function tt(u){d=u,Be.dataset.tool=u,B=!1,mn.hidden=u!=="connect",u==="connect"&&vi(),Ae(),U(!1)}function ka(){if(d==="paste"&&L){L=$o(L,c),U(!1),Ae();return}if(T){T=T.map(S=>Fn(S,c)),Ae(),U(!1);return}let u=ut(g,"dir")??c?.types[g.path]?.dir??2,m={1:4,4:2,2:8,8:1,5:6,6:10,10:9,9:5}[u]??2;g={...me(g),vars:[...g.vars.filter(S=>S.key!=="dir"),{key:"dir",value:String(m)}]},Ae(),U(!1)}function wr(u){if(d==="paste"&&L){L=u==="h"?Oo(L,c):Vo(L,c),U(!1),Ae();return}if(T){T=T.map(m=>u==="h"?Br(m,c):$r(m,c)),Ae(),U(!1);return}g=u==="h"?Br(g,c):$r(g,c),Ae(),U(!1)}function _n(u,m){return s.contains(u,m)?T?s.setTileStack(u,m,T):s.paintPrefab(u,m,g,h||Sa?"replace_same":"add",c,l):!1}let Sa=!1;function Ma(u,m){w={x:u,y:m},_=!0,de.setTile(w),he.onTileSelected(w),U(!1)}function wc(u,m){let S=[$("/turf/open/space"),$("/area/space")],I=s.getStack(u,m);return!I||S.some(D=>dt(D,l))?!1:s.setTileStack(u,m,[...I.filter(D=>D.kind!=="turf"&&D.kind!=="area"&&dt(D,l,c?.types[D.path])),...S])}function kc(u,m){if(!jt||T)return!1;let S=s.getStack(u,m);if(!S)return!1;let I=g.kind==="turf"||g.kind==="area"?S.findIndex(G=>G.kind===g.kind):er(jt,u,m),D=S[I];if(!D||dt(D,l,c?.types[D.path]))return!1;let z=G=>G.kind==="turf"||G.kind==="area";return z(D)!==z(g)?!1:s.setTileStack(u,m,S.map((G,Q)=>me(Q===I?g:G)))}function Rs(u,m,S){if(s.contains(u,m)){if(S){let I=_t(s.getStack(u,m));if(!I)return;T=I,j(`${b("stamp")} (${u}, ${m})`)}else{let I=s.pickTopVisible(u,m,l,c);if(!I)return;T=null,g=I,ie.revealPath(I.path)}d==="erase"||d==="inspect"||d==="pan"||d==="paste"||d==="connect"?tt("brush"):Ae(),U(!1)}}function He(){br(),Ae(),de.refresh(),he.notifyDocDirtyChanged(),ne(),U(!0)}let F=null,Qt=new Map,ei=null;function zs(){En(),ei=M=null,Qt.clear(),Hs()}function En(){F&&["brush","erase_free","move","move_area"].includes(F.kind)&&s.commitBatch(),F=null}function Sc(u,m){let S={pointerId:u.pointerId,startX:m.x,startY:m.y,lastX:m.x,lastY:m.y,startClientX:u.clientX,startClientY:u.clientY,startCamX:W.x,startCamY:W.y,moved:!1};if(d==="select"){F={...S,kind:"move_area",area:y};return}if(!jt||!s.contains(m.x,m.y))return;let I=ge?.chosen,D=I?.x===m.x&&I.y===m.y&&Bs(m,I.index)?I.index:er(jt,m.x,m.y);jt.act.selectTile(m.x,m.y,D),Bs(m,D)&&(F={...S,kind:"move",grabbed:{...m,z:s.z,index:D},lastAt:$s(u)})}function Bs({x:u,y:m},S){let I=s.getStack(u,m)?.[S],D=I&&c?.types[I.path];return!!(I&&I.kind!=="area"&&mt(I,l,D)&&!dt(I,l,D))}function Mc(u,m,S){let I=$s(m),D=u.lastAt,z=u.nudge??{x:0,y:0};if(u.lastAt=I,m.shiftKey){if(u.nudgeFrom??={x:D.x-z.x/32,y:D.y-z.y/32},u.nudge={x:Math.round((I.x-u.nudgeFrom.x)*32),y:Math.round((I.y-u.nudgeFrom.y)*32)},u.nudge.x===z.x&&u.nudge.y===z.y)return}else{if(u.nudgeFrom=void 0,!s.contains(S.x,S.y)||S.x===u.lastX&&S.y===u.lastY)return;[u.lastX,u.lastY]=[S.x,S.y]}s.abortBatch(),s.beginBatch("move");let G=Dl(s,u.grabbed,{x:u.lastX,y:u.lastY});G&&(u.nudge&&Rl(s,G,u.nudge,c),jt.act.selectTile(G.x,G.y,G.index),He())}function $s(u){return{x:W.x+u.clientX/W.zoom,y:W.y-u.clientY/W.zoom}}function Tc(u,m){let S=u.area,I=zl(s,S,{x:m.x-u.startX,y:m.y-u.startY});I.x===(u.shift?.x??0)&&I.y===(u.shift?.y??0)||(u.shift=I,s.abortBatch(),s.beginBatch("move_area"),Bl(s,S,I,s.z,l,c),y={...S,x:S.x+I.x,y:S.y+I.y},Ma(y.x,y.y),He())}function Pc(u){s.abortBatch(),u.area&&(y=u.area),u.grabbed&&jt.act.selectTile(u.grabbed.x,u.grabbed.y,u.grabbed.index),He()}function Os(u,m){let S=A.screenToTile(u,m,W),I=Ee.getBoundingClientRect();if(S.x===1&&S.y===1&&I.width>0&&I.height>0&&Math.hypot(W.x-1,W.y-1)>1.5){let D=(u-(I.left+I.width/2))/W.zoom,z=(I.top+I.height/2-m)/W.zoom;return{x:Math.floor(W.x+D+.5),y:Math.floor(W.y+z+.5)}}return S}Ee.addEventListener("contextmenu",u=>u.preventDefault(),{signal:e}),Ee.addEventListener("wheel",u=>{u.preventDefault();let m=Math.pow(1.0018,-u.deltaY);xr(m,u.clientX,u.clientY)},{passive:!1,signal:e}),Ee.addEventListener("pointerdown",u=>{if(Se(),Qt.set(u.pointerId,u),Qt.size===2){En();let[D,z]=Array.from(Qt.values());ei={dist:Math.hypot(D.clientX-z.clientX,D.clientY-z.clientY)||1,zoom:W.zoom,midX:(D.clientX+z.clientX)/2,midY:(D.clientY+z.clientY)/2};return}Ee.setPointerCapture(u.pointerId);let m=Os(u.clientX,u.clientY);if(M=s.contains(m.x,m.y)?m:null,u.button===1||u.button===2||u.button===0&&(N||d==="pan")){F={pointerId:u.pointerId,kind:"pan",startX:m.x,startY:m.y,lastX:m.x,lastY:m.y,startClientX:u.clientX,startClientY:u.clientY,startCamX:W.x,startCamY:W.y,moved:!1};return}if(u.button!==0)return;if(Z?.held==="replace"){kc(m.x,m.y)&&He(),Ma(m.x,m.y);return}if(Z?.held==="delete"&&u.altKey){wc(m.x,m.y)&&He();return}if(Sa=!!(Z?.strong&&u.altKey),C||B||Z?.held==="pick"||u.altKey&&!Sa){B=!1,Rs(m.x,m.y,u.shiftKey),si();return}if(E||Z?.held==="delete"){u.ctrlKey||u.metaKey?F={pointerId:u.pointerId,kind:"erase_rect",startX:m.x,startY:m.y,lastX:m.x,lastY:m.y,startClientX:u.clientX,startClientY:u.clientY,startCamX:W.x,startCamY:W.y,moved:!1}:(s.beginBatch("quick_erase"),s.eraseTopVisible(m.x,m.y,l,c)&&He(),F={pointerId:u.pointerId,kind:"erase_free",startX:m.x,startY:m.y,lastX:m.x,lastY:m.y,startClientX:u.clientX,startClientY:u.clientY,startCamX:W.x,startCamY:W.y,moved:!1}),U(!1);return}if(d==="inspect"){s.contains(m.x,m.y)&&(w={x:m.x,y:m.y},_=!0,de.setTile(w),he.onTileSelected(w),U(!1));return}let S=y&&m.x>=y.x&&m.x<y.x+y.width&&m.y>=y.y&&m.y<y.y+y.height;if(O&&(d==="move"||d==="select"&&S)){Sc(u,m);return}if(d==="connect"){F={pointerId:u.pointerId,kind:"connect",startX:m.x,startY:m.y,lastX:m.x,lastY:m.y,startClientX:u.clientX,startClientY:u.clientY,startCamX:W.x,startCamY:W.y,moved:!1,connectPoints:s.contains(m.x,m.y)?[{x:m.x,y:m.y}]:[]},U(!1);return}if(d==="paste"){L&&s.contains(m.x,m.y)&&(w={x:m.x,y:m.y},_=!0,de.setTile(w),he.onTileSelected(w),s.pasteBlock(m.x,m.y,L,P,c)>0&&He());return}if(d==="fill"){if(!s.contains(m.x,m.y))return;w={x:m.x,y:m.y},_=!0,de.setTile(w),he.onTileSelected(w);let D=s.getStack(m.x,m.y);if(!D)return;let z=T?"turf":g.kind,G=z==="area"?D.find(J=>J.kind==="area")?.path:D.find(J=>J.kind==="turf")?.path,Q=Ho(s,m.x,m.y,J=>J?(z==="area"?J.find(Te=>Te.kind==="area")?.path:J.find(Te=>Te.kind==="turf")?.path)===G:!1);if(Q.length>0){s.beginBatch("fill");let J=0;for(let Re of Q)_n(Re.x,Re.y)&&J++;s.commitBatch(),J>0&&He()}return}if(d==="select"){F={pointerId:u.pointerId,kind:"select",startX:m.x,startY:m.y,lastX:m.x,lastY:m.y,startClientX:u.clientX,startClientY:u.clientY,startCamX:W.x,startCamY:W.y,moved:!1},y={x:m.x,y:m.y,width:1,height:1},U(!1);return}if(d==="erase"){F={pointerId:u.pointerId,kind:"erase_rect",startX:m.x,startY:m.y,lastX:m.x,lastY:m.y,startClientX:u.clientX,startClientY:u.clientY,startCamX:W.x,startCamY:W.y,moved:!1},U(!1);return}let I=d==="line"||d==="brush"&&u.shiftKey?"line":d==="rect"||d==="brush"&&(u.ctrlKey||u.metaKey)?"rect":d==="rect_outline"?"rect_outline":"brush";I==="brush"&&(s.beginBatch("paint"),s.contains(m.x,m.y)&&(w={x:m.x,y:m.y},_=!0,de.setTile(w),he.onTileSelected(w)),_n(m.x,m.y)&&He()),F={pointerId:u.pointerId,kind:I,startX:m.x,startY:m.y,lastX:m.x,lastY:m.y,startClientX:u.clientX,startClientY:u.clientY,startCamX:W.x,startCamY:W.y,moved:!1},U(!1)},{signal:e}),Ee.addEventListener("pointermove",u=>{if(Qt.has(u.pointerId)&&Qt.set(u.pointerId,u),ei&&Qt.size===2){let[D,z]=Array.from(Qt.values()),G=Math.hypot(D.clientX-z.clientX,D.clientY-z.clientY)||1,Q=(D.clientX+z.clientX)/2,J=(D.clientY+z.clientY)/2,Re=Math.max(4,Math.min(192,ei.zoom*(G/ei.dist))),Te=Q-ei.midX,it=J-ei.midY;W.zoom=Re,W.x-=Te/W.zoom,W.y+=it/W.zoom,ei.midX=Q,ei.midY=J,kt(),U(!1);return}let m=Os(u.clientX,u.clientY),S=s.contains(m.x,m.y)?m:null,I=M?.x!==S?.x||M?.y!==S?.y;if(M=S,!F||F.pointerId!==u.pointerId){I&&(kt(),U(!1));return}if(Math.hypot(u.clientX-F.startClientX,u.clientY-F.startClientY)>4&&(F.moved=!0),F.kind==="pan"){W.x=F.startCamX-(u.clientX-F.startClientX)/W.zoom,W.y=F.startCamY+(u.clientY-F.startClientY)/W.zoom,U(!1);return}if(F.kind==="move"){Mc(F,u,m);return}if(!(m.x===F.lastX&&m.y===F.lastY)){if(F.kind==="move_area"){[F.lastX,F.lastY]=[m.x,m.y],Tc(F,m);return}if(F.kind==="brush"){let D=Zn(F.lastX,F.lastY,m.x,m.y),z=!1;for(let G of D)_n(G.x,G.y)&&(z=!0);F.lastX=m.x,F.lastY=m.y,z?He():U(!1);return}if(F.kind==="erase_free"){let D=Zn(F.lastX,F.lastY,m.x,m.y),z=!1;for(let G of D)s.eraseTopVisible(G.x,G.y,l,c)&&(z=!0);F.lastX=m.x,F.lastY=m.y,z?He():U(!1);return}if(F.lastX=m.x,F.lastY=m.y,F.kind==="connect"){if(F.connectHorizFirst===void 0&&(m.x!==F.startX||m.y!==F.startY)&&(F.connectHorizFirst=Math.abs(m.x-F.startX)>=Math.abs(m.y-F.startY)),u.shiftKey)F.connectPoints=es(F.startX,F.startY,m.x,m.y,F.connectHorizFirst).filter(D=>s.contains(D.x,D.y));else{let D=F.connectPoints?.length?F.connectPoints:[{x:F.startX,y:F.startY}];F.connectPoints=Sl(D,m.x,m.y).filter(z=>s.contains(z.x,z.y))}kt(),U(!1);return}if(F.kind==="select"){let D=Math.max(1,Math.min(F.startX,F.lastX)),z=Math.min(s.width,Math.max(F.startX,F.lastX)),G=Math.max(1,Math.min(F.startY,F.lastY)),Q=Math.min(s.height,Math.max(F.startY,F.lastY));y={x:D,y:G,width:z-D+1,height:Q-G+1}}kt(),U(!1)}},{signal:e});let Vs=(u,m)=>{if(Qt.delete(u.pointerId),Qt.size<2&&(ei=null),!F||F.pointerId!==u.pointerId)return;let S=F;if(En(),m){Ae(),U(!1);return}if(S.kind==="move_area"&&!S.shift&&(S.kind="select",y={x:S.startX,y:S.startY,width:1,height:1}),S.kind==="pan"){u.button===2&&!S.moved&&d==="paste"?tt("brush"):u.button===2&&!S.moved&&s.contains(S.startX,S.startY)&&Z?.menuAt({x:S.startX,y:S.startY},u.clientX,u.clientY);return}if(S.kind==="brush"||S.kind==="erase_free"||S.kind==="move"||S.kind==="move_area"){Ae(),U(!0);return}if(S.kind==="line"){let I=Zn(S.startX,S.startY,S.lastX,S.lastY);s.beginBatch("line");let D=0;for(let z of I)_n(z.x,z.y)&&D++;s.commitBatch(),s.contains(S.lastX,S.lastY)&&(w={x:S.lastX,y:S.lastY},_=!0,de.setTile(w),he.onTileSelected(w)),D>0?He():U(!1);return}if(S.kind==="connect"){let I=S.connectPoints?.length?S.connectPoints:[{x:S.startX,y:S.startY}],D=Vt();_l(s,I,D,c)>0?(w={x:I[I.length-1].x,y:I[I.length-1].y},_=!0,de.setTile(w),he.onTileSelected(w),He()):U(!1);return}if(S.kind==="rect"||S.kind==="rect_outline"){let I=Or(S.startX,S.startY,S.lastX,S.lastY,S.kind==="rect");s.beginBatch(S.kind);let D=0;for(let z of I)_n(z.x,z.y)&&D++;s.commitBatch(),s.contains(S.lastX,S.lastY)&&(w={x:S.lastX,y:S.lastY},_=!0,de.setTile(w),he.onTileSelected(w)),D>0?He():U(!1);return}if(S.kind==="erase_rect"){let I=s.eraseRect(S.startX,S.startY,S.lastX,S.lastY,l,c);s.contains(S.lastX,S.lastY)&&(w={x:S.lastX,y:S.lastY},_=!0,de.setTile(w),he.onTileSelected(w)),I>0?He():U(!1);return}if(S.kind==="select"&&y){let I=y.x,D=y.y,z=y.x+y.width-1,G=y.y+y.height-1;L=s.copyRegion(I,D,z,G),w={x:I,y:D},_=!0,de.setTile(w),he.onTileSelected(w),Ae(),ee==="prefabs"&&yi(),j(b("clipboardReady").replace("{w}",String(L.width)).replace("{h}",String(L.height))),U(!1)}};Ee.addEventListener("pointerup",u=>Vs(u,!1),{signal:e}),Ee.addEventListener("pointercancel",u=>Vs(u,!0),{signal:e}),Ee.addEventListener("pointerleave",()=>{F||(M=null,kt(),U(!1))},{signal:e}),window.addEventListener("keydown",u=>{if(O&&(!O.onMap||Be.inert||document.querySelector("dialog[open]")))return;let m=u.ctrlKey||u.metaKey;if((F?.kind==="move"||F?.kind==="move_area")&&u.key!=="Shift"&&u.key!=="Escape"&&En(),m&&u.key.toLowerCase()==="s"){u.preventDefault(),xa();return}if(m&&u.key.toLowerCase()==="f"){u.preventDefault(),Oe.open(g.path);return}if(m&&u.key.toLowerCase()==="o"){u.preventDefault(),wa();return}if(!(Ip(u.target)&&!/^F\d+$/.test(u.key))&&!Z?.keydown(u)){if(u.key==="Alt"){!C&&!Z?.strong&&(C=!0,si(),U(!1));return}if(u.code==="Space"){u.preventDefault(),N||(N=!0,Be.classList.add("wb2-panning"));return}if(!m&&u.key.toLowerCase()==="x"&&!u.repeat){E=!0,si(),U(!1);return}if(m){let S=u.key.toLowerCase();if(S==="z"&&!u.shiftKey)u.preventDefault(),s.undo()&&He();else if(S==="y"||S==="z"&&u.shiftKey)u.preventDefault(),s.redo()&&He();else if(S==="c")u.preventDefault(),y?(L=s.copyRegion(y.x,y.y,y.x+y.width-1,y.y+y.height-1),j(b("clipboardReady").replace("{w}",String(L.width)).replace("{h}",String(L.height))),Ae()):w&&(L=s.copyRegion(w.x,w.y,w.x,w.y),Ae());else if(S==="x"){if(u.preventDefault(),y){let I=y.x,D=y.y,z=I+y.width-1,G=D+y.height-1;L=s.copyRegion(I,D,z,G),s.eraseRect(I,D,z,G,l,c),He()}}else S==="v"&&L&&(u.preventDefault(),tt("paste"));return}if(u.key>="1"&&u.key<="9"){u.preventDefault(),je.selectSlot(Number(u.key)-1);return}if(u.key==="["){u.preventDefault(),je.stepPage(-1);return}if(u.key==="]"){u.preventDefault(),je.stepPage(1);return}switch(u.key.toLowerCase()){case"b":tt("brush");break;case"l":tt("line");break;case"c":tt("connect");break;case"r":d==="paste"||u.shiftKey?ka():tt("rect");break;case"f":tt("fill");break;case"e":tt("erase");break;case"s":tt("select");break;case"v":L&&tt("paste");break;case"i":tt("inspect");break;case"m":O&&tt("move");break;case"p":{let S=M??w;S&&Rs(S.x,S.y,u.shiftKey);break}case"q":ka();break;case"h":wr("h");break;case"j":wr("v");break;case"g":f=!f,Ae(),U(!1);break;case"0":ft();break;case"delete":case"backspace":y&&(u.preventDefault(),s.eraseRect(y.x,y.y,y.x+y.width-1,y.y+y.height-1,l,c)>0&&He());break;case"escape":if(B)B=!1,si();else if(F){let S=F;(S.kind==="move"||S.kind==="move_area")&&Pc(S),En()}else Oe.isOpen?Oe.close():Dt.hidden?d==="paste"?tt("brush"):y?y=null:Be.classList.contains("wb-focus")&&at.click():(Dt.hidden=!0,Jt.setAttribute("aria-pressed","false"));U(!1);break}}},{signal:e}),window.addEventListener("keyup",u=>{Z?.keyup(u),u.key==="Alt"?(C=!1,si(),U(!1)):u.code==="Space"?(N=!1,Be.classList.remove("wb2-panning")):u.key.toLowerCase()==="x"&&(E=!1,si(),U(!1))},{signal:e}),window.addEventListener("blur",Hs,{signal:e});function Hs(){C=!1,E=!1,N=!1,Z?.release(),Be.classList.remove("wb2-panning"),si(),U(!1)}function Lc(){if(!M&&!F)return{hover:null,ghost:null};if((C||B||Z?.held==="pick")&&M)return{hover:{x:M.x,y:M.y,color:"pick"},ghost:{points:[M],valid:!0,mode:"pick"}};if(F){if(F.kind==="line"){let u=Zn(F.startX,F.startY,F.lastX,F.lastY);return{hover:M?{x:M.x,y:M.y,color:"hover"}:null,ghost:{points:u,valid:!0,mode:"line",prefabs:T??[g]}}}if(F.kind==="connect"){let u=F.connectPoints?.length?F.connectPoints:[{x:F.startX,y:F.startY}],m=Vt(),S=is(u,m,c),I=S.length?[S[Math.floor(S.length/2)]]:void 0;return{hover:M?{x:M.x,y:M.y,color:"hover"}:null,ghost:{points:u,valid:!0,mode:"line",prefabs:I}}}if(F.kind==="rect"||F.kind==="rect_outline"){let u=Or(F.startX,F.startY,F.lastX,F.lastY,F.kind==="rect");return{hover:M?{x:M.x,y:M.y,color:"hover"}:null,ghost:{points:u,valid:!0,mode:"rect",prefabs:T??[g]}}}if(F.kind==="erase_rect"){let u=Or(F.startX,F.startY,F.lastX,F.lastY,!0);return{hover:M?{x:M.x,y:M.y,color:"delete"}:null,ghost:{points:u,valid:!0,mode:"erase"}}}if(F.kind==="select")return{hover:M?{x:M.x,y:M.y,color:"select"}:null,ghost:null}}if(!M)return{hover:null,ghost:null};if(E||Z?.held==="delete"||d==="erase")return{hover:{x:M.x,y:M.y,color:"delete"},ghost:{points:[M],valid:!0,mode:"erase"}};if(d==="paste"&&L)return{hover:{x:M.x,y:M.y,color:"hover"},ghost:{points:[M],valid:!0,mode:"paste",block:{width:L.width,height:L.height,tiles:L.tiles}}};if(d==="connect"){let u=Vt(),m=is([M],u,c);return{hover:{x:M.x,y:M.y,color:"hover"},ghost:{points:[M],valid:!0,mode:"place",prefabs:m.length?[m[0]]:void 0}}}return d==="brush"||d==="line"||d==="rect"||d==="rect_outline"?{hover:{x:M.x,y:M.y,color:"hover"},ghost:{points:[M],valid:!0,mode:"place",prefabs:T??[g]}}:{hover:{x:M.x,y:M.y,color:d==="inspect"?"select":"hover"},ghost:null}}function Cc(){let u=document.documentElement.dataset.theme==="light",{hover:m,ghost:S}=Lc(),I=y??(w?{x:w.x,y:w.y,width:1,height:1}:null),D=A.render(s,{camera:W,filter:l,grid:f,lightTheme:u,neutral:!!O,multiZPreview:v&&s.zLevels.length>1,selection:I,hover:m,ghost:S});D&&!Ce&&!Rt.parentElement?.hidden&&A.renderMinimap(Rt,s,W,D.cssW,D.cssH,!!O),kt()}function si(){if(Z){let u=C||B||Z.held==="pick"?"pick":E||Z.held==="delete"?"erase":"";u?Be.dataset.mod=u:delete Be.dataset.mod,Z.status();return}C?(ai.hidden=!1,ai.className="wb2-mod-pill is-pick",ai.textContent=`ALT · ${b("eyedropper")}`,Be.dataset.mod="pick"):E?(ai.hidden=!1,ai.className="wb2-mod-pill is-erase",ai.textContent=`X · ${b("quickErase")}`,Be.dataset.mod="erase"):(ai.hidden=!0,delete Be.dataset.mod)}function Mi(u,m){u.textContent!==m&&(u.textContent=m)}function kt(){Z?.status();let u=M??w;Mi(Ms,u?`X ${u.x}  Y ${u.y}  Z ${s.z}`:`${s.width}×${s.height} Z${s.z}`),Mi(Sn,`${Math.round(W.zoom/32*100)}%`),Mi(Mn,A.backend.toUpperCase());let m=A.backend==="webgl2"?b("backendWebgl2Tip"):b("backendCanvas2dTip");if(Mn.title!==m&&(Mn.title=m),d==="connect"){let D=Vt(),z=D.kind==="pipe"?` · L${D.pipingLayer}`:"";Mi(pr,`CONNECT(${D.kind.toUpperCase()}) · ${D.basePath}${z}`)}else if(T)Mi(pr,`${b("stamp")} (${T.length} atoms)`);else{let D=ut(g,"dir")??c?.types[g.path]?.dir??2,z=Ep[D]??"";Mi(pr,`${g.path}${z?` ${z}`:""} · ${h?"SMART":"ADD"}`)}let S=s.totalChangedTiles;Mi(fa,S>0?`${S} Δ`:b("editedBadge")+": 0"),fa.classList.toggle("has-edits",S>0);let I=rt.getStats();Mi(Ts,`${I.sheetsLoaded} DMI · ${I.spritesCached} spr${I.pending?` · ${I.pending}…`:""}`)}function Ae(){let u=s.dirty;document.documentElement.dataset.worldDirty=Be.dataset.dirty=String(u);let m=s.displayTitle?s.displayTitle:s.path?s.path.split(/[\\/]/).at(-1):b("untitled");Gt.textContent=m,Gt.title=s.path??s.displayTitle??b("untitled"),Pt.textContent=`${s.width}×${s.height}`;let S=s.zLevels.map(z=>`${z}:${s.zNames?.get(z)??""}`),I=Array.from(yt.options).map(z=>`${z.value}:${z.dataset.zname??""}`);S.join(",")!==I.join(",")&&yt.replaceChildren(...s.zLevels.map(z=>{let G=s.zNames?.get(z),Q=new Option(G?`Z${z} · ${G}`:`Z${z}`,String(z));return G&&(Q.dataset.zname=G),Q})),yt.value=String(s.z),xt.hidden=s.zLevels.length<=1,xt.setAttribute("aria-pressed",String(v)),Kt.disabled=!s.canUndo,mi.disabled=!s.canRedo;for(let[z,G]of Ct)G.setAttribute("aria-pressed",String(z===d)),z==="paste"&&(G.disabled=!L);bi.setAttribute("aria-pressed",String(h)),gi.setAttribute("aria-pressed",String(f)),Yi.setAttribute("aria-pressed",String(l.areaTint)),Ri.hidden=!L,Ri.textContent=P==="replace"?b("pasteModeReplace"):b("pasteModeOverlay");let D=se||s.isLiveSnapshot;s.isLiveSnapshot?(It.hidden=!1,It.classList.add("is-snapshot"),It.textContent=_e()?"实机快照 · 仅导出":"LIVE SNAPSHOT · EXPORT ONLY",It.title=_e()?`来源：实机 Z${s.liveZ??1} 起点 (${s.liveOriginX}, ${s.liveOriginY})，不会污染服务器磁盘`:`Virtual snapshot from live Z${s.liveZ??1} origin (${s.liveOriginX}, ${s.liveOriginY}); export-only`):se?(It.hidden=!1,It.classList.remove("is-snapshot"),It.textContent=_e()?"只读保护 · 仅导出":"READ-ONLY · EXPORT ONLY",It.title=_e()?"生产服工作区只读保护已启用：禁止覆盖服务器磁盘地图，仅支持导出 .dmm 与实时推送":"Workspace read-only guard active: disk writes blocked, export .dmm or push live edits"):It.hidden=!0,sr.textContent=D?b("exportDmm"):b("saveMap"),V.title=D?`${b("exportDmm")} (Ctrl+S)`:`${b("saveMap")} (Ctrl+S)`,Lt.hidden=!!Y.demo||se,V.classList.toggle("is-dirty",u),Ge.setAttribute("aria-pressed",String(he.isOpen||he.isActive)),Ge.classList.toggle("is-live-ready",he.isReady),Ge.classList.toggle("is-live-booting",he.currentPhase==="booting"),ur.hidden=!he.isReady,si(),kt(),Z?.sync()}let js=new ResizeObserver(()=>U(!0));js.observe(Ee),window.addEventListener("resize",()=>U(!0),{signal:e}),Ee.addEventListener("webglcontextrestored",()=>U(!0),{signal:e});let Ns=new MutationObserver(()=>U(!1));Ns.observe(document.documentElement,{attributes:!0,attributeFilter:["data-theme"]});let _c=()=>{let u=(m,S)=>{let I=m.querySelector("span");I&&(I.textContent=S)};u(xt,b("multiZPreview")),xt.title=b("multiZPreviewTip"),Lt.title=b("switchWorkspace"),Lt.setAttribute("aria-label",b("switchWorkspace")),u(q,b("openMap")),q.title=`${b("openMap")} (Ctrl+O)`,u(pe,b("new")),u(Ve,b("exportDmm")),u(Ge,b("liveMode")),at.title=b("expand"),wt.title=b("toggleLeft"),et.title=b("toggleRight"),u(bi,b("smartReplace")),bi.title=b("smartReplaceTip"),u(gi,b("grid")),gi.title=`${b("grid")} (G)`,u(Yi,b("areaTint")),u(Jt,b("layerFilter")),u(Gi,b("globalSearch")),Gi.title=`${b("globalSearch")} (Ctrl+F)`,u(fn,b("lintMap")),Kt.title=`${b("undo")} (Ctrl+Z)`,mi.title=`${b("redo")} (Ctrl+Y)`,Wi.title=`${b("rotate")} (Q / R)`,Ui.title=`${b("mirrorH")} (H)`,Xi.title=`${b("mirrorV")} (J)`,qi.title=`${b("fit")} (0)`,bn.textContent=b("tabTypes"),gn.textContent=b("tabPrefabs"),vn.replaceChildren(b("tabLint"),Ki),wn.textContent=b("tabInspector"),kn.replaceChildren(b("tabLiveVv"),ur),c?(Qe.textContent=b("dmeReady").replace("{n}",String(c.type_count??Object.keys(c.types).length)).replace("{ms}",String(c.parse_ms??0)),Qe.title=`${c.dme||".dme"} · ${b("reindexDme")}`):Y.demo&&(Qe.textContent=b("dmeFallback")),vi(),ee==="lint"&&Ji(),he.refreshLocale(),Ae(),Z?.relabel()};window.addEventListener("dmrun-studio-lang-changed",_c,{signal:e}),e.addEventListener("abort",()=>{ce.active&&ga(),O&&ce.remember(),clearTimeout(ot),cancelAnimationFrame(At),js.disconnect(),Ns.disconnect(),A.dispose(),rt.dispose()},{once:!0}),Z=jt&&Jl(jt),O&&i?Si(o):(w={x:Math.ceil(s.width/2),y:Math.ceil(s.height/2)},_=!1),xi(),de.setTile(w),he.onTileSelected(w),Ae();let An=O||t||s.dirty?void 0:ce.drafts.ids().find(u=>!ce.list.some(m=>m.id===u&&m.doc)),Fs=An===void 0?void 0:ce.drafts.read(An);Fs&&An!==void 0&&rn(async()=>{if(await Pi(b("draftRecovered"),{signal:e})){if(e.aborted)return;let u=await ya(Fs);if(e.aborted)return;Si(ce.restore(An,u)),ft(),u.path&&j(`${u.path} (${s.width}×${s.height} · Z${s.z})`),He()}else e.aborted||ce.drafts.drop(An)}),zi(!1),Y.demo||Y.request("studio/info",{signal:e}).then(u=>{if(e.aborted)return;let m=!!u?.info?.workspace_readonly;m!==se&&(se=m,Ae())}).catch(()=>{}),t&&!Y.demo?rn(()=>wi(t.path,t.z,{centerX:t.x+t.width/2,centerY:t.y+t.height/2,zoom:32})):r?rn(async()=>{await Bi(r),!(e.aborted||ce.active)&&(Si(ce.add(ht.createStarterStation(),!0)),ft())}):!i||!o.camera?requestAnimationFrame(()=>ft()):requestAnimationFrame(()=>U(!0))}function ac(a,e,t,i,n,r){let o=0,s=0,c=null,l=!1;a.addEventListener("pointerdown",h=>{if(h.button!==0||(c=a.closest(".wb2"),!c))return;l=!0,o=h.clientX;let f=n===1?a.previousElementSibling:a.nextElementSibling;s=f?f.getBoundingClientRect().width:260,a.setPointerCapture(h.pointerId),a.classList.add("is-dragging")},{signal:r}),a.addEventListener("pointermove",h=>{if(!l||!c)return;let f=(h.clientX-o)*n,v=Math.max(t,Math.min(i,Math.round(s+f)));c.style.setProperty(e,`${v}px`)},{signal:r});let d=()=>{l=!1,a.classList.remove("is-dragging")};a.addEventListener("pointerup",d,{signal:r}),a.addEventListener("pointercancel",d,{signal:r})}nn.mount=lc;typeof window<"u"&&(window.__dmrunWorld={mount:lc});})();
//! Built-in procedural 32x32 pixel-art sprite library for DMRun World Studio 2.0.
//! Provides original, zero-dependency, lazy-initialized SS13-style pixel art
//! whenever no workspace `.dme`/`.dmi` asset is loaded (or a sheet fails to load).
