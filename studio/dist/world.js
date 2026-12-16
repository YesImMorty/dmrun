"use strict";(()=>{function ir(a){let e=a.trim();if(/^[a-z][a-z0-9+.-]+:\/\//i.test(e)&&!/^[a-z]:/i.test(e))return e;let i=e.replaceAll("\\","/").replace(/^\/\/\?\/UNC\//i,"//").replace(/^\/\/\?\/(?=[a-z]:\/)/i,"");return(i.startsWith("//")?"/":"")+i.replace(/\/{2,}/g,"/")}var ei=document.currentScript,{action:Xe,api:W,area:od,badge:ld,blankState:cd,btn:dd,buildApiUrl:ud,buildAtelierImageUrl:pd,copy:hd,demoImage:fd,el:p,field:Ke,form:pa,grid:nr,HttpError:bd,imports:md,input:te,modal:wi,mono:Je,muted:ke,numeric:hn,panel:gd,poll:vd,row:ti,run:rr,scoped:yd,segment:xd,select:ii,stack:wd,t:pn,toast:$,toggle:Sd,withBridgeToken:kd}=ei.services;function Ne(a,e={}){return e.signal?.aborted?Promise.resolve(!1):new Promise(i=>{let t=!1,n=u=>{t||(t=!0,i(u))},r=p("button","",e.cancelLabel||pn("cancel"));r.type="button",r.dataset.confirmCancel="true";let s=p("button",e.danger?"danger":"primary",e.confirmLabel||pn("confirm"));s.type="button",s.dataset.confirmOk="true";let o=p("p","confirm-modal-msg",a),c=p("div","row confirm-modal-actions",r,s),l=wi(e.title||"confirm",o,c);l.classList.add("confirm-modal"),l.dataset.confirmModal="true";let d=()=>{n(!1),l.open&&l.close()};e.signal?.addEventListener("abort",d,{once:!0}),r.onclick=()=>{n(!1),l.close()},s.onclick=()=>{n(!0),l.close()},l.addEventListener("cancel",()=>n(!1),{once:!0}),l.addEventListener("close",()=>{e.signal?.removeEventListener("abort",d),n(!1)},{once:!0}),(e.danger?r:s).focus()})}function ha(a){if(!a||a.length>1024)return;let e=/^list\s*\(([^()]*)\)$/i.exec(a.trim());if(!e)return;let i=e[1].split(",");if(![9,12,16,20].includes(i.length)||i.some(n=>!n.trim()))return;let t=i.map(Number);if(t.every(Number.isFinite))return t.length<=12?[t[0],t[1],t[2],0,t[3],t[4],t[5],0,t[6],t[7],t[8],0,0,0,0,1,t[9]??0,t[10]??0,t[11]??0,0]:(t.length===16&&t.push(0,0,0,0),t)}function fa(a,e){for(let i=0;i<a.length;i+=4){let t=a[i],n=a[i+1],r=a[i+2],s=a[i+3];for(let o=0;o<4;o++)a[i+o]=t*e[o]+n*e[o+4]+r*e[o+8]+s*e[o+12]+255*e[o+16]}}var ba=[2,1,4,8],ar=[2,1,4,8,6,10,5,9];function ma(a,e,i,t){return a+t*e+i}function ga(a,e,i,t){return{x:a%e*i,y:Math.floor(a/e)*t,width:i,height:t}}var Po="__builtin__/",We="__builtin__/turfs",fe="__builtin__/objs",Dt="__builtin__/pipes",Si="__builtin__/mobs";var va={black:"#1a1e24",white:"#e8eef5",red:"#e05252",crimson:"#dc2646",green:"#3dd67a",lime:"#5ce668",blue:"#4a9eff",cyan:"#4cc9f0",aqua:"#4cc9f0",yellow:"#f2c94c",gold:"#f2c94c",orange:"#f2943c",amber:"#e6a832",purple:"#a66cff",violet:"#a66cff",pink:"#f279b8",magenta:"#e65cd0",teal:"#2ca6a4",gray:"#8a96a6",grey:"#8a96a6",silver:"#b8c4d2",brown:"#9e6d47"},ya={NORTH:1,SOUTH:2,EAST:4,WEST:8,NORTHEAST:5,SOUTHEAST:6,NORTHWEST:9,SOUTHWEST:10},To=new Set([1,2,4,5,6,8,9,10]),Pa=["space","floor_iron","floor_dark","floor_white","floor_plating","floor_engine","floor_hazard","floor_catwalk",...Array.from({length:16},(a,e)=>`wall-${e}`),...Array.from({length:16},(a,e)=>`rwall-${e}`)],Ta=["grille","window","window_reinforced","window_spawner","lattice","catwalk","airlock","airlock_command","airlock_engineering","airlock_medical","airlock_security","airlock_external","airlock_glass","airlock_command_glass","airlock_engineering_glass","airlock_medical_glass","airlock_security_glass","airlock_external_glass","firedoor","computer","computer_comms","computer_crew","computer_sec","computer_eng","chair","chair_office",...Array.from({length:16},(a,e)=>`table-${e}`),"light","closet","closet_command","closet_engineering","closet_medical","closet_security","crate","apc","airalarm","firealarm","vending","bed","smes","power_terminal","vent_pump","vent_scrubber","disposal_bin","decal_hazard","decal_blue","decal_teal","decal_red","decal_amber","landmark","landmark_start","spawner"],Ca=["human","human_command","human_medical","human_eng","human_sec"],Co=new Set(Pa),Lo=new Set(Ta),_o=new Set(Ca),ni=new Map;function lt(a){return typeof a=="string"&&a.startsWith(Po)}function La(a,e){return lt(a)?a===We?Co.has(e)||e.startsWith("space:"):a===fe?Lo.has(e):a===Dt?e.startsWith("cable:")||e.startsWith("pipe:")||e.startsWith("disposal:"):a===Si?_o.has(e):!1:!1}function _a(a){if(a===We)return[...Pa];if(a===fe)return[...Ta];if(a===Si)return[...Ca];if(a===Dt)return["cable:4-8:#f2c94c","pipe:supply:smart:4","pipe:scrubbers:smart:2","disposal:segment"]}function Ea(a){let e=(a||"").toLowerCase();if(e){if(e==="/turf/closed/wall"||e.startsWith("/turf/closed/wall/")||/^\/turf\/.*\/wall(\/|$)/.test(e)){let t=e.includes("r_wall")||e.includes("reinforced")||e.includes("plastitanium")||e.includes("titanium")||e.includes("vault")?"rwall":"wall";return{kind:"turf",smoothing_flags:1,base_icon_state:t,icon_state:`${t}-0`,smoothing_groups:["builtin_wall"],can_smooth_with:["builtin_wall","builtin_wall_neighbor"]}}if(/^\/obj\/machinery\/door\/(airlock|firedoor)(\/|$)/.test(e)||/^\/obj\/structure\/window\/(reinforced\/)?fulltile(\/|$)/.test(e)||/^\/obj\/effect\/spawner\/structure\/window(\/|$)/.test(e))return{kind:"obj",smoothing_groups:["builtin_wall_neighbor"]};if(/^\/obj\/structure\/table(\/|$)/.test(e))return{kind:"obj",smoothing_flags:1,base_icon_state:"table",icon_state:"table-0",smoothing_groups:["builtin_table"],can_smooth_with:["builtin_table"]}}}function Aa(a){if(!a)return null;let e=a.trim();return!e||e==="null"?null:e.length>=2&&(e.startsWith('"')&&e.endsWith('"')||e.startsWith("'")&&e.endsWith("'"))?e.slice(1,-1).replace(/\\(["'\\])/g,"$1"):e}function ot(a){if(!a)return;let e=a.trim();if(!e||e==="null")return;let i=Number(e);return Number.isFinite(i)?i:void 0}function Eo(a){if(!a)return;let e=a.trim(),i=e.toUpperCase();if(i in ya)return ya[i];let t=Number(e);return Number.isInteger(t)&&To.has(t)?t:void 0}function Ia(a){return a<0?0:a>1?1:a}function Ao(a){return a<0?0:a>255?255:Math.round(a)}function ki(a){if(!a)return null;let e=Aa(a);if(!e)return null;let i=e.trim().toLowerCase();if(!i||i==="null"||i==="none")return null;if(i in va)return ki(va[i]);if(i.startsWith("#")){let t=i.slice(1);if(t.length===3&&/^[0-9a-f]{3}$/.test(t))return[parseInt(t[0],16)*17,parseInt(t[1],16)*17,parseInt(t[2],16)*17];if((t.length===6||t.length===8)&&/^[0-9a-f]+$/.test(t))return[parseInt(t.slice(0,2),16),parseInt(t.slice(2,4),16),parseInt(t.slice(4,6),16)]}return null}function or(a,e,i){let t=n=>Ao(n).toString(16).padStart(2,"0");return`#${t(a)}${t(e)}${t(i)}`}function xa(a,e){let i=ki(a);return i?or(i[0],i[1],i[2]):e}function Ra(a,e){let i=ki(a)??[180,180,180];return or(i[0]*e,i[1]*e,i[2]*e)}function Da(a,e){let i=ki(a)??[180,180,180];return or(i[0]+(255-i[0])*e,i[1]+(255-i[1])*e,i[2]+(255-i[2])*e)}function Io(a,e){let i=e!==void 0&&Number.isFinite(e)?Ia(e/255):1,t=ki(a);return t?[t[0]/255,t[1]/255,t[2]/255,i]:[1,1,1,i]}function fn(a){if(/\/directional\/north(\/|$)/.test(a))return 1;if(/\/directional\/south(\/|$)/.test(a))return 2;if(/\/directional\/east(\/|$)/.test(a))return 4;if(/\/directional\/west(\/|$)/.test(a))return 8}function Ye(a){return a===1||a===2||a===4||a===8?a:a&2?2:a&1?1:a&4?4:a&8?8:2}function za(a){let e=(a.path||"").trim();if(!e)return;let i=e.toLowerCase();if(a.kind==="area"||i==="/area"||i.startsWith("/area/"))return;let t=null,n,r,s,o,c,l=0,d=0,u=0,h=0,m=0,w;if(a.vars&&a.vars.length>0)for(let g=0;g<a.vars.length;g++){let{key:C,value:y}=a.vars[g];switch(C){case"icon_state":t=Aa(y);break;case"dir":{let M=Eo(y);M!==void 0&&(n=M);break}case"color":r=y.trim()==="null"?null:y;break;case"alpha":{let M=ot(y);M!==void 0&&(s=M);break}case"layer":{let M=ot(y);M!==void 0&&(o=M);break}case"plane":{let M=ot(y);M!==void 0&&(c=M);break}case"pixel_x":{let M=ot(y);M!==void 0&&(l=M);break}case"pixel_y":{let M=ot(y);M!==void 0&&(d=M);break}case"pixel_w":{let M=ot(y);M!==void 0&&(u=M);break}case"pixel_z":{let M=ot(y);M!==void 0&&(h=M);break}case"invisibility":{let M=ot(y);M!==void 0&&(m=M);break}case"piping_layer":{let M=ot(y);M!==void 0&&Number.isInteger(M)&&M>=1&&M<=5&&(w=M);break}default:break}}let x=s!==void 0&&Number.isFinite(s)?Ia(s/255):1,k=(g,C,y,M,P=!1)=>({icon:g,state:C,dir:M??n??fn(i)??2,color:P?[1,1,1,x]:Io(r,s),layer:o??y,plane:c??0,pixelX:l+u,pixelY:d+h,invisibility:m,gagsConfig:null,gagsColors:null});if(a.kind==="turf"||i==="/turf"||i.startsWith("/turf/")){if(i.includes("space")||i.includes("openspace")||i.includes("open_space")){let g=t&&t.trim()?`space:${t.trim()}`:"space";return k(We,g,2,2)}if(i.includes("/closed/")||i.includes("wall")){let g=i.includes("r_wall")||i.includes("reinforced")||i.includes("plastitanium")||i.includes("titanium")||i.includes("vault");return k(We,g?"rwall-0":"wall-0",2,2)}return i.includes("plating")?k(We,"floor_plating",2,2):i.includes("catwalk")?k(We,"floor_catwalk",2,2):i.includes("hazard")?k(We,"floor_hazard",2,2):i.includes("engine")?k(We,"floor_engine",2,2):i.includes("white")||i.includes("medical")||i.includes("sterile")||i.includes("freezer")?k(We,"floor_white",2,2):i.includes("dark")||i.includes("blue")||i.includes("command")||i.includes("bridge")?k(We,"floor_dark",2,2):k(We,"floor_iron",2,2)}if(a.kind==="mob"||i==="/mob"||i.startsWith("/mob/")){let g="human";return i.includes("captain")||i.includes("command")||i.includes("hop")?g="human_command":i.includes("medical")||i.includes("doctor")||i.includes("cmo")?g="human_medical":i.includes("engineer")||i.includes("atmos")||i.includes("ce")?g="human_eng":(i.includes("security")||i.includes("officer")||i.includes("warden"))&&(g="human_sec"),k(Si,g,4)}if(i.includes("/effect/spawner/structure/window"))return k(fe,"window_spawner",3.2,2);if(i.includes("/effect/turf_decal")||i.includes("/effect/decal")){let g="decal_hazard";return i.includes("blue")||i.includes("command")?g="decal_blue":i.includes("green")||i.includes("teal")||i.includes("medical")?g="decal_teal":i.includes("red")||i.includes("sec")?g="decal_red":(i.includes("yellow")||i.includes("amber")||i.includes("delivery"))&&(g="decal_amber"),k(fe,g,2.04)}if(i.includes("/effect/landmark")){let g=i.includes("start")||i.includes("latejoin")||i.includes("spawn");return k(fe,g?"landmark_start":"landmark",10,2)}if(i.includes("/effect/spawner")||i.includes("/effect/mapping_helpers")||i.includes("/effect/abstract"))return k(fe,"spawner",10,2);if(/\/(cable|wire|wiring)(\/|$)/.test(i)){let g=t&&/^[0-9]+(?:-[0-9]+)*$/.test(t.trim())?t.trim():"4-8",C="#f2c94c";i.includes("/red")?C="#e05252":i.includes("/blue")?C="#4a9eff":i.includes("/green")?C="#3dd67a":i.includes("/orange")?C="#f2943c":i.includes("/cyan")?C="#4cc9f0":i.includes("/white")?C="#dce6f2":i.includes("/pink")&&(C="#f279b8");let y=xa(r,C);return k(Dt,`cable:${g}:${y}`,2.44,2,!0)}if(/\/(disposalpipe|disposal_pipe|disposal_pipes|disposals?\/pipe)/.test(i)){let g="segment";return i.includes("junction")?g="junction":i.includes("trunk")&&(g="trunk"),k(Dt,`disposal:${g}`,2.35)}if(i.includes("vent_pump"))return k(fe,"vent_pump",2.46);if(i.includes("vent_scrubber"))return k(fe,"vent_scrubber",2.46);if(/\/(atmospherics\/pipe|atmospherics\/components|pipes?)(\/|$)/.test(i)){let g=/(?:\/layer_?|[_-]l)([1-5])(?=\/|$)/i.exec(i),C=w??(g?Number(g[1]):i.includes("supply")?4:i.includes("scrub")?2:3),y="general";i.includes("supply")?y="supply":i.includes("scrub")?y="scrubbers":i.includes("fuel")||i.includes("orange")?y="orange":i.includes("yellow")?y="yellow":i.includes("cyan")?y="cyan":i.includes("blue")?y="blue":i.includes("red")?y="red":i.includes("green")?y="green":(i.includes("violet")||i.includes("purple"))&&(y="purple"),r&&(y=xa(r,"#74b88a"));let M="smart";return i.includes("/smart/")||(i.includes("manifold4w")?M="manifold4w":i.includes("manifold")?M="manifold":M="simple"),k(Dt,`pipe:${y}:${M}:${C}`,2.4+C*.004,n??2,!!r)}if(i.includes("firedoor")||i.includes("firelock"))return k(fe,"firedoor",3.12);if(i.includes("airlock")||i.includes("/door")){let g=i.includes("glass"),C="airlock";return i.includes("external")||i.includes("highsecurity")||i.includes("vault")?C="airlock_external":i.includes("command")||i.includes("bridge")?C="airlock_command":i.includes("engineering")||i.includes("atmos")?C="airlock_engineering":i.includes("medical")||i.includes("virology")||i.includes("medbay")?C="airlock_medical":(i.includes("security")||i.includes("brig"))&&(C="airlock_security"),g&&(C+="_glass"),k(fe,C,3.1)}if(i.includes("grille"))return k(fe,"grille",2.9,2);if(i.includes("window")){let g=i.includes("reinforced")||i.includes("plastitanium")||i.includes("fulltile");return k(fe,g?"window_reinforced":"window",3.2,2)}if(i.includes("lattice/catwalk"))return k(fe,"catwalk",2.2,2);if(i.includes("lattice"))return k(fe,"lattice",2.2,2);if(i.includes("computer")||i.includes("console")){let g="computer";return i.includes("communications")||i.includes("comms")?g="computer_comms":i.includes("crew")||i.includes("med_data")||i.includes("medical")?g="computer_crew":i.includes("security")||i.includes("sec_data")||i.includes("brig")?g="computer_sec":(i.includes("power")||i.includes("atmos")||i.includes("engine")||i.includes("solar"))&&(g="computer_eng"),k(fe,g,3.05)}if(i.includes("chair")||i.includes("stool")){let g=i.includes("office")||i.includes("comfy")||i.includes("captain");return k(fe,g?"chair_office":"chair",3.02)}if(i.includes("/table"))return k(fe,"table-0",3,2);if(/\/machinery\/light(\/|$)/.test(i)||i.endsWith("/light"))return k(fe,"light",3.3);if(i.includes("/closet/crate")||i.includes("/crate"))return k(fe,"crate",3.04,2);if(i.includes("/closet")||i.includes("/locker")){let g="closet";return i.includes("command")||i.includes("captain")?g="closet_command":i.includes("engineering")||i.includes("atmos")?g="closet_engineering":i.includes("medical")||i.includes("medbay")||i.includes("doctor")?g="closet_medical":(i.includes("security")||i.includes("warden")||i.includes("hos"))&&(g="closet_security"),k(fe,g,3.06,2)}if(i.includes("/power/apc")||i.endsWith("/apc"))return k(fe,"apc",3.3,n??fn(i)??1);if(i.includes("/power/smes")||i.endsWith("/smes"))return k(fe,"smes",3.06,2);if(i.includes("/power/terminal"))return k(fe,"power_terminal",2.45);if(i.includes("airalarm"))return k(fe,"airalarm",3.3,n??fn(i)??1);if(i.includes("firealarm"))return k(fe,"firealarm",3.3,n??fn(i)??1);if(i.includes("vending"))return k(fe,"vending",3.06,2);if(i.includes("/bed"))return k(fe,"bed",3.01,2);if(i.includes("/machinery/disposal"))return k(fe,"disposal_bin",3.05,2)}function ce(a,e=1){let i=(o,c,l,d,u)=>{if(l<=0||d<=0)return;a.fillStyle=u;let h=Math.round(o),m=Math.round(c),w=Math.round(l),x=Math.round(d);e===1?a.fillRect(h,m,w,x):e===4?a.fillRect(32-m-x,h,x,w):e===2?a.fillRect(32-h-w,32-m-x,w,x):a.fillRect(m,32-h-w,x,w)},t=(o,c,l)=>i(o,c,1,1,l),n=(o,c,l,d)=>i(o,c,l,1,d),r=(o,c,l,d)=>i(o,c,1,l,d);return{px:t,rect:i,hline:n,vline:r,box:(o,c,l,d,u)=>{n(o,c,l,u),n(o,c+d-1,l,u),r(o,c,d,u),r(o+l-1,c,d,u)}}}function Ro(a){let e=2166136261;for(let i=0;i<a.length;i++)e=Math.imul(e^a.charCodeAt(i),16777619);return e>>>0}function Do(a){let e=a>>>0;return()=>{e=e+1831565813>>>0;let i=Math.imul(e^e>>>15,1|e);return i=i+Math.imul(i^i>>>7,61|i)^i,((i^i>>>14)>>>0)/4294967296}}function zo(a,e){let i=ce(a);i.rect(0,0,32,32,"#080d18");let t=Do(Ro(e||"space")^2654435769);for(let s=0;s<14;s++){let o=Math.floor(t()*32),c=Math.floor(t()*32);i.px(o,c,s%2===0?"#0d1526":"#101b30")}let n=["#e8f2ff","#9fe3ff","#ffd694","#b8ccf2","#6ec5eb"],r=7;for(let s=0;s<r;s++){let o=2+Math.floor(t()*28),c=2+Math.floor(t()*28),l=n[Math.floor(t()*n.length)];if(i.px(o,c,l),s===0){let d="rgba(180, 224, 255, 0.38)";i.px(o-1,c,d),i.px(o+1,c,d),i.px(o,c-1,d),i.px(o,c+1,d),i.px(o,c,"#ffffff")}}}function Bo(a){let e=ce(a);e.rect(0,0,32,32,"#5b6470");for(let i=0;i<2;i++)for(let t=0;t<2;t++){let n=t*16,r=i*16,s=(t+i)%2===0?"#616b78":"#5c6673";e.rect(n+1,r+1,15,15,s),e.hline(n+1,r+1,14,"#727e8e"),e.vline(n+1,r+1,14,"#6c7787"),e.hline(n+2,r+15,14,"#4f5865"),e.vline(n+15,r+2,14,"#4f5865"),e.hline(n+4,r+5,6,"#677280"),e.hline(n+7,r+10,5,"#677280"),e.hline(n,r,16,"#3b434f"),e.vline(n,r,16,"#3b434f"),e.px(n+3,r+3,"#464f5c"),e.px(n+13,r+3,"#464f5c"),e.px(n+3,r+13,"#464f5c"),e.px(n+13,r+13,"#464f5c")}}function Vo(a){let e=ce(a);e.rect(0,0,32,32,"#3a4556");for(let i=0;i<2;i++)for(let t=0;t<2;t++){let n=t*16,r=i*16;e.rect(n+1,r+1,15,15,(t+i)%2===0?"#3c485a":"#374252"),e.hline(n+1,r+1,14,"#4a586e"),e.vline(n+1,r+1,14,"#455267"),e.hline(n+2,r+15,14,"#2f3847"),e.vline(n+15,r+2,14,"#2f3847"),e.hline(n,r,16,"#232a36"),e.vline(n,r,16,"#232a36")}e.hline(2,15,12,"#4d6d96"),e.hline(18,15,12,"#4d6d96"),e.vline(15,2,12,"#4d6d96"),e.vline(15,18,12,"#4d6d96"),e.rect(15,15,2,2,"#6389b8")}function jo(a){let e=ce(a);e.rect(0,0,32,32,"#cfd8e0");for(let i=0;i<2;i++)for(let t=0;t<2;t++){let n=t*16,r=i*16;e.rect(n+1,r+1,15,15,(t+i)%2===0?"#d5dfe7":"#cdd7e0"),e.hline(n+1,r+1,14,"#e6eef4"),e.vline(n+1,r+1,14,"#e0e9f0"),e.hline(n+2,r+15,14,"#b8c5d1"),e.vline(n+15,r+2,14,"#b8c5d1"),e.hline(n,r,16,"#9aaab8"),e.vline(n,r,16,"#9aaab8")}e.rect(15,15,2,2,"#879dae"),e.px(0,0,"#879dae")}function Oo(a){let e=ce(a);e.rect(0,0,32,32,"#3c434d"),e.box(0,0,32,32,"#252a32"),e.hline(1,1,30,"#4c5562"),e.vline(1,1,30,"#48515d"),e.hline(1,30,30,"#2f353e"),e.vline(30,1,30,"#2f353e"),e.hline(2,16,28,"#292f38"),e.hline(2,17,28,"#47505c"),e.vline(16,2,28,"#292f38"),e.vline(17,2,28,"#47505c");for(let t=4;t<28;t++)t>13&&t<19||(e.px(t,t,"#2c323b"),e.px(t+1,t,"#48515e"));let i=[[3,3],[27,3],[3,27],[27,27],[13,3],[19,3],[13,27],[19,27],[3,13],[3,19],[27,13],[27,19]];for(let[t,n]of i)e.px(t,n,"#22272f"),e.px(t+1,n+1,"#596370")}function $o(a){let e=ce(a);e.rect(0,0,32,32,"#3d444f"),e.box(0,0,32,32,"#252a32");for(let i=1;i<7;i++)for(let t=1;t<31;t++){let n=t+i>>2&1;e.px(t,i,n===0?"#d9a226":"#242830"),e.px(t,31-i,n===0?"#d9a226":"#242830")}e.hline(1,7,30,"#232830"),e.hline(1,24,30,"#232830"),e.rect(2,8,28,16,"#49525f"),e.hline(2,8,28,"#5d6878"),e.hline(2,23,28,"#38404b"),e.px(4,10,"#2c323c"),e.px(27,10,"#2c323c"),e.px(4,21,"#2c323c"),e.px(27,21,"#2c323c")}function Ho(a){let e=ce(a);e.rect(0,0,32,32,"#363d47"),e.box(0,0,32,32,"#22272e");for(let i=4;i<=26;i+=6)for(let t=4;t<=24;t+=8)e.rect(t,i,5,3,"#1f242c"),e.hline(t,i+3,5,"#505a68");e.rect(1,1,5,2,"#d49b28"),e.rect(26,1,5,2,"#d49b28"),e.rect(1,29,5,2,"#d49b28"),e.rect(26,29,5,2,"#d49b28")}function wa(a,e){let i=ce(a);e||i.rect(0,0,32,32,"#19202a"),i.box(0,0,32,32,"#2c3440"),i.box(1,1,30,30,"#647080"),i.hline(1,1,30,"#8391a3"),i.vline(1,1,30,"#7a8799");for(let t=5;t<28;t+=4)i.vline(t,2,28,"#4c5766"),i.vline(t+1,2,28,"#768394");for(let t=5;t<28;t+=4)i.hline(2,t,28,"#4c5766"),i.hline(2,t+1,28,"#768394");i.rect(2,15,28,2,"#5b6778"),i.rect(15,2,2,28,"#5b6778");for(let[t,n]of[[2,2],[28,2],[2,28],[28,28]])i.rect(t,n,2,2,"#98a6b8")}function No(a,e,i){let t=ce(a),n=(e&1)!==0,r=(e&2)!==0,s=(e&4)!==0,o=(e&8)!==0;if(!i){t.rect(0,0,32,32,"#7e8b9b");let y=n?0:4,M=r?32:24,P=o?0:4,_=s?32:28;if(t.rect(P,y,_-P,M-y,"#7e8b9b"),_-P>=12&&M-y>=12&&(t.box(P+3,y+3,_-P-6,M-y-6,"#6d7a8a"),t.hline(P+4,y+4,_-P-8,"#8c99aa")),t.hline(P,12,_-P,"#738090"),t.vline(16,y,M-y,"#738090"),o||(t.rect(0,0,2,32,"#242b36"),t.rect(2,n?0:2,2,r?32-(n?0:2):28-(n?0:2),"#98a6b8")),s||(t.rect(30,0,2,32,"#242b36"),t.rect(28,n?0:2,2,r?32-(n?0:2):28-(n?0:2),"#546070")),n||(t.rect(0,0,32,2,"#242b36"),t.rect(o?0:2,2,(s?32:30)-(o?0:2),2,"#a4b3c4"),t.hline(o?0:3,4,(s?32:29)-(o?0:3),"#8b98a8")),!r){let S=o?0:2,L=(s?32:30)-S;t.hline(S,23,L,"#627082"),t.rect(S,24,L,6,"#546070");for(let E=6;E<=26;E+=6)E>S+1&&E<S+L-2&&(t.vline(E,24,6,"#465160"),t.vline(E+1,24,6,"#5e6b7c"));t.rect(0,30,32,2,"#242b36"),o||t.rect(0,24,2,8,"#242b36"),s||t.rect(30,24,2,8,"#242b36")}!n&&!o&&(t.px(5,5,"#4a5564"),t.px(6,6,"#9aa8ba")),!n&&!s&&(t.px(26,5,"#4a5564"),t.px(25,6,"#9aa8ba")),!r&&!o&&(t.px(5,20,"#4a5564"),t.px(6,21,"#9aa8ba")),!r&&!s&&(t.px(26,20,"#4a5564"),t.px(25,21,"#9aa8ba"));return}t.rect(0,0,32,32,"#8e99a8");let c=n?0:4,l=r?32:24,d=o?0:4,u=s?32:28,h=Math.max(4,d+2),m=Math.max(4,c+1),w=Math.min(28,u-2),x=Math.min(24,l-2),k=w-h,g=x-m;if(k>=8&&g>=8){t.rect(h,m,k,g,"#626d7d"),t.box(h,m,k,g,"#333c4a");let y=Math.max(k,g)-2;for(let _=0;_<y;_++){let S=h+1+Math.floor(_*(k-3)/Math.max(1,y-1)),L=m+1+Math.floor(_*(g-3)/Math.max(1,y-1)),E=x-2-Math.floor(_*(g-3)/Math.max(1,y-1));t.rect(S,L,2,2,"#394352"),t.px(S,L,"#9aa6b5"),t.rect(S,E,2,2,"#394352"),t.px(S,E,"#9aa6b5")}let M=Math.floor((h+w)/2)-2,P=Math.floor((m+x)/2)-2;t.rect(M,P,4,4,"#7a8696"),t.box(M,P,4,4,"#2f3745"),t.px(M+1,P+1,"#b4c0cf")}if(n&&(t.rect(13,0,6,m+1,"#6f7b8c"),t.vline(13,0,m+1,"#333c4a"),t.vline(18,0,m+1,"#333c4a"),t.vline(14,0,m,"#a6b3c2")),r&&(t.rect(13,x-1,6,33-x,"#6f7b8c"),t.vline(13,x-1,33-x,"#333c4a"),t.vline(18,x-1,33-x,"#333c4a"),t.vline(14,x,32-x,"#a6b3c2")),o&&(t.rect(0,11,h+1,6,"#6f7b8c"),t.hline(0,11,h+1,"#333c4a"),t.hline(0,16,h+1,"#333c4a"),t.hline(0,12,h,"#a6b3c2")),s&&(t.rect(w-1,11,33-w,6,"#6f7b8c"),t.hline(w-1,11,33-w,"#333c4a"),t.hline(w-1,16,33-w,"#333c4a"),t.hline(w,12,32-w,"#a6b3c2")),o||(t.rect(0,0,2,32,"#1c222b"),t.rect(2,n?0:2,2,r?32-(n?0:2):28-(n?0:2),"#aebacc"),t.vline(4,n?0:4,(r?32:24)-(n?0:4),"#465060")),s||(t.rect(30,0,2,32,"#1c222b"),t.rect(28,n?0:2,2,r?32-(n?0:2):28-(n?0:2),"#586475"),t.vline(27,n?0:4,(r?32:24)-(n?0:4),"#38414f")),n||(t.rect(0,0,32,2,"#1c222b"),t.rect(o?0:2,2,(s?32:30)-(o?0:2),2,"#b8c4d4"),t.hline(o?0:4,4,(s?32:28)-(o?0:4),"#465060")),!r){let y=o?0:2,M=(s?32:30)-y;t.hline(y,23,M,"#333c4a"),t.rect(y,24,M,6,"#495364"),t.hline(y,24,M,"#6b788a");for(let P=8;P<=24;P+=8)P>y+1&&P<y+M-2&&(t.vline(P,24,6,"#28303b"),t.vline(P+1,24,6,"#657285"));t.rect(0,30,32,2,"#1c222b"),o||t.rect(0,24,2,8,"#1c222b"),s||t.rect(30,24,2,8,"#1c222b")}let C=[[3,3],[27,3],[3,21],[27,21]];for(let[y,M]of C)t.rect(y,M,2,2,"#28303d"),t.px(y,M,"#c6d2e0")}function Ba(a){let e=ce(a);e.box(1,1,30,30,"#2f3844"),e.box(2,2,28,28,"#7c8896");for(let i=7;i<=25;i+=6)e.vline(i,2,28,"#333d4a"),e.vline(i+1,2,28,"#8a96a6"),e.hline(2,i,28,"#333d4a"),e.hline(2,i+1,28,"#8a96a6");for(let i=7;i<=25;i+=6)for(let t=7;t<=25;t+=6)e.px(t+1,i+1,"#bcc8d6")}function Wo(a){let e=ce(a);e.rect(0,14,32,4,"#38424f"),e.hline(0,15,32,"#7e8c9e"),e.hline(0,17,32,"#242a33"),e.rect(14,0,4,32,"#38424f"),e.vline(15,0,32,"#7e8c9e"),e.vline(17,0,32,"#242a33");for(let i=3;i<14;i++)e.px(i,i,"#5c6878"),e.px(31-i,i,"#5c6878"),e.px(i,31-i,"#5c6878"),e.px(31-i,31-i,"#5c6878");e.rect(13,13,6,6,"#4d5866"),e.box(13,13,6,6,"#242a33"),e.px(15,15,"#a4b2c4")}function sr(a,e,i=!1){i&&Ba(a);let t=ce(a),n=e?"rgba(110, 210, 245, 0.52)":"rgba(130, 224, 252, 0.44)";t.rect(2,2,28,28,n),t.box(3,3,26,26,"rgba(165, 238, 255, 0.55)");for(let r=0;r<9;r++)t.px(6+r,14-r,"rgba(245, 253, 255, 0.78)"),t.px(7+r,14-r,"rgba(245, 253, 255, 0.42)");for(let r=0;r<6;r++)t.px(16+r,24-r,"rgba(235, 250, 255, 0.62)");for(let r=0;r<4;r++)t.px(11+r,20-r,"rgba(255, 255, 255, 0.48)");if(e){t.box(0,0,32,32,"#242c38"),t.box(1,1,30,30,"#68778a"),t.hline(1,1,30,"#97a6b8"),t.vline(1,1,30,"#8c9bad"),t.box(2,2,28,28,"#364150");for(let[r,s]of[[1,1],[27,1],[1,27],[27,27]])t.rect(r,s,4,4,"#586678"),t.box(r,s,4,4,"#242c38"),t.px(r+1,s+1,"#aebcc9")}else t.box(0,0,32,32,"#354556"),t.box(1,1,30,30,"#8ad6f2")}var Sa={airlock:{panel:"#7a8796",panelHi:"#9aa7b8",panelLo:"#566170",stripe:"#495463",led:"#3de678"},airlock_command:{panel:"#2d64b8",panelHi:"#4884de",panelLo:"#1e4582",stripe:"#e0b84c",led:"#3de678"},airlock_engineering:{panel:"#d49b28",panelHi:"#edb947",panelLo:"#966b14",stripe:"#2d333d",led:"#3de678"},airlock_medical:{panel:"#dce6ee",panelHi:"#f2f7fa",panelLo:"#b2c2d0",stripe:"#2ca6a4",led:"#3de678",medicalCross:!0},airlock_security:{panel:"#b83238",panelHi:"#da4d54",panelLo:"#7d1d22",stripe:"#2d333d",led:"#ffaa33"},airlock_external:{panel:"#3f4754",panelHi:"#5c6676",panelLo:"#2a303a",stripe:"#e6b32e",led:"#ff5c5c",hazard:!0}};function Fo(a,e,i){let t=e.endsWith("_glass"),n=t?e.slice(0,-6):e,r=Sa[n]??Sa.airlock,o=ce(a,i===4||i===8?4:1);if(o.rect(0,0,32,32,"#222933"),o.rect(1,1,30,30,"#4b5564"),o.rect(1,1,4,30,"#626e7f"),o.vline(1,1,30,"#8391a3"),o.rect(27,1,4,30,"#4d5866"),o.vline(30,1,30,"#2f3742"),o.rect(5,1,22,3,"#363f4c"),o.rect(5,28,22,3,"#363f4c"),o.rect(5,4,10,24,r.panel),o.rect(17,4,10,24,r.panel),o.hline(5,4,10,r.panelHi),o.vline(5,4,24,r.panelHi),o.hline(17,4,10,r.panelHi),o.vline(17,4,24,r.panelHi),o.hline(5,27,10,r.panelLo),o.vline(14,4,24,r.panelLo),o.hline(17,27,10,r.panelLo),o.vline(26,4,24,r.panelLo),r.hazard)for(let c=5;c<=8;c++)for(let l=6;l<=25;l++){if(l===15||l===16)continue;let d=l+c>>2&1;o.px(l,c,d===0?"#e6b32e":"#1e232b"),o.px(l,31-c,d===0?"#e6b32e":"#1e232b")}else o.rect(6,6,8,3,r.stripe),o.rect(18,6,8,3,r.stripe),o.rect(6,23,8,3,r.stripe),o.rect(18,23,8,3,r.stripe);t?(o.rect(7,10,6,12,"rgba(110, 212, 245, 0.72)"),o.rect(19,10,6,12,"rgba(110, 212, 245, 0.72)"),o.box(6,9,8,14,"#2b3542"),o.box(18,9,8,14,"#2b3542"),o.px(8,12,"#e8faff"),o.px(9,11,"#e8faff"),o.px(20,12,"#e8faff"),o.px(21,11,"#e8faff")):r.medicalCross?(o.rect(11,14,10,4,"#2ca6a4"),o.rect(14,11,4,10,"#2ca6a4")):(o.box(7,11,6,10,r.panelLo),o.box(19,11,6,10,r.panelLo)),o.rect(15,3,2,26,"#1a2029"),o.rect(15,13,2,6,r.led),o.px(15,14,"#d6ffe4"),o.rect(2,14,2,4,r.led),o.rect(28,14,2,4,r.led)}function Zo(a,e){let t=ce(a,e===4||e===8?4:1);t.box(0,0,32,32,"#24191b"),t.rect(1,1,30,5,"#b83832"),t.rect(1,26,30,5,"#b83832"),t.rect(1,1,4,30,"#992c27"),t.rect(27,1,4,30,"#992c27"),t.rect(5,6,22,4,"#5d6672"),t.rect(5,22,22,4,"#5d6672"),t.hline(5,6,22,"#e6b32e"),t.hline(5,25,22,"#e6b32e"),t.rect(2,14,2,4,"#ff6b35"),t.rect(28,14,2,4,"#ff6b35")}var ka={computer:{bg:"#10323c",fg:"#46d8d0",hi:"#a8fff8",led:"#3de678"},computer_comms:{bg:"#0e2f56",fg:"#48c9ff",hi:"#b8f0ff",led:"#48c9ff"},computer_crew:{bg:"#0d3824",fg:"#3df288",hi:"#b5ffd4",led:"#3df288"},computer_sec:{bg:"#42141a",fg:"#ff5c66",hi:"#ffb8bd",led:"#ff5c66"},computer_eng:{bg:"#3b290c",fg:"#ffc845",hi:"#fff0b3",led:"#ffc845"}};function Uo(a,e,i){let t=ce(a),n=Ye(i),r=ka[e]??ka.computer;if(t.rect(4,26,24,4,"rgba(8, 12, 20, 0.42)"),n===2){t.rect(4,3,24,25,"#1d232c"),t.rect(5,4,22,5,"#8390a1"),t.hline(5,4,22,"#a3b0c2"),t.rect(5,9,22,12,"#39424f"),t.rect(6,10,20,10,"#19202a"),t.rect(7,11,18,8,r.bg),e==="computer_crew"?(t.hline(8,15,3,r.fg),t.px(11,14,r.hi),t.px(12,12,r.hi),t.px(13,16,r.fg),t.px(14,15,r.fg),t.hline(15,15,4,r.fg),t.px(19,13,r.hi),t.px(20,16,r.fg),t.hline(21,15,3,r.fg),t.hline(8,12,4,"#24a85a"),t.hline(8,17,10,"#24a85a")):e==="computer_comms"?(t.hline(8,12,16,r.hi),t.hline(8,14,11,r.fg),t.hline(8,16,14,r.fg),t.rect(21,14,3,4,r.hi)):(t.hline(8,12,12,r.hi),t.hline(8,14,15,r.fg),t.hline(8,16,9,r.fg),t.hline(8,18,13,r.fg)),t.rect(5,21,22,6,"#677485"),t.hline(5,21,22,"#8794a6");for(let s=7;s<=21;s+=2)t.px(s,23,"#2b333f"),t.px(s,25,"#2b333f");t.px(24,23,r.led),t.px(24,25,"#ff5c5c")}else if(n===1){t.rect(4,3,24,25,"#1d232c"),t.rect(5,4,22,3,r.fg),t.rect(5,7,22,20,"#6c7888"),t.hline(5,7,22,"#92a0b2"),t.rect(7,10,18,13,"#546070");for(let s=12;s<=20;s+=2)t.hline(9,s,14,"#2b333f");t.rect(5,24,22,3,"#495463")}else if(n===4){t.rect(4,4,24,24,"#1d232c"),t.rect(5,5,13,22,"#738091"),t.hline(5,5,13,"#99a7b8"),t.vline(5,5,22,"#8c99ab");for(let s=9;s<=21;s+=3)t.hline(7,s,7,"#4b5666");t.rect(18,7,5,18,"#252d38"),t.rect(19,9,4,14,r.bg),t.vline(20,10,12,r.fg),t.vline(21,11,8,r.hi),t.rect(23,8,4,16,"#667384");for(let s=10;s<=21;s+=2)t.px(25,s,"#2b333f");t.px(25,23,r.led)}else{t.rect(4,4,24,24,"#1d232c"),t.rect(14,5,13,22,"#738091"),t.hline(14,5,13,"#99a7b8");for(let s=9;s<=21;s+=3)t.hline(18,s,7,"#4b5666");t.rect(9,7,5,18,"#252d38"),t.rect(9,9,4,14,r.bg),t.vline(11,10,12,r.fg),t.vline(10,11,8,r.hi),t.rect(5,8,4,16,"#667384");for(let s=10;s<=21;s+=2)t.px(6,s,"#2b333f");t.px(6,23,r.led)}}function Go(a,e,i){let t=ce(a),n=Ye(i),r=e?"#35537a":"#515f70",s=e?"#4b71a3":"#6c7c91",o=e?"#233956":"#3a4554",c=e?"#2a313c":"#8896a8",l="#1a2029";t.rect(8,24,16,4,"rgba(8, 12, 20, 0.38)"),e?(t.rect(8,22,3,3,"#272e38"),t.rect(21,22,3,3,"#272e38"),t.rect(14,24,4,3,"#272e38"),t.rect(10,21,12,2,"#4b5563")):(t.rect(9,21,2,6,"#626e7e"),t.rect(21,21,2,6,"#626e7e"),t.px(9,26,l),t.px(21,26,l)),t.rect(8,11,16,12,l),t.rect(9,12,14,10,r),t.hline(9,12,14,s),t.hline(9,21,14,o),e&&(n===1||n===2?(t.rect(6,12,3,10,l),t.rect(7,13,1,8,"#4b5769"),t.rect(23,12,3,10,l),t.rect(24,13,1,8,"#4b5769")):(t.rect(10,9,12,3,l),t.rect(11,10,10,1,"#4b5769"),t.rect(10,21,12,3,l),t.rect(11,22,10,1,"#4b5769"))),n===1?(t.rect(8,18,16,6,l),t.rect(9,19,14,4,o),t.hline(9,19,14,s),t.hline(10,22,12,c)):n===2?(t.rect(8,5,16,8,l),t.rect(9,6,14,6,r),t.hline(9,6,14,s),t.hline(9,11,14,o),e&&t.rect(12,4,8,3,s)):n===4?(t.rect(6,7,6,16,l),t.rect(7,8,4,14,r),t.vline(7,8,14,s),t.vline(10,8,14,o)):(t.rect(20,7,6,16,l),t.rect(21,8,4,14,r),t.vline(21,8,14,s),t.vline(24,8,14,o))}function Xo(a,e){let i=ce(a),t=(e&1)!==0,n=(e&2)!==0,r=(e&4)!==0,s=(e&8)!==0,o=s?0:2,c=r?32:30,l=t?0:3,d=n?32:25;n||(i.rect(o+1,28,c-o-2,3,"rgba(8, 12, 20, 0.36)"),s||(i.rect(o+1,25,3,5,"#242c36"),i.vline(o+2,25,4,"#6f7d8f")),r||(i.rect(c-4,25,3,5,"#242c36"),i.vline(c-3,25,4,"#6f7d8f"))),i.rect(o,l,c-o,d-l,"#99a7b7"),i.hline(o+3,Math.min(d-4,l+5),Math.max(0,c-o-6),"#a6b4c4"),i.hline(o+4,Math.min(d-3,l+11),Math.max(0,c-o-9),"#8f9dad"),t||(i.hline(o,l,c-o,"#242c36"),i.hline(s?0:o+1,l+1,(r?32:c-1)-(s?0:o+1),"#c4d0de")),s||(i.vline(o,l,d-l,"#242c36"),i.vline(o+1,t?0:l+1,(n?32:d-1)-(t?0:l+1),"#b5c2d1")),r||(i.vline(c-1,l,d-l,"#242c36"),i.vline(c-2,t?0:l+1,(n?32:d-1)-(t?0:l+1),"#758394")),n||(i.hline(o+(s?0:1),d-3,c-o-(s?0:1)-(r?0:1),"#728091"),i.rect(o,d-2,c-o,2,"#596575"),i.hline(o,d,c-o,"#242c36"),s||i.vline(o,d-2,3,"#242c36"),r||i.vline(c-1,d-2,3,"#242c36"))}function Yo(a,e){let i=ce(a,Ye(e));i.rect(6,2,20,8,"rgba(255, 244, 184, 0.22)"),i.rect(8,3,16,5,"rgba(255, 248, 204, 0.34)"),i.rect(7,0,18,5,"#252c36"),i.rect(8,0,3,4,"#677586"),i.rect(21,0,3,4,"#677586"),i.rect(10,1,12,3,"#fff4b8"),i.hline(11,2,10,"#ffffff")}function qo(a,e){let i=ce(a,Ye(e));i.rect(7,1,18,14,"#1d232c"),i.rect(8,2,16,12,"#808d9e"),i.hline(8,2,16,"#a6b3c4"),i.hline(8,13,16,"#576373"),i.rect(10,4,12,5,"#1d2733"),i.rect(11,5,2,2,"#3de678"),i.rect(15,5,2,2,"#4ab8ff"),i.rect(19,5,2,2,"#ffd24a"),i.rect(10,10,8,2,"#394452"),i.rect(19,10,3,2,"#3de678")}function Ko(a,e){let i=ce(a,Ye(e));i.rect(9,1,14,11,"#1d232c"),i.rect(10,2,12,9,"#9aa8b8"),i.rect(11,4,10,4,"#153242"),i.hline(12,5,8,"#4cc9f0"),i.px(12,9,"#3de678"),i.px(15,9,"#4cc9f0")}function Jo(a,e){let i=ce(a,Ye(e));i.rect(10,1,12,11,"#261518"),i.rect(11,2,10,9,"#c4353c"),i.rect(13,4,6,5,"#e6eef5"),i.hline(14,6,4,"#c4353c"),i.px(18,3,"#ffd24a")}function Qo(a,e){let i=ce(a),t="#7b8899",n="#9aa7b8",r="#556170",s="#475261",o="#3de678";e==="closet_medical"?(t="#dce6ee",n="#f2f7fa",r="#adbcc9",s="#2ca6a4"):e==="closet_command"?(t="#2f5da8",n="#487ed1",r="#1f3f75",s="#e0b84c"):e==="closet_engineering"?(t="#c99224",n="#e8b446",r="#8c6211",s="#2f3540"):e==="closet_security"&&(t="#ad3036",n="#d44a50",r="#731c20",s="#2d333d",o="#ffaa33"),i.rect(5,27,22,3,"rgba(8, 12, 20, 0.42)"),i.rect(6,3,20,26,"#1b212a"),i.rect(7,4,18,24,t),i.hline(7,4,18,n),i.vline(7,4,24,n),i.hline(7,27,18,r),i.vline(24,4,24,r),i.hline(10,7,12,r),i.hline(10,9,12,r),i.hline(10,11,12,r),i.rect(7,14,18,3,s),i.vline(21,5,22,r),i.rect(19,18,2,5,"#dce6f2"),i.px(19,18,"#ffffff"),i.rect(10,19,2,2,o)}function el(a){let e=ce(a);e.rect(4,26,24,3,"rgba(8, 12, 20, 0.42)"),e.rect(4,6,24,22,"#1c222b"),e.rect(5,7,22,20,"#6d7a8a"),e.hline(5,7,22,"#92a0b2"),e.rect(7,10,18,14,"#546070"),e.hline(7,14,18,"#3e4856"),e.hline(7,19,18,"#3e4856"),e.rect(13,12,6,3,"#d9a226")}function tl(a){let e=ce(a);e.rect(4,27,24,3,"rgba(8, 12, 20, 0.42)"),e.rect(5,2,22,27,"#1a2029"),e.rect(6,3,20,25,"#3b5678"),e.hline(6,3,20,"#5e82ad"),e.rect(8,5,16,3,"#4cc9f0"),e.hline(9,6,14,"#d4f7ff"),e.rect(7,9,13,12,"#152536"),e.box(7,9,13,12,"#24364a");let i=[["#ff5c66","#ffd24a","#4cc9f0","#3de678"],["#4cc9f0","#ff9442","#e8eef5","#ff5c66"],["#3de678","#ffd24a","#a66cff","#4cc9f0"]];for(let t=0;t<3;t++){let n=10+t*4;e.hline(8,n+2,11,"#4e6278");for(let r=0;r<4;r++)e.rect(8+r*3,n,2,2,i[t][r])}e.rect(21,9,4,12,"#263447"),e.px(22,11,"#3de678"),e.px(22,13,"#ffd24a"),e.rect(22,16,2,3,"#8a99ad"),e.rect(8,23,12,4,"#1c2430"),e.hline(9,24,10,"#4e5d70")}function il(a){let e=ce(a);e.rect(5,27,22,3,"rgba(8, 12, 20, 0.36)"),e.rect(5,3,22,25,"#1e252e"),e.rect(6,4,20,23,"#8a96a6"),e.hline(6,4,20,"#aebbc9"),e.rect(7,6,18,20,"#e6eef5"),e.rect(9,7,14,5,"#ffffff"),e.hline(9,11,14,"#c0cedb"),e.box(8,6,16,6,"#c8d5e2"),e.rect(7,13,18,13,"#2f7e9c"),e.hline(7,13,18,"#d4e2ec"),e.hline(7,14,18,"#47a3c4"),e.hline(7,24,18,"#215c73"),e.vline(24,14,12,"#215c73"),e.rect(6,25,20,2,"#6c7888")}function nl(a){let e=ce(a);e.rect(3,27,26,3,"rgba(8, 12, 20, 0.44)"),e.rect(3,3,26,25,"#1a2029"),e.rect(4,4,24,23,"#546070"),e.hline(4,4,24,"#7a8899");for(let i=6;i<=14;i+=3)e.rect(i,7,2,16,"#c97a2b"),e.vline(i,7,16,"#eb9d49");e.rect(18,7,8,16,"#1a222c"),e.rect(20,9,4,3,"#3de678"),e.rect(20,13,4,3,"#ffd24a"),e.rect(20,17,4,3,"#ff9442"),e.rect(6,24,20,2,"#d9a226")}function rl(a,e){let i=ce(a,Ye(e));i.rect(9,10,14,14,"#1c222b"),i.rect(10,11,12,12,"#6a7686"),i.rect(12,13,8,8,"#c97a2b"),i.rect(14,15,4,4,"#f2c94c"),i.rect(14,4,4,7,"#8a96a6")}function Ma(a,e){let i=ce(a),t=e?"#ef476f":"#4cc9f0",n=e?"#8c1d38":"#1d6e8a";i.rect(7,7,18,18,"#1e252e"),i.rect(8,8,16,16,"#788596"),i.box(8,8,16,16,t),i.rect(10,10,12,12,"#242c38");for(let r=11;r<=20;r+=3)i.hline(11,r,10,"#5e6b7c"),i.hline(11,r+1,10,n);i.px(9,9,"#e8f8ff")}function al(a){let e=ce(a);e.rect(5,26,22,3,"rgba(8, 12, 20, 0.4)"),e.rect(6,5,20,22,"#1c222b"),e.rect(7,6,18,20,"#687a8c"),e.hline(7,6,18,"#8da2b8"),e.rect(9,9,14,7,"#1e2630"),e.hline(10,10,12,"#3a4859"),e.rect(10,19,12,4,"#d9a226"),e.hline(11,21,10,"#242930"),e.rect(20,7,2,2,"#3de678")}function sl(a,e,i){let t=ce(a),n=e.split("-").map(d=>Number(d.trim())).filter(d=>Number.isInteger(d)&&d>=0&&d<=10),r=n.length>0?n:[4,8],s="#1b2029",o=Ra(i,.68),c=Da(i,.45),l=(d,u)=>{let h=Math.floor(d/2),m=15-h;t.rect(m,m,d,d,u);for(let w=0;w<r.length;w++){let x=r[w];if(x===0)t.rect(m-1,m-1,d+2,d+2,u);else if(x===1)t.rect(m,0,d,15+h+1,u);else if(x===2)t.rect(m,m,d,32-m,u);else if(x===4)t.rect(m,m,32-m,d,u);else if(x===8)t.rect(0,m,15+h+1,d,u);else{let k=x&4?1:-1,g=x&2?1:-1;for(let C=0;C<=16;C++)t.rect(15+k*C-h,15+g*C-h,d,d,u)}}};l(5,s),l(3,o),l(2,i),l(1,c)}function ol(a){if(a.startsWith("#"))return a;switch(a){case"supply":return"#4cc9f0";case"scrubbers":return"#ef476f";case"orange":return"#f59e0b";case"yellow":return"#f2c94c";case"cyan":return"#38d9e8";case"blue":return"#4a9eff";case"red":return"#e85454";case"green":return"#4ad982";case"purple":return"#a66cff";default:return"#74b88a"}}function ll(a,e){return a==="manifold4w"?15:a==="manifold"?15&~Ye(e):e===5||e===6||e===9||e===10?e:e===4||e===8?12:3}function cl(a,e,i,t,n){let r=ce(a),s=ol(e),o="#18202b",c=Ra(s,.58),l=Da(s,.48),u=(Math.max(1,Math.min(5,t))-3)*6,h=15+u,m=15+u,w=ll(i,n),x=(w&1)!==0,k=(w&2)!==0,g=(w&4)!==0,C=(w&8)!==0,y=(M,P,_=0)=>{let S=h-Math.floor(M/2)+_,L=m-Math.floor(M/2)+_;r.rect(S,L,M,M,P),x&&r.rect(S,0,M,L+M,P),k&&r.rect(S,L,M,32-L,P),C&&r.rect(0,L,S+M,M,P),g&&r.rect(S,L,32-S,M,P)};y(6,o),y(4,c),y(3,s),y(1,l,0),x&&m>4&&r.rect(h-3,2,6,2,c),k&&m<27&&r.rect(h-3,28,6,2,c),C&&h>4&&r.rect(2,m-3,2,6,c),g&&h<27&&r.rect(28,m-3,2,6,c)}function dl(a,e){if(a==="junction")switch(Ye(e)){case 1:return 7;case 2:return 11;case 4:return 14;case 8:return 13}return e===5||e===6||e===9||e===10?e:e===4||e===8?12:3}function ul(a,e,i){let t=ce(a),n=dl(e,i),r=(n&1)!==0,s=(n&2)!==0,o=(n&4)!==0,c=(n&8)!==0,l=(h,m,w=0)=>{let x=16-Math.floor(h/2)+w;t.rect(x,x,h,h,m),r&&t.rect(x,0,h,x+h,m),s&&t.rect(x,x,h,32-x,m),c&&t.rect(0,x,x+h,h,m),o&&t.rect(x,x,32-x,h,m)};l(9,"#22272f"),l(7,"#505863"),l(5,"#6f7885"),l(2,"#929cab",-1);let d=h=>{t.rect(11,h,10,3,"#252a33"),t.rect(12,h+1,8,1,"#9a7254"),t.px(12,h+1,"#c49c7c"),t.px(19,h+1,"#634834")},u=h=>{t.rect(h,11,3,10,"#252a33"),t.rect(h+1,12,1,8,"#9a7254"),t.px(h+1,12,"#c49c7c"),t.px(h+1,19,"#634834")};r&&d(3),s&&d(26),c&&u(3),o&&u(26),e==="trunk"&&(t.rect(10,10,12,12,"#22272f"),t.rect(11,11,10,10,"#8a664b"),t.rect(13,13,6,6,"#363e4a"),t.px(12,12,"#c49c7c"),t.px(19,12,"#c49c7c"),t.px(12,19,"#c49c7c"),t.px(19,19,"#c49c7c"))}function pl(a,e,i){let t=ce(a),n=Ye(i),r="#7e8c9c",s="#9aa8ba",o="#566270";e==="human_command"?(r="#2c5aa0",s="#4478c9",o="#1c3b6b"):e==="human_medical"?(r="#d8e4ed",s="#f0f7fc",o="#a8b8c7"):e==="human_eng"?(r="#d49b28",s="#f0bc4d",o="#8f6514"):e==="human_sec"&&(r="#b33036",s="#d94c52",o="#751b1f");let c="#f0c4a0",l="#d4a17d",d="#4a3222",u="#694934",h="#181d26";t.rect(10,27,12,3,"rgba(8, 12, 20, 0.42)"),t.rect(11,3,10,9,h),t.rect(12,4,8,7,c),t.hline(12,10,8,l),n===2?(t.rect(12,4,8,3,d),t.hline(13,4,5,u),t.px(12,7,d),t.px(19,7,d),t.px(14,8,"#1b2430"),t.px(17,8,"#1b2430")):n===1?(t.rect(12,4,8,6,d),t.hline(13,4,6,u)):n===4?(t.rect(12,4,8,3,d),t.rect(12,6,3,4,d),t.px(18,8,"#1b2430")):(t.rect(12,4,8,3,d),t.rect(17,6,3,4,d),t.px(13,8,"#1b2430")),t.rect(10,11,12,10,h),t.rect(11,12,10,8,r),t.hline(11,12,10,s),t.vline(11,12,8,s),t.vline(20,12,8,o),t.rect(14,12,4,2,"#dbe6f2"),n===2&&t.rect(17,14,2,2,"#ffd24a"),t.rect(8,12,3,8,h),t.rect(9,13,1,5,r),t.px(9,18,c),t.rect(21,12,3,8,h),t.rect(22,13,1,5,o),t.px(22,18,c),t.rect(11,19,10,2,"#2c333f"),t.rect(15,19,2,2,"#e0b84c"),t.rect(11,21,10,5,h),t.rect(12,21,3,4,r),t.rect(17,21,3,4,o),t.vline(15,21,5,h),t.vline(16,21,5,h),t.rect(11,25,5,4,h),t.rect(12,26,3,2,"#2f3745"),t.px(12,26,"#546072"),t.rect(16,25,5,4,h),t.rect(17,26,3,2,"#2f3745"),t.px(17,26,"#546072")}function hl(a,e,i){let t=ce(a,Ye(i));if(e==="decal_hazard"){for(let r=1;r<=5;r++)for(let s=0;s<32;s++){let o=s+r>>2&1;t.px(s,r,o===0?"rgba(230, 179, 46, 0.90)":"rgba(28, 32, 40, 0.85)")}t.hline(0,6,32,"rgba(20, 24, 30, 0.72)");return}let n="rgba(230, 179, 46, 0.85)";e==="decal_blue"?n="rgba(64, 140, 232, 0.85)":e==="decal_teal"?n="rgba(44, 178, 176, 0.85)":e==="decal_red"&&(n="rgba(218, 66, 74, 0.85)"),t.rect(0,1,32,4,n),t.hline(0,5,32,"rgba(20, 26, 36, 0.45)")}function fl(a,e){let i=ce(a),t=e==="landmark_start",n=t?"#3df288":e==="spawner"?"#c078ff":"#4cc9f0";i.rect(4,4,24,24,"rgba(14, 24, 40, 0.74)"),i.box(4,4,24,24,n),i.rect(2,2,4,1,n),i.rect(2,2,1,4,n),i.rect(26,2,4,1,n),i.rect(29,2,1,4,n),i.rect(2,29,4,1,n),i.rect(2,26,1,4,n),i.rect(26,29,4,1,n),i.rect(29,26,1,4,n),t?(i.hline(12,10,8,"#e6fff0"),i.rect(11,11,2,4,"#e6fff0"),i.hline(12,15,8,"#e6fff0"),i.rect(19,16,2,4,"#e6fff0"),i.hline(12,20,8,"#e6fff0")):(i.hline(9,16,4,n),i.hline(19,16,4,n),i.vline(16,9,4,n),i.vline(16,19,4,n),i.rect(14,14,4,4,"#eef6ff"))}function re(a){if(typeof document>"u"||typeof document.createElement!="function")return;let e=document.createElement("canvas");e.width=32,e.height=32;let i=null;try{i=e.getContext("2d")}catch{return}if(i)return i.imageSmoothingEnabled=!1,a(i),{source:e,sx:0,sy:0,sw:32,sh:32,width:32,height:32,u0:0,v0:0,u1:1,v1:1}}function bl(a,e,i){if(a===We){if(e==="space"||e.startsWith("space:"))return re(n=>zo(n,e));if(e==="floor_iron")return re(Bo);if(e==="floor_dark")return re(Vo);if(e==="floor_white")return re(jo);if(e==="floor_plating")return re(Oo);if(e==="floor_hazard")return re($o);if(e==="floor_engine")return re(Ho);if(e==="floor_catwalk")return re(n=>wa(n,!1));let t=/^(r?wall)-(\d+)$/.exec(e);if(t){let n=t[1]==="rwall",r=Number(t[2])&15;return re(s=>No(s,r,n))}return}if(a===fe){if(e==="grille")return re(Ba);if(e==="lattice")return re(Wo);if(e==="catwalk")return re(n=>wa(n,!0));if(e==="window")return re(n=>sr(n,!1,!1));if(e==="window_reinforced")return re(n=>sr(n,!0,!1));if(e==="window_spawner")return re(n=>sr(n,!0,!0));if(e==="firedoor")return re(n=>Zo(n,i));if(e.startsWith("airlock"))return re(n=>Fo(n,e,i));if(e.startsWith("computer"))return re(n=>Uo(n,e,i));if(e==="chair"||e==="chair_office")return re(n=>Go(n,e==="chair_office",i));let t=/^table-(\d+)$/.exec(e);if(t){let n=Number(t[1])&15;return re(r=>Xo(r,n))}return e==="light"?re(n=>Yo(n,i)):e==="apc"?re(n=>qo(n,i)):e==="airalarm"?re(n=>Ko(n,i)):e==="firealarm"?re(n=>Jo(n,i)):e==="crate"?re(el):e.startsWith("closet")?re(n=>Qo(n,e)):e==="vending"?re(tl):e==="bed"?re(il):e==="smes"?re(nl):e==="power_terminal"?re(n=>rl(n,i)):e==="vent_pump"?re(n=>Ma(n,!1)):e==="vent_scrubber"?re(n=>Ma(n,!0)):e==="disposal_bin"?re(al):e.startsWith("decal_")?re(n=>hl(n,e,i)):e==="landmark"||e==="landmark_start"||e==="spawner"?re(n=>fl(n,e)):void 0}if(a===Dt){if(e.startsWith("cable:")){let t=e.slice(6),n=t.lastIndexOf(":"),r=n>=0?t.slice(0,n):t,s=n>=0?t.slice(n+1):"#f2c94c";return re(o=>sl(o,r,s))}if(e.startsWith("pipe:")){let t=e.split(":"),n=t[1]||"general",r=t[2]||"smart",s=Number(t[3])||2;return re(o=>cl(o,n,r,s,i))}if(e.startsWith("disposal:")){let t=e.slice(9)||"segment";return re(n=>ul(n,t,i))}return}if(a===Si)return e.startsWith("human")?re(t=>pl(t,e,i)):void 0}function ml(a,e){return a===We?!1:a===Si?!0:a===Dt?!e.startsWith("cable:"):a===fe?e.startsWith("airlock")||e==="firedoor"||e.startsWith("computer")||e==="chair"||e==="chair_office"||e==="light"||e==="apc"||e==="airalarm"||e==="firealarm"||e==="power_terminal"||e.startsWith("decal_"):!1}function Va(a){if(!lt(a.icon))return;let e=ml(a.icon,a.state)?a.dir:2,i=`${a.icon}\0${a.state}\0${e}`;if(ni.has(i))return ni.get(i)??void 0;let t=bl(a.icon,a.state,e);if(t){if(ni.size>=1024){let n=ni.keys().next().value;n!==void 0&&ni.delete(n)}ni.set(i,t)}return t}var gl=typeof document<"u"?document.currentScript?.services?.api:void 0,lr=512,Fa=48*1024*1024,vl=8*1024*1024,yl=2048,cr=2048,ja=6,Oa=16384,vn=1024,xl=25,wl=32,Sl={black:[0,0,0],white:[255,255,255],red:[255,0,0],green:[0,128,0],blue:[0,0,255],cyan:[0,255,255],aqua:[0,255,255],yellow:[255,255,0],orange:[255,165,0],purple:[128,0,128],pink:[255,192,203],gray:[128,128,128],grey:[128,128,128],silver:[192,192,192],gold:[255,215,0],teal:[0,128,128],lime:[0,255,0],maroon:[128,0,0],navy:[0,0,128],olive:[128,128,0],fuchsia:[255,0,255],magenta:[255,0,255],brown:[165,42,42],darkred:[139,0,0],darkgreen:[0,100,0],darkblue:[0,0,139],darkgray:[169,169,169],darkgrey:[169,169,169],lightgray:[211,211,211],lightgrey:[211,211,211],lightblue:[173,216,230],lightgreen:[144,238,144],indigo:[75,0,130],violet:[238,130,238],coral:[255,127,80],crimson:[220,20,60],turquoise:[64,224,208],tan:[210,180,140],beige:[245,245,220]},$a={NORTH:1,SOUTH:2,EAST:4,WEST:8,NORTHEAST:5,SOUTHEAST:6,NORTHWEST:9,SOUTHWEST:10},Za=new Set(ar);function ct(a){return a<0?0:a>1?1:a}function Mi(a){let e=a.trim();return!e||e==="null"?null:e.length>=2&&(e.startsWith('"')&&e.endsWith('"')||e.startsWith("'")&&e.endsWith("'"))?e.slice(1,-1).replace(/\\(["'\\])/g,"$1"):e}function bn(a){if(!a)return"";let e=Mi(a)??"";return e=e.trim().replace(/\\/g,"/").replace(/^\.\//,"").replace(/^\/+/,""),!e||e.length>512||/[\0-\x1f\x7f:%?#]/.test(e)||e.split("/").some(t=>!t||t==="."||t==="..")?"":e}function Mt(a){let e=a.trim();if(!e||e==="null")return;let i=Number(e);return Number.isFinite(i)?i:void 0}function kl(a){let e=a.trim();if(!e)return;let i=e.toUpperCase();if(i in $a)return $a[i];let t=Number(e);if(Number.isInteger(t)&&Za.has(t))return t}function Ml(a){let e=a.path||"";return a.kind==="area"||e.startsWith("/area")?1:a.kind==="turf"||e.startsWith("/turf")?2:a.kind==="mob"||e.startsWith("/mob")?4:/\/(effect\/decal|effect\/turf_decal)(\/|$)/i.test(e)?2.04:/\/(disposalpipe|disposal_pipe|disposal_pipes|disposals?\/pipe)/i.test(e)?2.35:/\/(atmospherics\/pipe|atmospherics\/components|pipe|pipes)(\/|$)/i.test(e)?2.4:/\/(cable|wire|wiring)(\/|$)/i.test(e)?2.44:/\/(effect\/mapping_helpers|effect\/spawner|effect\/abstract|effect\/landmark|effect\/trigger|effect\/light_emitter)(\/|$)/i.test(e)?10:3}function Ha(a,e){let i=e!==void 0&&Number.isFinite(e)?ct(e/255):1;if(a==null)return[1,1,1,i];let t=Mi(String(a));if(!t)return[1,1,1,i];let n=t.trim().toLowerCase();if(!n||n==="null"||n==="none")return[1,1,1,i];if(n.startsWith("#")){let o=n.slice(1);if(o.length===3&&/^[0-9a-f]{3}$/.test(o)){let c=parseInt(o[0],16)/15,l=parseInt(o[1],16)/15,d=parseInt(o[2],16)/15;return[c,l,d,i]}if(o.length===4&&/^[0-9a-f]{4}$/.test(o)){let c=parseInt(o[0],16)/15,l=parseInt(o[1],16)/15,d=parseInt(o[2],16)/15,u=parseInt(o[3],16)/15;return[c,l,d,ct(u*i)]}if(o.length===6&&/^[0-9a-f]{6}$/.test(o)){let c=parseInt(o.slice(0,2),16)/255,l=parseInt(o.slice(2,4),16)/255,d=parseInt(o.slice(4,6),16)/255;return[c,l,d,i]}if(o.length===8&&/^[0-9a-f]{8}$/.test(o)){let c=parseInt(o.slice(0,2),16)/255,l=parseInt(o.slice(2,4),16)/255,d=parseInt(o.slice(4,6),16)/255,u=parseInt(o.slice(6,8),16)/255;return[c,l,d,ct(u*i)]}return[1,1,1,i]}let r=Sl[n];if(r)return[r[0]/255,r[1]/255,r[2]/255,i];let s=/^rgba?\(\s*([+-]?\d+(?:\.\d+)?)\s*,\s*([+-]?\d+(?:\.\d+)?)\s*,\s*([+-]?\d+(?:\.\d+)?)(?:\s*,\s*([+-]?\d+(?:\.\d+)?))?\s*\)$/.exec(n);if(s){let o=ct(Number(s[1])/255),c=ct(Number(s[2])/255),l=ct(Number(s[3])/255),d=1;if(s[4]!==void 0){let u=Number(s[4]);d=u>1?ct(u/255):ct(u)}return[o,c,l,ct(d*i)]}return[1,1,1,i]}function ri(a,e){if(!a||!e)return;let i=a.types;if(!i)return;let t=e.trim();if(!t)return;let n=i[t];if(n)return n;for(;;){let r=t.lastIndexOf("/");if(r<=0)break;t=t.slice(0,r);let s=i[t];if(s)return s}}function Pl(a){return typeof ImageBitmap<"u"&&a instanceof ImageBitmap}function Qe(a){if(Pl(a))try{a.close()}catch{}else typeof HTMLImageElement<"u"&&a instanceof HTMLImageElement&&a.removeAttribute("src")}function dr(a,e="image/png"){let i=a.includes(",")?a.slice(a.indexOf(",")+1):a,t=atob(i),n=new Uint8Array(t.length);for(let r=0;r<t.length;r++)n[r]=t.charCodeAt(r);return new Blob([n],{type:e})}async function mn(a,e){if(e.throwIfAborted(),typeof createImageBitmap=="function"){let n=await createImageBitmap(a);return e.aborted&&(n.close(),e.throwIfAborted()),n}let i=URL.createObjectURL(a),t=new Image;try{return t.src=i,await t.decode(),e.throwIfAborted(),t}finally{URL.revokeObjectURL(i)}}function gn(a){return typeof HTMLImageElement<"u"&&a instanceof HTMLImageElement?{w:a.naturalWidth||a.width,h:a.naturalHeight||a.height}:{w:a.width,h:a.height}}function Tl(a,e){if(a===1)return 0;if(a===4){let i=ba.indexOf(e);return i>=0?i:e&2?0:e&1?1:e&4?2:e&8?3:0}if(a===8){let i=ar.indexOf(e);return i>=0?i:0}return 0}function Na(a){if(!a||!Array.isArray(a.states))return!1;let{width:e,height:i,cols:t,rows:n,sheet_width:r,sheet_height:s}=a;return!(![e,i,t,n,r,s].every(o=>Number.isSafeInteger(o)&&o>0)||e>vn||i>vn||r>Oa||s>Oa||r*s>Fa||t*e>r||n*i>s)}function Wa(a){let e=new Map,i=[],t=new Set;for(let n of a){t.has(n.name)||(t.add(n.name),i.push(n.name));let r=e.get(n.name);(!r||r.movement&&!n.movement)&&e.set(n.name,n)}return{map:e,names:i}}var yn=class{constructor(e,i){this._onInvalidate=e;this.apiClient=i??gl}_onInvalidate;index;controller=new AbortController;apiClient;spritesCached=0;gagsCached=0;sheetPixels=0;gagsPixels=0;lastSheet;sheets=new Map;failedSheets=new Set;queuedSheets=new Set;viewportKey="";evictedSheets=new Set;evictedGags=new Set;sheetQueue=[];activeSheetLoads=0;bundleEndpointUnsupported=!1;gagsCache=new Map;gagsQueued=new Map;gagsInFlight=new Set;gagsFlushTimer;spriteResolveUnsupported=!1;watchers=new Set;evictionListeners=new Set;notifyScheduled=!1;setIndex(e){this.index=e,this.evictedSheets.clear(),this.evictedGags.clear(),this.scheduleNotify()}beginViewport(e){this.viewportKey!==e&&(this.viewportKey=e,this.evictedSheets.clear(),this.evictedGags.clear())}getIndex(){return this.index}resolveVisual(e){let i=ri(this.index,e.path),t=bn(i?.icon),n=i?.icon_state??"",r=i?.icon_state!==void 0&&i?.icon_state!==null,s=i?.dir&&Za.has(i.dir)?i.dir:2,o=i?.color,c=i?.alpha,l=i?.layer??Ml(e),d=i?.plane??0,u=i?.pixel_x??0,h=i?.pixel_y??0,m=i?.pixel_w??0,w=i?.pixel_z??0,x=i?.invisibility??0,k=i?.greyscale_config,g=i?.greyscale_colors;if(e.vars&&e.vars.length>0)for(let _ of e.vars){let S=_.key,L=_.value;switch(S){case"icon":t=bn(L);break;case"icon_state":{n=Mi(L)??"",r=!0;break}case"dir":{let E=kl(L);E!==void 0&&(s=E);break}case"color":o=L.trim()==="null"?null:L;break;case"alpha":{let E=Mt(L);E!==void 0&&(c=E);break}case"layer":{let E=Mt(L);E!==void 0&&(l=E);break}case"plane":{let E=Mt(L);E!==void 0&&(d=E);break}case"pixel_x":{let E=Mt(L);E!==void 0&&(u=E);break}case"pixel_y":{let E=Mt(L);E!==void 0&&(h=E);break}case"pixel_w":{let E=Mt(L);E!==void 0&&(m=E);break}case"pixel_z":{let E=Mt(L);E!==void 0&&(w=E);break}case"invisibility":{let E=Mt(L);E!==void 0&&(x=E);break}case"greyscale_config":k=Mi(L);break;case"greyscale_colors":g=Mi(L);break;default:break}}!r&&i?.base_icon_state&&(n=i.base_icon_state);let C=k&&k.trim()&&k.trim()!=="null"?k.trim():null,y=g&&g.trim()&&g.trim()!=="null"?g.trim():null,M=ha(o),P=!!(t&&!lt(t)&&this.failedSheets.has(t));if((!t||P)&&!C){let _=za(e);if(!_)return;_.plane=d,i?.layer!=null&&(_.layer=l),_.pixelX=u+m,_.pixelY=h+w,_.matrix=M;let S=Ha(o,c);return i?.color&&!e.vars?.some(L=>L.key==="color")?_.color=S:_.color[3]=S[3],_}return{icon:t,state:n,dir:s,color:Ha(o,c),matrix:M,layer:l,plane:d,pixelX:u+m,pixelY:h+w,invisibility:x,gagsConfig:C,gagsColors:y}}getSprite(e){if(this.controller.signal.aborted)return;if(lt(e.icon))return Va(e);if(e.gagsConfig){let n=`${e.icon}\0${e.gagsConfig}\0${e.gagsColors??""}\0${e.state}\0${e.dir}`;if(this.gagsCache.has(n)){let r=this.gagsCache.get(n);if(r)return this.touchGagsLru(n,r),r}else this.enqueueGags({key:n,config:e.gagsConfig,colors:e.gagsColors??"",icon:e.icon,state:e.state,dir:e.dir})}let i=e.icon;if(!i)return;let t=this.sheets.get(i);if(!t){this.enqueueSheet(i);return}return t!==this.lastSheet&&(this.sheets.delete(i),this.sheets.set(i,t),this.lastSheet=t),this.extractSpriteFromSheet(t,e.state,e.dir)}hasSheetState(e,i){if(lt(e))return La(e,i);let t=bn(e);if(!t)return!1;let n=this.sheets.get(t);if(!n){this.enqueueSheet(t);return}return n.stateMap.has(i)}getTypeThumbnail(e,i=2){let r={kind:ri(this.index,e)?.kind??(e.startsWith("/turf")?"turf":e.startsWith("/area")?"area":e.startsWith("/mob")?"mob":"obj"),path:e,vars:i!==2?[{key:"dir",value:String(i)}]:[]},s=this.resolveVisual(r);if(s)return this.getSprite(s)}getSheetStates(e){if(lt(e))return _a(e);let i=bn(e);if(!i)return;let t=this.sheets.get(i);if(!t){this.enqueueSheet(i);return}return t.stateNames}getStats(){return{sheetsLoaded:this.sheets.size,spritesCached:this.spritesCached,gagsCached:this.gagsCached,pending:this.activeSheetLoads+this.sheetQueue.length+this.gagsQueued.size+this.gagsInFlight.size}}watch(e){return this.watchers.add(e),()=>{this.watchers.delete(e)}}onEvict(e){return this.evictionListeners.add(e),()=>{this.evictionListeners.delete(e)}}dispose(){this.controller.abort(),this.gagsFlushTimer!==void 0&&(clearTimeout(this.gagsFlushTimer),this.gagsFlushTimer=void 0),this.sheetQueue.length=0,this.queuedSheets.clear(),this.evictedSheets.clear(),this.evictedGags.clear(),this.failedSheets.clear(),this.gagsQueued.clear(),this.gagsInFlight.clear();for(let e of this.sheets.values())this.notifyEvict(e.image),Qe(e.image);this.sheets.clear(),this.lastSheet=void 0,this.sheetPixels=this.gagsPixels=this.spritesCached=this.gagsCached=0;for(let e of this.gagsCache.values())e&&(this.notifyEvict(e.source),Qe(e.source));this.gagsCache.clear(),this.watchers.clear(),this.evictionListeners.clear()}notifyEvict(e){for(let i of this.evictionListeners)try{i(e)}catch{}}scheduleNotify(){this.notifyScheduled||this.controller.signal.aborted||(this.notifyScheduled=!0,queueMicrotask(()=>{if(this.notifyScheduled=!1,!this.controller.signal.aborted){this._onInvalidate();for(let e of this.watchers)try{e()}catch{}}}))}extractSpriteFromSheet(e,i,t){let n=`${i}\0${t}`;if(e.sprites.has(n))return e.sprites.get(n)??void 0;e.sprites.size>=yl&&(e.sprites.delete(e.sprites.keys().next().value),this.spritesCached--),this.spritesCached++;let r=e.stateMap.get(i);if(!r&&i&&(r=e.stateMap.get(`${i}-0`)),!r&&i){let w=i.toLowerCase();for(let[x,k]of e.stateMap)if(x.toLowerCase()===w){r=k;break}}if(!r&&i===""&&e.meta.states.length===1&&(r=e.meta.states[0]),!r||r.frames<1){e.sprites.set(n,null);return}let s=r.dirs===8||r.dirs===4?r.dirs:1,o=Tl(s,t),c=ma(r.first_slot,s,o,0),l=e.meta.cols*e.meta.rows;if(!Number.isSafeInteger(c)||c<0||c>=l){e.sprites.set(n,null);return}let d=ga(c,e.meta.cols,e.meta.width,e.meta.height),u=e.meta.sheet_width,h=e.meta.sheet_height,m={source:e.image,sx:d.x,sy:d.y,sw:d.width,sh:d.height,width:e.meta.width,height:e.meta.height,u0:d.x/u,v0:d.y/h,u1:(d.x+d.width)/u,v1:(d.y+d.height)/h};return e.sprites.set(n,m),m}enqueueSheet(e){this.controller.signal.aborted||this.sheets.has(e)||this.failedSheets.has(e)||this.queuedSheets.has(e)||this.queuedSheets.size>=lr||this.evictedSheets.size>=lr||this.evictedSheets.has(e)||(this.queuedSheets.add(e),this.activeSheetLoads<ja?this.loadSheet(e):this.sheetQueue.push(e))}async loadSheet(e){this.activeSheetLoads++;let{signal:i}=this.controller;try{let t=await this.fetchSheetMetaAndImage(e,i);if(i.throwIfAborted(),!t){this.failedSheets.add(e),this.scheduleNotify();return}this.insertSheetLru(t),this.scheduleNotify()}catch{i.aborted||(this.failedSheets.add(e),this.scheduleNotify())}finally{if(this.queuedSheets.delete(e),this.activeSheetLoads--,!i.aborted&&this.sheetQueue.length>0&&this.activeSheetLoads<ja){let t=this.sheetQueue.shift();this.loadSheet(t)}}}insertSheetLru(e){this.lastSheet=e;let i=e.meta.sheet_width*e.meta.sheet_height,t=this.sheets.get(e.path);for(t&&(this.sheets.delete(e.path),this.spritesCached-=t.sprites.size,this.sheetPixels-=t.meta.sheet_width*t.meta.sheet_height,this.notifyEvict(t.image),Qe(t.image));this.sheets.size>=lr||this.sheetPixels+i>Fa;){let n=this.sheets.keys().next().value;if(n===void 0)break;let r=this.sheets.get(n);this.sheets.delete(n),this.evictedSheets.add(n),r&&(this.spritesCached-=r.sprites.size,this.sheetPixels-=r.meta.sheet_width*r.meta.sheet_height,this.notifyEvict(r.image),Qe(r.image))}this.sheetPixels+=i,this.sheets.set(e.path,e)}async fetchSheetMetaAndImage(e,i){if(!this.bundleEndpointUnsupported)try{let l=await this.apiRequest("atelier/dmi/bundle",{query:{path:e},signal:i});i.throwIfAborted();let d=l.meta??(l.states?{path:l.path??e,width:l.width??32,height:l.height??32,sheet_width:l.sheet_width??32,sheet_height:l.sheet_height??32,cols:l.cols??1,rows:l.rows??1,states:l.states}:void 0),u=l.png_base64??l.image_base64??l.data_url;if(Na(d)&&typeof u=="string"&&u.length>0){let h=dr(u,"image/png"),m=await mn(h,i),w=gn(m);if(w.w===d.sheet_width&&w.h===d.sheet_height){let{map:x,names:k}=Wa(d.states);return{path:e,meta:d,image:m,stateMap:x,stateNames:k,sprites:new Map}}Qe(m)}}catch(l){if(i.aborted)throw l;let d=l?.status;(d===404||d===405||d===501)&&(this.bundleEndpointUnsupported=!0)}let[t,n]=await Promise.all([this.apiRequest("atelier/dmi/meta",{query:{path:e},signal:i,wrap:"meta"}),this.fetchImageBlob(e,i)]);if(i.throwIfAborted(),!Na(t))return;let r=await mn(n,i),s=gn(r);if(s.w!==t.sheet_width||s.h!==t.sheet_height){Qe(r);return}let{map:o,names:c}=Wa(t.states);return{path:e,meta:t,image:r,stateMap:o,stateNames:c,sprites:new Map}}async apiRequest(e,i={}){if(this.apiClient)return this.apiClient.request(e,i);let t=new URLSearchParams;if(i.query)for(let[l,d]of Object.entries(i.query))d!==void 0&&t.set(l,String(d));let n=e.startsWith("/api/v1/")?e:`/api/v1/${e.replace(/^\/+/,"")}`,r=t.toString()?`${n}?${t.toString()}`:n,s=await fetch(r,{method:i.method??"GET",signal:i.signal,cache:"no-store",credentials:"same-origin",headers:{Accept:"application/json",...i.body?{"Content-Type":"application/json"}:{}},body:i.body?JSON.stringify(i.body):void 0});if(!s.ok){let l=new Error(`HTTP ${s.status}`);throw l.status=s.status,l}let o=await s.json(),c=o?.data??o;return i.wrap&&c&&typeof c=="object"&&i.wrap in c?c[i.wrap]:c}async fetchImageBlob(e,i){let t=this.apiClient?.token??"",n=this.apiClient?.bridgeToken??"",r=await fetch("/api/v1/atelier/dmi/image?path="+encodeURIComponent(e),{signal:i,cache:"no-store",redirect:"error",credentials:"same-origin",headers:{Accept:"image/png",...t?{Authorization:"Bearer "+t}:{},...n?{"X-DMRun-Token":n}:{}}});if(i.throwIfAborted(),r.status===401&&this.apiClient?.onUnauthorized(),!r.ok){let o=new Error(`HTTP ${r.status}`);throw o.status=r.status,o}let s=r.headers.get("content-type")??"";if(s&&!s.startsWith("image/png"))throw new Error("unexpected content-type for dmi/image");return r.blob()}touchGagsLru(e,i){this.gagsCache.delete(e),this.gagsCache.set(e,i)}insertGagsLru(e,i){if(this.controller.signal.aborted){i&&Qe(i.source);return}i&&(i.sw>vn||i.sh>vn)&&(Qe(i.source),i=null);let t=i?i.sw*i.sh:0,n=this.gagsCache.get(e);for(n&&(this.gagsCache.delete(e),this.gagsCached--,this.gagsPixels-=n.sw*n.sh,this.notifyEvict(n.source),Qe(n.source));this.gagsCache.size>=cr||this.gagsPixels+t>vl;){let r=this.gagsCache.keys().next().value;if(r===void 0)break;let s=this.gagsCache.get(r);this.gagsCache.delete(r),this.evictedGags.add(r),s&&(this.gagsCached--,this.gagsPixels-=s.sw*s.sh,this.notifyEvict(s.source),Qe(s.source))}i&&this.gagsCached++,this.gagsPixels+=t,this.gagsCache.set(e,i)}enqueueGags(e){this.controller.signal.aborted||this.spriteResolveUnsupported||this.gagsCache.has(e.key)||this.gagsQueued.has(e.key)||this.gagsInFlight.has(e.key)||this.gagsQueued.size>=cr||this.evictedGags.size>=cr||this.evictedGags.has(e.key)||(this.gagsQueued.set(e.key,e),this.scheduleGags())}scheduleGags(){!this.controller.signal.aborted&&this.gagsQueued.size&&!this.gagsInFlight.size&&this.gagsFlushTimer===void 0&&(this.gagsFlushTimer=setTimeout(()=>{this.gagsFlushTimer=void 0,this.flushGagsQueue()},xl))}async flushGagsQueue(){if(this.controller.signal.aborted||this.gagsQueued.size===0)return;let e=[];for(let[t,n]of this.gagsQueued)if(e.push(n),this.gagsQueued.delete(t),this.gagsInFlight.add(t),e.length>=wl)break;let{signal:i}=this.controller;try{let t=await this.apiRequest("atelier/sprite/resolve",{method:"POST",body:{items:e.map(o=>({id:o.key,greyscale_config:o.config,greyscale_colors:o.colors||void 0,icon:o.icon||void 0,icon_state:o.state,dir:o.dir}))},signal:i});i.throwIfAborted();let n=Array.isArray(t)?t:t.results??t.items??t.sprites??[],r=new Map;for(let o=0;o<n.length;o++){let c=n[o],l=c.id??c.key??e[o]?.key;l&&r.set(l,c)}let s=!1;await Promise.all(e.map(async o=>{let c=r.get(o.key),l=c?.png_base64??c?.image_base64??c?.data_url;if(!l){this.insertGagsLru(o.key,null);return}try{let d=dr(l,"image/png"),u=await mn(d,i),h=gn(u),m=c?.width||h.w,w=c?.height||h.h,x={source:u,sx:0,sy:0,sw:h.w,sh:h.h,width:m,height:w,u0:0,v0:0,u1:1,v1:1};this.insertGagsLru(o.key,x),s=!0}catch{this.insertGagsLru(o.key,null)}})),s&&this.scheduleNotify()}catch(t){if(!i.aborted){let n=t?.status;if(n===404||n===405||n===501){this.spriteResolveUnsupported=!0,this.gagsQueued.clear();let r=!1;for(let s of e){if(i.aborted)break;if(!s.config.toLowerCase().endsWith(".json")){this.insertGagsLru(s.key,null);continue}try{let o=s.colors.match(/#[0-9a-fA-F]{3,8}/g)??[],c=await this.apiRequest("atelier/gags/render",{method:"POST",body:{config_path:s.config,icon_state:s.state||void 0,icon_path:s.icon||void 0,colors:o,dir:s.dir,frame:0},signal:i});if(c?.png_base64){let l=dr(c.png_base64,"image/png"),d=await mn(l,i),u=gn(d);this.insertGagsLru(s.key,{source:d,sx:0,sy:0,sw:u.w,sh:u.h,width:c.width||u.w,height:c.height||u.h,u0:0,v0:0,u1:1,v1:1}),r=!0;continue}}catch{}this.insertGagsLru(s.key,null)}r&&this.scheduleNotify()}else for(let r of e)this.insertGagsLru(r.key,null)}}finally{for(let t of e)this.gagsInFlight.delete(t.key);this.scheduleGags()}}};var Ua=["area","turf","cables","pipes","disposals","decals","objects","mobs","helpers"],Cl=/\/(effect\/mapping_helpers|effect\/spawner|effect\/abstract|effect\/landmark|effect\/trigger|effect\/light_emitter)(\/|$)/i,Ll=/\/(effect\/decal|effect\/turf_decal)(\/|$)/i,_l=/\/(cable|wire|wiring)(\/|$)/i,El=/\/(disposalpipe|disposal_pipe|disposal_pipes|disposals?\/pipe)/i,Al=/\/(atmospherics\/pipe|atmospherics\/components|pipe|pipes)(\/|$)/i,Il=/(?:\/layer_?|[_-]l)([1-5])(?=\/|$)/i;function zt(a={}){return{area:!0,turf:!0,cables:!0,pipes:!0,disposals:!0,decals:!0,objects:!0,mobs:!0,helpers:!1,...a}}function Bt(a={}){return{area:!1,turf:!1,cables:!1,pipes:!1,disposals:!1,decals:!1,objects:!1,mobs:!1,helpers:!1,...a}}function Vt(){return{1:!0,2:!0,3:!0,4:!0,5:!0}}function Ga(){return{visible:zt(),locked:Bt(),pipeLayers:Vt(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]}}var Rl={all:{visible:zt({helpers:!0}),locked:Bt(),pipeLayers:Vt(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]},structure:{visible:zt({area:!1,turf:!0,cables:!1,pipes:!1,disposals:!1,decals:!1,objects:!0,mobs:!1,helpers:!1}),locked:Bt(),pipeLayers:Vt(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]},atmos:{visible:zt({area:!1,turf:!0,cables:!1,pipes:!0,disposals:!0,decals:!1,objects:!1,mobs:!1,helpers:!1}),locked:Bt(),pipeLayers:Vt(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]},power:{visible:zt({area:!1,turf:!0,cables:!0,pipes:!1,disposals:!1,decals:!1,objects:!1,mobs:!1,helpers:!1}),locked:Bt(),pipeLayers:Vt(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]},areas:{visible:zt({area:!0,turf:!0,cables:!1,pipes:!1,disposals:!1,decals:!1,objects:!1,mobs:!1,helpers:!1}),locked:Bt(),pipeLayers:Vt(),areaTint:!0,areaLabels:!0,includePaths:[],excludePaths:[]},playview:{visible:zt({area:!1,turf:!0,cables:!0,pipes:!0,disposals:!0,decals:!0,objects:!0,mobs:!0,helpers:!1}),locked:Bt(),pipeLayers:Vt(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]}};function Dl(a){return{visible:{...a.visible},locked:{...a.locked},pipeLayers:{...a.pipeLayers},areaTint:a.areaTint,areaLabels:a.areaLabels,includePaths:[...a.includePaths],excludePaths:[...a.excludePaths]}}function Xa(a,e){let i=Dl(Rl[a]);return e&&(i.locked={...e.locked}),i}function Ya(a,e){if(a.vars?.length)for(let i=a.vars.length-1;i>=0;i--){let t=a.vars[i];if(t.key===e){let n=Number(t.value.trim());return Number.isFinite(n)?n:void 0}}}function dt(a,e){let i=a.path||"";return a.kind==="area"||i==="/area"||i.startsWith("/area/")?"area":a.kind==="turf"||i==="/turf"||i.startsWith("/turf/")?"turf":a.kind==="mob"||i==="/mob"||i.startsWith("/mob/")?"mobs":Cl.test(i)?"helpers":Ll.test(i)?"decals":_l.test(i)?"cables":El.test(i)?"disposals":Al.test(i)?"pipes":(Ya(a,"invisibility")??e?.invisibility??0)>=100?"helpers":"objects"}function Pi(a,e){let i=Ya(a,"piping_layer");if(i!==void 0&&Number.isInteger(i)&&i>=1&&i<=5)return i;let t=e?.piping_layer;if(typeof t=="number"&&Number.isInteger(t)&&t>=1&&t<=5)return t;let n=Il.exec(a.path||"");if(n){let r=Number(n[1]);if(r>=1&&r<=5)return r}}function ut(a,e,i){let t=dt(a,i);if(!e.visible[t])return!1;if(t==="pipes"){let s=Pi(a,i);if(s!==void 0&&s>=1&&s<=5&&e.pipeLayers[s]===!1)return!1}let n=e.includePaths&&e.includePaths.length>0,r=e.excludePaths&&e.excludePaths.length>0;if(n||r){let s=(a.path||"").toLowerCase();if(n){let o=!1,c=!1;for(let l of e.includePaths){let d=l.trim().toLowerCase();if(d&&(o=!0,s.includes(d))){c=!0;break}}if(o&&!c)return!1}if(r)for(let o of e.excludePaths){let c=o.trim().toLowerCase();if(c&&s.includes(c))return!1}}return!0}function Pt(a,e,i){let t=dt(a,i);return!!e.locked[t]}function qa(a){let e=2166136261;for(let i=0;i<a.length;i++)e=Math.imul(e^a.charCodeAt(i),16777619);return(e>>>0)%360}function Ti(a,e=.35){return`hsla(${qa(a)}, 78%, 55%, ${e})`}function ai(a,e=.35){let i=qa(a)/60,t=.78,n=.55,r=(1-Math.abs(2*n-1))*t,s=r*(1-Math.abs(i%2-1)),o=n-r/2,c=0,l=0,d=0;return i<1?(c=r,l=s):i<2?(c=s,l=r):i<3?(l=r,d=s):i<4?(l=s,d=r):i<5?(c=s,d=r):(c=r,d=s),[c+o,l+o,d+o,e]}function xn(a,e=""){let i=e.toLowerCase();switch(a){case"turf":return i.includes("space")||i.includes("openspace")||i.includes("open_space")?[.05,.08,.14,.35]:i.includes("wall")?[.36,.42,.52,1]:i.includes("plating")?[.28,.32,.38,1]:i.includes("floor")||i.includes("carpet")?[.46,.5,.56,1]:i.includes("lava")?[.85,.32,.12,1]:i.includes("water")||i.includes("chasm")?[.14,.3,.52,1]:[.3,.35,.42,1];case"cables":return[.98,.75,.25,.85];case"pipes":return[.25,.82,.96,.85];case"disposals":return[.68,.52,.38,.85];case"decals":return[.55,.62,.7,.45];case"mobs":return[.42,.92,.58,.92];case"helpers":return[.86,.45,.96,.68];case"area":return ai(e,.28);default:return i.includes("window")||i.includes("grille")?[.42,.76,.94,.78]:i.includes("door")||i.includes("airlock")?[.74,.66,.44,.92]:i.includes("table")||i.includes("rack")||i.includes("chair")?[.56,.64,.72,.88]:i.includes("machinery")||i.includes("computer")?[.34,.68,.88,.9]:[.64,.7,.78,.82]}}function zl(a){return a==="/area"||a.startsWith("/area/")?"area":a==="/turf"||a.startsWith("/turf/")?"turf":a==="/obj"||a.startsWith("/obj/")?"obj":a==="/mob"||a.startsWith("/mob/")?"mob":"unknown"}var Bl=9,fr=10,Vl=13,jl=32,jt=34,Ol=39,ur=40,pr=41,Ci=42,Ka=44,Tt=47,$l=59,Ja=61,Hl=92,Li=123,hr=125;function Qa(a){return a===jl||a===Bl||a===fr||a===Vl||a===12||a===11}function pt(a,e){let i=a.length;for(;e<i;){let t=a.charCodeAt(e);if(Qa(t)){e++;continue}if(t===Tt&&e+1<i){let n=a.charCodeAt(e+1);if(n===Tt){for(e+=2;e<i&&a.charCodeAt(e)!==fr;)e++;continue}if(n===Ci){for(e+=2;e+1<i&&!(a.charCodeAt(e)===Ci&&a.charCodeAt(e+1)===Tt);)e++;e=Math.min(i,e+2);continue}}break}return e}function es(a,e,i){let t=a.length,n=e+1;for(;n<t;){let r=a.charCodeAt(n);if(r===Hl){n+=2;continue}if(r===i)return n+1;n++}return t}function Nl(a,e){let i=a.length,t=[],n=e,r=n,s=0,o=0;for(;n<i;){let l=a.charCodeAt(n);if(l===Li&&n+1<i&&a.charCodeAt(n+1)===jt){for(n+=2;n+1<i&&!(a.charCodeAt(n)===jt&&a.charCodeAt(n+1)===hr);)n++;n=Math.min(i,n+2);continue}if(l===jt||l===Ol){n=es(a,n,l);continue}if(l===Tt&&n+1<i){let d=a.charCodeAt(n+1);if(d===Tt){for(n+=2;n<i&&a.charCodeAt(n)!==fr;)n++;continue}if(d===Ci){for(n+=2;n+1<i&&!(a.charCodeAt(n)===Ci&&a.charCodeAt(n+1)===Tt);)n++;n=Math.min(i,n+2);continue}}if(l===ur){s++,n++;continue}if(l===pr){s>0&&s--,n++;continue}if(l===Li){o++,n++;continue}if(l===hr){if(o===0&&s===0){t.push(a.slice(r,n)),n++;break}o>0&&o--,n++;continue}if(l===$l&&s===0&&o===0){t.push(a.slice(r,n)),n++,r=n;continue}n++}let c=[];for(let l of t){let d=l.trim();if(!d)continue;let u=d.indexOf("=");if(u<0)continue;let h=d.slice(0,u).trim(),m=d.slice(u+1).trim();h&&c.push({key:h,value:m})}return{vars:c,end:n}}function Wl(a,e){let i=a.length,t=[],n=e;for(;n<i;){for(n=pt(a,n);n<i&&a.charCodeAt(n)===Ka;)n++,n=pt(a,n);if(n>=i)break;if(a.charCodeAt(n)===pr){n++;break}let r=n;for(;n<i;){let c=a.charCodeAt(n);if(Qa(c)||c===Li||c===Ka||c===pr)break;if(c===Tt&&n+1<i){let l=a.charCodeAt(n+1);if(l===Tt||l===Ci)break}n++}let s=a.slice(r,n).trim(),o=[];if(n=pt(a,n),n<i&&a.charCodeAt(n)===Li){let c=Nl(a,n+1);o=c.vars,n=c.end}s?t.push({kind:zl(s),path:s,vars:o}):n===r&&n++}return{stack:t,end:n}}function Fl(a){let e=a.length,i=a.charCodeAt(0)===65279?1:0,t=new Map,n=[],r=new Set,s=0,o=!1;for(;i<e&&(i=pt(a,i),!(i>=e));){let l=a.charCodeAt(i);if(l===jt){let d=es(a,i,jt),u=a.slice(i+1,Math.max(i+1,d-1));if(u.length>0&&s===0&&(s=u.length),i=pt(a,d),i<e&&a.charCodeAt(i)===Ja&&(i=pt(a,i+1)),i<e&&a.charCodeAt(i)===ur){let h=i,m=Wl(a,i+1);i=m.end,!o&&a.slice(h,i).includes(`
`)&&(o=!0),u.length>0&&t.set(u,m.stack)}continue}if(l===ur){let d=i+1,u=a.indexOf(")",d);if(u<0)break;let h=a.slice(d,u).split(","),m=Number.parseInt(h[0]?.trim()??"",10),w=Number.parseInt(h[1]?.trim()??"",10),x=Number.parseInt(h[2]?.trim()??"",10);if(i=pt(a,u+1),i<e&&a.charCodeAt(i)===Ja&&(i=pt(a,i+1)),i<e&&a.charCodeAt(i)===Li&&(i=pt(a,i+1)),i>=e||a.charCodeAt(i)!==jt){i++;continue}let k=i+1,g=k;for(;g<e&&!(a.charCodeAt(g)===jt&&(g+1>=e||a.charCodeAt(g+1)===hr));)g++;let C=a.slice(k,g);if(i=Math.min(e,g+2),Number.isFinite(m)&&Number.isFinite(w)&&Number.isFinite(x)&&m>=1&&w>=1&&x>=1){let y=[];for(let M of C.split(/\r?\n/)){let P=M.trim();P.length>0&&y.push(P)}y.length>0&&(n.push({x0:m,y0:w,z0:x,rows:y}),r.add(x))}continue}i++}if(t.size===0||n.length===0||s===0)throw new Error("Invalid or empty .dmm file");let c=Array.from(r).sort((l,d)=>l-d);return{dict:t,blocks:n,zLevels:c,keyLen:s,tgm:o}}var _i=4096*4096;function Ei(a,e,i){if(![a,e,i].every(t=>Number.isSafeInteger(t)&&t>0)||a>4096||e>4096||a*e*i>_i)throw new Error(`DMM dimensions ${a}x${e}x${i} exceed browser limit`)}function Zl(a,e,i,t=_i){let{dict:n,blocks:r,zLevels:s,keyLen:o,tgm:c}=a,l=1,d=1;for(let m of r)if(m.z0===i){d=Math.max(d,m.y0+m.rows.length-1);for(let w of m.rows){let x=Math.floor(w.length/o);x>0&&(l=Math.max(l,m.x0+x-1))}}if(Ei(l,d,1),l*d>t)throw new Error("DMM exceeds browser tile budget");let u=new Array(l*d).fill(null),h=Object.create(null);for(let m of r){if(m.z0!==i)continue;let w=m.rows.length;for(let x=0;x<w;x++){let k=m.rows[x],g=m.y0+(w-1-x);if(g<1||g>d)continue;let C=Math.floor(k.length/o),y=(g-1)*l;for(let M=0;M<C;M++){let P=m.x0+M;if(P<1||P>l)continue;let _=k.slice(M*o,(M+1)*o),S=n.get(_);S&&(u[y+(P-1)]=_,_ in h||(h[_]=S))}}}return{path:e,sha256:"",tgm:c,width:l,height:d,z:i,z_levels:s,x:1,y:1,keys:u,dictionary:h}}function wn(a,e,i=_i){let t=Fl(a),n=new Map;for(let r of t.blocks){let s=n.get(r.z0);s?s.push(r):n.set(r.z0,[r])}return t.zLevels.map(r=>{let s=Zl({...t,blocks:n.get(r)},e,r,i);return i-=s.keys.length,s})}var Ul=200,Gl={1:4,4:2,2:8,8:1,5:6,6:10,10:9,9:5};var Xl={1:1,2:2,4:8,8:4,5:9,9:5,6:10,10:6},Yl={1:2,2:1,4:4,8:8,5:6,6:5,9:10,10:9};function De(a){return a==="/area"||a.startsWith("/area/")?"area":a==="/turf"||a.startsWith("/turf/")?"turf":a==="/obj"||a.startsWith("/obj/")?"obj":a==="/mob"||a.startsWith("/mob/")?"mob":"unknown"}function D(a,e=[]){return{kind:De(a),path:a,vars:e.map(i=>({key:i.key,value:i.value}))}}function ie(a){return{kind:a.kind||De(a.path),path:a.path,vars:a.vars.length?a.vars.map(e=>({key:e.key,value:e.value})):[]}}function Oe(a){return a===null?null:a.map(ie)}function kn(a,e){for(let i=0;i<a.vars.length;i++)if(a.vars[i].key===e)return a.vars[i].value}function ze(a,e,i){let t=ie(a),n=t.vars.findIndex(r=>r.key===e);return i===null?n>=0&&t.vars.splice(n,1):n>=0?t.vars[n].value=i:t.vars.push({key:e,value:i}),t}function Re(a,e){let i=kn(a,e);if(i===void 0)return;let t=i.trim();if(!/^-?\d+(?:\.\d+)?$/.test(t))return;let n=Number(t);return Number.isFinite(n)?n:void 0}function Sn(a){let e=Object.is(a,-0)?0:a;return Number.isInteger(e),String(e)}function ht(a,e){return a?.types[e]}function mr(a,e,i,t){let n=ie(a),r=Re(n,"dir");if(r!==void 0&&e[r]!==void 0)n=ze(n,"dir",String(e[r]));else if(r===void 0&&t&&(n.kind==="obj"||n.kind==="mob")){let d=ht(t,n.path)?.dir;if(d!==void 0&&e[d]!==void 0){let u=e[d];u!==d&&(n=ze(n,"dir",String(u)))}}let s=Re(n,"pixel_x"),o=Re(n,"pixel_y");if(s!==void 0||o!==void 0){let[d,u]=i(s??0,o??0);n=ze(n,"pixel_x",d===0?null:Sn(d)),n=ze(n,"pixel_y",u===0?null:Sn(u))}let c=Re(n,"pixel_w"),l=Re(n,"pixel_z");if(c!==void 0||l!==void 0){let[d,u]=i(c??0,l??0);n=ze(n,"pixel_w",d===0?null:Sn(d)),n=ze(n,"pixel_z",u===0?null:Sn(u))}return n}function gr(a,e){return mr(a,Gl,(i,t)=>[t,-i],e)}function Mn(a,e){return mr(a,Xl,(i,t)=>[-i,t],e)}function Pn(a,e){return mr(a,Yl,(i,t)=>[i,-t],e)}function rs(a,e){let i=a.height,t=a.width,n=new Array(i*t).fill(null);for(let r=0;r<a.height;r++)for(let s=0;s<a.width;s++){let o=a.tiles[r*a.width+s],c=r,l=a.width-1-s;n[l*i+c]=o?o.map(d=>gr(d,e)):null}return{width:i,height:t,tiles:n,label:a.label}}function as(a,e){let i=new Array(a.width*a.height).fill(null);for(let t=0;t<a.height;t++)for(let n=0;n<a.width;n++){let r=a.tiles[t*a.width+n],s=a.width-1-n;i[t*a.width+s]=r?r.map(o=>Mn(o,e)):null}return{width:a.width,height:a.height,tiles:i,label:a.label}}function ss(a,e){let i=new Array(a.width*a.height).fill(null);for(let t=0;t<a.height;t++)for(let n=0;n<a.width;n++){let r=a.tiles[t*a.width+n],s=a.height-1-t;i[s*a.width+n]=r?r.map(o=>Pn(o,e)):null}return{width:a.width,height:a.height,tiles:i,label:a.label}}function Ot(a){if(a===null)return"NULL";let e="";for(let i=0;i<a.length;i++){let t=a[i];if(i>0&&(e+=""),e+=t.kind+""+t.path,t.vars.length)for(let n=0;n<t.vars.length;n++)e+=""+t.vars[n].key+"="+t.vars[n].value}return e}function br(a,e){if(a===e)return!0;if(a===null||e===null||a.length!==e.length)return!1;for(let i=0;i<a.length;i++){let t=a[i],n=e[i];if(t.path!==n.path||t.kind!==n.kind||t.vars.length!==n.vars.length)return!1;for(let r=0;r<t.vars.length;r++)if(t.vars[r].key!==n.vars[r].key||t.vars[r].value!==n.vars[r].value)return!1}return!0}function ts(a,e){let i=a.path,t=ht(e,i),n=Re(a,"dir")??t?.dir??2;return a.kind==="turf"?"turf":a.kind==="area"?"area":/^\/obj\/structure\/cable(?:\/|$)/.test(i)?"cable":/^\/obj\/machinery\/atmospherics\/(?:pipe|components|unary|binary|trinary)(?:\/|$)/.test(i)?`pipe:${Pi(a,t)??Re(a,"piping_layer")??t?.piping_layer??2}`:/^\/obj\/structure\/disposalpipe(?:\/|$)/.test(i)?"disposalpipe":/^\/obj\/machinery\/door\/firedoor(?:\/|$)/.test(i)?"firedoor":/^\/obj\/machinery\/door(?:\/|$)/.test(i)?"door":/^\/obj\/(?:structure\/window|effect\/spawner\/structure\/window)(?:\/|$)/.test(i)?/fulltile|reinforced\/full|spawner\/structure\/window/.test(i)?"window:full":`window:${n}`:/^\/obj\/structure\/grille(?:\/|$)/.test(i)?"grille":/^\/obj\/structure\/lattice(?:\/|$)/.test(i)?"lattice":/^\/obj\/machinery\/light(?:\/|$)/.test(i)?`light:${n}`:/^\/obj\/machinery\/power\/apc(?:\/|$)/.test(i)?"apc":/^\/obj\/structure\/table(?:\/|$)/.test(i)?"table":/^\/obj\/structure\/chair(?:\/|$)/.test(i)?"chair":/^\/obj\/machinery\/computer(?:\/|$)/.test(i)?"computer":/^\/obj\/structure\/closet(?:\/|$)/.test(i)?"closet":/^\/obj\/effect\/turf_decal(?:\/|$)/.test(i)?`decal:${i}:${n}`:`exact:${i}:${n}`}function Ai(a,e,i,t){let n=[],r=a,s=e,o=Math.abs(i-a),c=Math.abs(t-e),l=a<i?1:-1,d=e<t?1:-1,u=o-c;for(;n.push({x:r,y:s}),!(r===i&&s===t);){let h=2*u;h>-c&&(u-=c,r+=l),h<o&&(u+=o,s+=d)}return n}function Tn(a,e,i,t,n){let r=Math.min(a,i),s=Math.max(a,i),o=Math.min(e,t),c=Math.max(e,t),l=[];for(let d=o;d<=c;d++)for(let u=r;u<=s;u++)(n||u===r||u===s||d===o||d===c)&&l.push({x:u,y:d});return l}function os(a,e,i,t,n=65536){if(!a.contains(e,i))return[];if(!t(a.getStack(e,i)))return[];let r=a.width*a.height,s=new Uint8Array(r),o=new Int32Array(Math.min(r,n+1)),c=new Int32Array(Math.min(r,n+1)),l=[],d=0,u=0,h=a.tileIndex(e,i);for(s[h]=1,o[u]=e,c[u]=i,u++;d<u&&l.length<n;){let m=o[d],w=c[d];d++,l.push({x:m,y:w});let x=[[m+1,w],[m-1,w],[m,w+1],[m,w-1]];for(let k=0;k<4;k++){let g=x[k][0],C=x[k][1];if(!a.contains(g,C))continue;let y=a.tileIndex(g,C);s[y]||t(a.getStack(g,C))&&(s[y]=1,u<o.length&&(o[u]=g,c[u]=C,u++))}}return l}function ls(a){return a.replace(/(?:[._-]?z\d+|_level\d+)$/i,"")||a}function is(a){let i=(a[0]??"merged").split(/[\\/]/).at(-1)?.replace(/\.dmm$/i,"")??"merged",t=ls(i);return a.length>1?`${t} (${a.length} files)`:i}function ns(a,e){let i=(a[0]??"").replace(/\\/g,"/"),t=i.lastIndexOf("/"),n=t>=0?i.slice(0,t):"_maps",s=(e?e.trim().replace(/[^\w.-]+/g,"_").replace(/^_+|_+$/g,""):ls((t>=0?i.slice(t+1):i).replace(/\.dmm$/i,"")||"station"))||"station",o=s.endsWith("_merged")?"":"_merged";return`${n}/${s}${o}.dmm`}var Fe=class a{path=null;sha256=null;tgm=!0;width;height;z;zLevels;zSources;zNames;displayTitle;suggestedSavePath;revision=1;savedRevision=1;diffTiles;lintHighlights=new Map;searchHighlights=new Set;player;layers=new Map;originals=new Map;diffByZ=new Map;dirtyIndices=new Set;dirtyAll=!0;undoStack=[];redoStack=[];activeBatch=null;constructor(e,i,t=1,n=[t]){this.width=Math.max(1,Math.floor(e)),this.height=Math.max(1,Math.floor(i)),this.z=t,this.zLevels=n.length?[...n]:[t],this.diffTiles=new Set,this.diffByZ.set(t,this.diffTiles)}static createBlank(e=32,i=32,t=1,n="/turf/open/floor/iron",r="/area/space"){let s=Array.from({length:Math.max(1,Math.min(32,t))},(u,h)=>h+1),o=new a(e,i,1,s),c=[D(n),D(r)],l=o.width*o.height;Ei(o.width,o.height,s.length);let d=new Array(l).fill(c);for(let u of s)o.layers.set(u,d),o.originals.set(u,d),o.diffByZ.set(u,new Set);return o.diffTiles=o.diffByZ.get(1),o.dirtyAll=!0,o}static createStarterStation(){let t=new a(32,24,1,[1]),n=768,r=[D("/turf/open/space"),D("/area/space")],s=[D("/turf/open/floor/iron"),D("/area/station/hallway/primary")],o=[D("/turf/closed/wall"),D("/area/station/hallway/primary")],c=[D("/turf/open/floor/iron/white"),D("/area/station/medical/medbay")],l=[D("/turf/closed/wall"),D("/area/station/medical/medbay")],d=[D("/turf/open/floor/plating"),D("/area/station/engineering")],u=[D("/turf/open/floor/hazard"),D("/area/station/engineering")],h=[D("/turf/closed/wall"),D("/area/station/engineering")],m=[D("/turf/closed/wall/r_wall"),D("/area/station/command/bridge")],w=[D("/turf/open/floor/iron/dark"),D("/area/station/command/bridge")],x=S=>[D("/obj/structure/grille"),D("/obj/structure/window/reinforced/fulltile"),D("/turf/open/floor/plating"),D(S)],k=x("/area/station/hallway/primary"),g=x("/area/station/medical/medbay"),C=x("/area/station/command/bridge"),y=new Array(n).fill(r),M=(S,L,E)=>{y[(L-1)*32+(S-1)]=E},P=(S,L,...E)=>{let V=(L-1)*32+(S-1),A=y[V]??r;y[V]=[...E,...A]};for(let S=4;S<=21;S++)for(let L=4;L<=29;L++){if(L>=21){L===21||L===29||S===4||S===21?(S===4||S===21)&&L>=24&&L<=26||L===29&&S>=10&&S<=14?M(L,S,C):M(L,S,m):M(L,S,w);continue}if(L<=11&&S>=15){L===4||L===11||S===15||S===21?S===21&&(L===6||L===7)?M(L,S,g):M(L,S,l):M(L,S,c);continue}if(L<=11&&S<=10){M(L,S,L===4||L===11||S===4||S===10?h:d);continue}L===4||S===4||S===21?(S===4||S===21)&&L>=14&&L<=17?M(L,S,k):M(L,S,o):M(L,S,s)}M(8,9,u),M(6,7,u),M(4,12,[D("/obj/machinery/door/airlock/external",[{key:"dir",value:"4"}]),D("/turf/open/floor/plating"),D("/area/station/hallway/primary")]),M(8,15,[D("/obj/machinery/door/airlock/medical",[{key:"dir",value:"2"}]),...c]),M(8,10,[D("/obj/machinery/door/airlock/engineering",[{key:"dir",value:"2"}]),...d]),M(21,12,[D("/obj/machinery/door/airlock/command",[{key:"dir",value:"4"}]),...w]);let _=(S,L,E,V,A="segment")=>{P(S,L,D("/obj/structure/cable",[{key:"icon_state",value:E}]),D("/obj/machinery/atmospherics/pipe/smart/manifold4w/supply/hidden/layer4",[{key:"piping_layer",value:"4"},{key:"dir",value:String(V)}]),D("/obj/machinery/atmospherics/pipe/smart/manifold4w/scrubbers/hidden/layer2",[{key:"piping_layer",value:"2"},{key:"dir",value:String(V)}]),D(`/obj/structure/disposalpipe/${A}`,[{key:"dir",value:String(V)}]))};P(6,6,D("/obj/machinery/power/terminal",[{key:"dir",value:"8"}]),D("/obj/structure/cable",[{key:"icon_state",value:"0-4"}])),_(7,6,"4-8",4),_(8,6,"1-8",9);for(let S=7;S<=11;S++)_(8,S,"1-2",2);_(8,12,"2-4",6);for(let S=9;S<=25;S++)_(S,12,"4-8",4);return _(26,12,"0-8",4,"trunk"),P(5,19,D("/obj/structure/bed")),P(5,17,D("/obj/structure/bed")),P(9,20,D("/obj/machinery/computer/med_data",[{key:"dir",value:"2"}])),P(9,19,D("/obj/structure/chair/office",[{key:"dir",value:"1"}])),P(10,20,D("/obj/structure/closet/medical")),P(7,20,D("/obj/machinery/light",[{key:"dir",value:"1"}])),P(6,16,D("/obj/machinery/atmospherics/components/unary/vent_pump/on/layer4",[{key:"dir",value:"2"}])),P(5,9,D("/obj/machinery/power/apc",[{key:"dir",value:"1"}])),P(6,9,D("/obj/structure/closet/engineering")),P(9,9,D("/obj/machinery/light",[{key:"dir",value:"1"}])),P(5,8,D("/obj/machinery/computer/power",[{key:"dir",value:"4"}])),P(6,8,D("/obj/structure/chair",[{key:"dir",value:"8"}])),P(5,6,D("/obj/machinery/power/smes/engineering")),P(10,6,D("/obj/structure/closet/crate")),P(5,12,D("/obj/effect/turf_decal",[{key:"dir",value:"8"}])),P(20,12,D("/obj/effect/turf_decal/tile/blue",[{key:"dir",value:"4"}])),P(15,12,D("/obj/effect/landmark/start")),P(6,14,D("/obj/machinery/light",[{key:"dir",value:"1"}])),P(12,20,D("/obj/machinery/vending")),P(13,20,D("/obj/machinery/disposal/bin")),P(15,20,D("/obj/machinery/light",[{key:"dir",value:"1"}])),P(18,20,D("/obj/machinery/power/apc",[{key:"dir",value:"1"}])),P(19,20,D("/obj/machinery/light",[{key:"dir",value:"1"}])),P(14,16,D("/obj/structure/table")),P(15,16,D("/obj/structure/table")),P(16,16,D("/obj/structure/table")),P(14,15,D("/obj/structure/chair",[{key:"dir",value:"1"}])),P(16,15,D("/obj/structure/chair",[{key:"dir",value:"1"}])),P(15,17,D("/obj/structure/chair",[{key:"dir",value:"2"}])),P(15,7,D("/obj/structure/table")),P(16,7,D("/obj/structure/table")),P(15,6,D("/obj/structure/chair",[{key:"dir",value:"1"}])),P(12,5,D("/obj/structure/closet")),P(13,5,D("/obj/structure/closet")),P(15,5,D("/obj/machinery/light",[{key:"dir",value:"2"}])),P(19,5,D("/obj/machinery/light",[{key:"dir",value:"2"}])),P(24,16,D("/obj/machinery/computer/communications",[{key:"dir",value:"2"}])),P(25,16,D("/obj/machinery/computer/crew",[{key:"dir",value:"2"}])),P(26,16,D("/obj/machinery/computer/security",[{key:"dir",value:"2"}])),P(24,15,D("/obj/structure/chair/office",[{key:"dir",value:"1"}])),P(25,15,D("/obj/structure/chair/office",[{key:"dir",value:"1"}])),P(26,15,D("/obj/structure/chair/office",[{key:"dir",value:"1"}])),P(25,13,D("/mob/living/carbon/human",[{key:"dir",value:"2"}])),P(24,8,D("/obj/structure/table")),P(25,8,D("/obj/structure/table")),P(26,8,D("/obj/structure/table")),P(25,9,D("/obj/structure/chair/office",[{key:"dir",value:"2"}])),P(22,19,D("/obj/structure/closet/command")),P(22,18,D("/obj/structure/closet")),P(22,6,D("/obj/structure/closet/security")),P(23,20,D("/obj/machinery/power/apc",[{key:"dir",value:"1"}])),P(25,20,D("/obj/machinery/light",[{key:"dir",value:"1"}])),P(25,5,D("/obj/machinery/light",[{key:"dir",value:"2"}])),P(26,10,D("/obj/machinery/atmospherics/components/unary/vent_scrubber/on/layer2",[{key:"dir",value:"1"}])),t.layers.set(1,y),t.originals.set(1,y),t.diffByZ.set(1,new Set),t.diffTiles=t.diffByZ.get(1),t.savedRevision=t.revision,t.dirtyAll=!0,t}static fromFullMap(e){let i=e.z_levels?.length?[...e.z_levels]:[e.z||1],t=new a(e.width,e.height,e.z||i[0],i);return t.path=e.path,t.sha256=e.sha256,t.tgm=e.tgm,t.loadZLevel(e),t.savedRevision=t.revision,t}static fromMergedMap(e,i,t){let n=e.z_levels?.length?[...e.z_levels]:[1],r=new a(e.width,e.height,1,n);if(r.tgm=!0,r.loadZLevelPadded(e.first_layer,1,!0),t&&t.length>0&&(r.zNames=new Map,t.forEach((s,o)=>{s&&s.trim()&&r.zNames.set(o+1,s.trim())})),e.saved_path&&e.sha256)r.path=e.saved_path,r.sha256=e.sha256,r.zSources=void 0,r.displayTitle=void 0,r.suggestedSavePath=e.saved_path;else{r.path=null,r.sha256=null,r.zSources=new Map;for(let o of e.sources)r.zSources.set(o.z,{path:o.path,sourceZ:o.source_z});let s=Array.from(new Set(e.sources.map(o=>o.path)));r.displayTitle=i?.trim()||is(s),r.suggestedSavePath=ns(s,i)}return r.savedRevision=r.revision,r.dirtyAll=!0,r}static mergeParsedMaps(e){if(!e.length)throw new Error("mergeParsedMaps requires at least one .dmm map");let i=[],t=1,n=1,r=_i;for(let c of e){let l=wn(c.text,c.name,r);for(let d of l)t=Math.max(t,d.width),n=Math.max(n,d.height),Ei(t,n,i.length+1),r-=d.keys.length,i.push(d)}let s=i.map((c,l)=>l+1),o=new a(t,n,1,s);o.path=null,o.sha256=null,o.tgm=!0,o.displayTitle=is(e.map(c=>c.name)),o.suggestedSavePath=ns(e.map(c=>c.name));for(let c=0;c<i.length;c++)o.loadZLevelPadded(i[c],c+1,c===0);return o.switchZ(1),o.savedRevision=o.revision,o.dirtyAll=!0,o}get isMerged(){return!!(this.zSources&&this.zSources.size>0)}loadZLevel(e,i){let t=i?.switchTo??!0,n=i?.targetZ??(e.z||1);this.layers.size===0?(this.path=e.path,this.sha256=e.sha256,this.tgm=e.tgm,this.width=e.width,this.height=e.height,e.z_levels?.length&&(this.zLevels=[...e.z_levels])):e.z_levels?.length&&!this.zSources&&(this.zLevels=[...e.z_levels]),this.installLayer(e,n,t,null)}loadZLevelPadded(e,i,t=!0){this.installLayer(e,i,t,[D("/turf/open/space"),D("/area/space")])}installLayer(e,i,t,n){Ei(this.width,this.height,this.layers.size+ +!this.layers.has(i));let r=new Map;for(let[d,u]of Object.entries(e.dictionary))r.set(d,u.map(h=>({kind:h.kind||De(h.path),path:h.path,vars:h.vars?.map(m=>({key:m.key,value:m.value}))??[]})));let s=new Array(this.width*this.height).fill(n),o=Math.min(this.width,e.width),c=Math.min(this.height,e.height);for(let d=0;d<c;d++)for(let u=0;u<o;u++){let h=e.keys[d*e.width+u];h!=null&&(s[d*this.width+u]=r.get(h)??n)}this.layers.set(i,s),this.originals.set(i,s),this.zLevels.includes(i)||(this.zLevels=[...this.zLevels,i].sort((d,u)=>d-u));let l=new Set;this.diffByZ.set(i,l),t&&(this.z=i),this.z===i&&(this.diffTiles=l),this.markAllDirty(),this.revision++}hasZLoaded(e){return this.layers.has(e)}hasOpenspaceTurf(e=this.z){let i=this.layers.get(e);if(!i)return!1;let t=new Set;for(let n=0;n<i.length;n++){let r=i[n];if(!(!r||t.has(r))){t.add(r);for(let s=0;s<r.length;s++){let o=r[s];if((o.kind==="turf"||o.path.startsWith("/turf"))&&(o.path==="/turf/open/openspace"||o.path.startsWith("/turf/open/openspace/")))return!0}}}return!1}switchZ(e){if(!this.layers.has(e))return!1;if(this.z===e)return!0;this.z=e;let i=this.diffByZ.get(e);return i||(i=new Set,this.diffByZ.set(e,i)),this.diffTiles=i,this.dirtyAll=!0,this.dirtyIndices.clear(),this.revision++,!0}contains(e,i){return e>=1&&e<=this.width&&i>=1&&i<=this.height}tileIndex(e,i){return(i-1)*this.width+(e-1)}tileCoords(e){return{x:e%this.width+1,y:Math.floor(e/this.width)+1}}getStack(e,i,t=this.z){if(!this.contains(e,i))return null;let n=this.layers.get(t);return n?n[(i-1)*this.width+(e-1)]??null:null}getOriginalStack(e,i,t=this.z){if(!this.contains(e,i))return null;let n=this.originals.get(t);return n?n[(i-1)*this.width+(e-1)]??null:null}consumeDirty(){if(this.dirtyAll)return this.dirtyAll=!1,this.dirtyIndices.clear(),"all";if(this.dirtyIndices.size===0)return this.dirtyIndices;let e=new Set(this.dirtyIndices);return this.dirtyIndices.clear(),e}markAllDirty(){this.dirtyAll=!0,this.dirtyIndices.clear()}get totalChangedTiles(){let e=0;for(let i of this.diffByZ.values())e+=i.size;return e}get dirty(){return this.totalChangedTiles>0}get canUndo(){return this.undoStack.length>0}get canRedo(){return this.redoStack.length>0}beginBatch(e){if(this.activeBatch){this.activeBatch.depth++;return}this.activeBatch={label:e,depth:1,byKey:new Map}}commitBatch(){if(!this.activeBatch||(this.activeBatch.depth--,this.activeBatch.depth>0))return;let e=this.activeBatch;this.activeBatch=null;let i=[];for(let t of e.byKey.values())br(t.before,t.after)||i.push(t);i.length&&(this.undoStack.push({label:e.label,entries:i}),this.undoStack.length>Ul&&this.undoStack.shift(),this.redoStack.length=0)}abortBatch(){if(!this.activeBatch)return;let e=this.activeBatch;this.activeBatch=null;for(let i of e.byKey.values())this.applyDirect(i.z,i.idx,i.before)}applyDirect(e,i,t){let n=this.layers.get(e);if(!n)return;n===this.originals.get(e)&&(n=n.slice(),this.layers.set(e,n)),n[i]=t;let r=this.originals.get(e)?.[i]??null,s=this.diffByZ.get(e);s||(s=new Set,this.diffByZ.set(e,s)),br(t,r)?s.delete(i):s.add(i),e===this.z&&(this.diffTiles=s,this.dirtyAll||this.dirtyIndices.add(i)),this.revision++}setTileStack(e,i,t,n=this.z){if(!this.contains(e,i))return!1;let r=this.layers.get(n);if(!r)return!1;let s=this.tileIndex(e,i),o=r[s]??null,c=Oe(t);if(br(o,c))return!1;let l=!this.activeBatch;l&&this.beginBatch("edit");let d=`${n}:${s}`,u=this.activeBatch.byKey.get(d);return u?u.after=c:this.activeBatch.byKey.set(d,{z:n,idx:s,before:Oe(o),after:c}),this.applyDirect(n,s,c),l&&this.commitBatch(),!0}paintPrefab(e,i,t,n="replace_same",r,s){if(!this.contains(e,i))return!1;let o=this.getStack(e,i);if(o===null)return!1;let c=ie(t);c.kind=c.kind||De(c.path);let l=ht(r,c.path);if(s&&Pt(c,s,l))return!1;let d=o.map(ie);if(c.kind==="area"){let h=d.findIndex(m=>m.kind==="area");return h>=0?d[h]=c:d.push(c),this.setTileStack(e,i,d)}if(c.kind==="turf"){let h=d.findIndex(m=>m.kind==="turf");if(h>=0)d[h]=c;else{let m=d.findIndex(w=>w.kind==="area");m>=0?d.splice(m,0,c):d.push(c)}return this.setTileStack(e,i,d)}if(n==="replace_layer"){let h=dt(c,l);for(let m=d.length-1;m>=0;m--){if(d[m].kind==="turf"||d[m].kind==="area")continue;let w=ht(r,d[m].path);dt(d[m],w)===h&&(!s||!Pt(d[m],s,w))&&d.splice(m,1)}}else if(n==="replace_same"){let h=ts(c,r),m=!1;for(let w=d.length-1;w>=0;w--){if(d[w].kind==="turf"||d[w].kind==="area")continue;let x=ht(r,d[w].path);if(!(s&&Pt(d[w],s,x))&&ts(d[w],r)===h){d[w]=c,m=!0;break}}if(m)return this.setTileStack(e,i,d)}let u=d.findIndex(h=>h.kind==="turf"||h.kind==="area");return u>=0?d.splice(u,0,c):d.push(c),this.setTileStack(e,i,d)}eraseTopVisible(e,i,t,n,r="/turf/open/space"){let s=this.getStack(e,i);if(!s||s.length===0)return!1;let o=s.map(ie);for(let l=o.length-1;l>=0;l--){let d=o[l];if(d.kind==="turf"||d.kind==="area")continue;let u=ht(n,d.path);if(ut(d,t,u)&&!Pt(d,t,u))return o.splice(l,1),this.setTileStack(e,i,o)}let c=o.findIndex(l=>l.kind==="turf");if(c>=0){let l=o[c],d=ht(n,l.path);if(ut(l,t,d)&&!Pt(l,t,d)&&l.path!==r)return o[c]=D(r),this.setTileStack(e,i,o)}return!1}eraseCategory(e,i,t,n,r="/turf/open/space"){let s=this.getStack(e,i);if(!s)return!1;let o=s.map(ie),c=!1;if(t==="turf"){let l=o.findIndex(d=>d.kind==="turf");l>=0&&o[l].path!==r&&(o[l]=D(r),c=!0)}else if(t==="area"){let l=o.findIndex(d=>d.kind==="area");l>=0&&o[l].path!=="/area/space"&&(o[l]=D("/area/space"),c=!0)}else for(let l=o.length-1;l>=0;l--){let d=o[l];d.kind==="turf"||d.kind==="area"||dt(d,ht(n,d.path))===t&&(o.splice(l,1),c=!0)}return c?this.setTileStack(e,i,o):!1}eraseRect(e,i,t,n,r,s){let o=Math.max(1,Math.min(e,t)),c=Math.min(this.width,Math.max(e,t)),l=Math.max(1,Math.min(i,n)),d=Math.min(this.height,Math.max(i,n)),u=0;this.beginBatch("erase_rect");for(let h=l;h<=d;h++)for(let m=o;m<=c;m++)this.eraseTopVisible(m,h,r,s)&&u++;return this.commitBatch(),u}mutateVar(e,i,t,n,r){let s=this.getStack(e,i);if(!s||t<0||t>=s.length)return!1;let o=s.map(ie);return o[t]=ze(o[t],n,r),this.setTileStack(e,i,o)}replaceStackItemPath(e,i,t,n){let r=this.getStack(e,i);if(!r||t<0||t>=r.length)return!1;let s=r.map(ie);return s[t]={...s[t],kind:De(n),path:n},this.setTileStack(e,i,s)}reorderStack(e,i,t,n){let r=this.getStack(e,i);if(!r||t<0||t>=r.length||n<0||n>=r.length||t===n)return!1;let s=r.map(ie),[o]=s.splice(t,1);return s.splice(n,0,o),this.setTileStack(e,i,s)}deleteStackItem(e,i,t){let n=this.getStack(e,i);if(!n||t<0||t>=n.length)return!1;let r=n[t];if(r.kind==="turf"&&n.filter(o=>o.kind==="turf").length<=1||r.kind==="area"&&n.filter(o=>o.kind==="area").length<=1)return!1;let s=n.map(ie);return s.splice(t,1),this.setTileStack(e,i,s)}duplicateStackItem(e,i,t){let n=this.getStack(e,i);if(!n||t<0||t>=n.length)return!1;let r=n[t];if(r.kind==="turf"||r.kind==="area")return!1;let s=n.map(ie);return s.splice(t+1,0,ie(r)),this.setTileStack(e,i,s)}addStackItem(e,i,t){return this.paintPrefab(e,i,t,"add")}sanitizePrefab(e,i,t,n){let r=this.getStack(e,i);if(!r||t<0||t>=r.length)return 0;let s=r[t],o=s.vars.filter(d=>{let u=n[d.key];return u===void 0?!0:d.value.trim()!==u.trim()}),c=s.vars.length-o.length;if(c<=0)return 0;let l=r.map(ie);return l[t].vars=o.map(d=>({key:d.key,value:d.value})),this.setTileStack(e,i,l),c}sanitizeTile(e,i,t){let n=this.getStack(e,i);if(!n)return 0;let r=0,s=n.map(o=>{let c=t(o.path);if(!c||!o.vars.length)return ie(o);let l=o.vars.filter(d=>{let u=c[d.key];return u===void 0||d.value.trim()!==u.trim()});return r+=o.vars.length-l.length,{kind:o.kind,path:o.path,vars:l.map(d=>({key:d.key,value:d.value}))}});return r>0&&this.setTileStack(e,i,s),r}undo(){this.activeBatch&&this.commitBatch();let e=this.undoStack.pop();if(!e)return!1;for(let i=e.entries.length-1;i>=0;i--){let t=e.entries[i];this.applyDirect(t.z,t.idx,Oe(t.before))}return this.redoStack.push(e),!0}redo(){this.activeBatch&&this.commitBatch();let e=this.redoStack.pop();if(!e)return!1;for(let i=0;i<e.entries.length;i++){let t=e.entries[i];this.applyDirect(t.z,t.idx,Oe(t.after))}return this.undoStack.push(e),!0}copyRegion(e,i,t,n){let r=Math.max(1,Math.min(e,t)),s=Math.min(this.width,Math.max(e,t)),o=Math.max(1,Math.min(i,n)),c=Math.min(this.height,Math.max(i,n)),l=Math.max(1,s-r+1),d=Math.max(1,c-o+1),u=new Array(l*d).fill(null);for(let h=0;h<d;h++)for(let m=0;m<l;m++)u[h*l+m]=Oe(this.getStack(r+m,o+h));return{width:l,height:d,tiles:u,label:`${l}×${d} (${r},${o})`}}pasteBlock(e,i,t,n="replace",r){let s=0;this.beginBatch("paste");for(let o=0;o<t.height;o++)for(let c=0;c<t.width;c++){let l=e+c,d=i+o;if(!this.contains(l,d))continue;let u=t.tiles[o*t.width+c];if(u)if(n==="replace")this.setTileStack(l,d,u)&&s++;else{let h=!1;for(let m of u)m.kind!=="area"&&(m.kind==="turf"&&m.path.includes("/space")||this.paintPrefab(l,d,m,"replace_same",r)&&(h=!0));h&&s++}}return this.commitBatch(),s}pickTopVisible(e,i,t,n){let r=this.getStack(e,i);if(!r)return null;for(let o=r.length-1;o>=0;o--){let c=r[o];if(c.kind!=="area"&&ut(c,t,ht(n,c.path)))return ie(c)}let s=r.find(o=>o.kind==="turf");return s?ie(s):r[0]?ie(r[0]):null}buildDiffEdits(e=!0){let i=new Map,t=[];for(let[n,r]of this.diffByZ.entries()){let s=this.layers.get(n);if(!(!s||r.size===0))for(let o of r){let c=s[o];if(!c)continue;let{x:l,y:d}=this.tileCoords(o);if(!e){t.push({x:l,y:d,z:n,stack:c.map(ie)});continue}let u=Ot(c),h=i.get(u);h?(h.repeat??=[],h.repeat.push([l,d,n])):i.set(u,{x:l,y:d,z:n,stack:c.map(ie)})}}return e?Array.from(i.values()):t}buildAllEdits(){let e=new Map;for(let[i,t]of this.layers.entries())for(let n=0;n<t.length;n++){let r=t[n];if(!r)continue;let{x:s,y:o}=this.tileCoords(n),c=Ot(r),l=e.get(c);l?(l.repeat??=[],l.repeat.push([s,o,i])):e.set(c,{x:s,y:o,z:i,stack:r.map(ie)})}return Array.from(e.values())}buildSavePayload(e){if(!this.path||!this.sha256)throw new Error("Cannot save in-place: map has no workspace path or sha256");return{path:this.path,sha256:this.sha256,edits:this.buildDiffEdits(e?.groupRepeats??!0),...e?.sanitize!==void 0&&{sanitize:e.sanitize},...e?.pruneUnusedKeys!==void 0&&{prune_unused_keys:e.pruneUnusedKeys},...e?.dme&&{dme:e.dme}}}buildExportFullPayload(e){return this.path&&this.sha256?this.buildSavePayload(e):{width:this.width,height:this.height,edits:this.buildAllEdits(),...e?.sanitize!==void 0&&{sanitize:e.sanitize},...e?.pruneUnusedKeys!==void 0&&{prune_unused_keys:e.pruneUnusedKeys},...e?.dme&&{dme:e.dme}}}serializeTgm(){return this.exportToTgmString()}exportToTgmString(){let e="abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ",i=e.length,t=C=>{if(!C.vars||C.vars.length===0)return C.path;let y=C.vars.map(M=>`	${M.key} = ${M.value}`).join(`;
`);return`${C.path}{
${y}
	}`},n=[D("/turf/open/space"),D("/area/space")],r=new Map,s=[],o=this.getLoadedZLevels(),c=[],l=new Set,d=!1;for(let C of o){let y=this.layers.get(C);if(y)for(let M=0;M<y.length;M++){let P=y[M];if(!P){d=!0;continue}let _=Ot(P);l.has(_)||(l.add(_),c.push({canonical:_,stack:P}))}}if(d||c.length===0){let C=Ot(n);l.has(C)||(l.add(C),c.push({canonical:C,stack:n}))}let u=1,h=i;for(;h<Math.max(1,c.length);)u++,h*=i;let m=C=>{let y=C,M="";for(let P=0;P<u;P++)M=e[y%i]+M,y=Math.floor(y/i);return M};c.forEach(({canonical:C,stack:y},M)=>{let P=m(M);r.set(C,P),s.push({key:P,stack:y})});let w=["//MAP CONVERTED BY dmm2tgm.py THIS HEADER COMMENT PREVENTS RECONVERSION, DO NOT REMOVE"];for(let C of s)w.push(`"${C.key}" = (`),C.stack.forEach((y,M)=>{let P=M<C.stack.length-1?",":")";w.push(`${t(y)}${P}`)});w.push("");let x=r.get(Ot(n))??s[0]?.key??m(0),g=this.width*this.height*o.length<=2e6;for(let C of o){let y=this.layers.get(C);if(y)if(g)for(let M=1;M<=this.width;M++){w.push(`(${M},1,${C}) = {"`);for(let P=this.height;P>=1;P--){let _=y[this.tileIndex(M,P)],S=_?r.get(Ot(_))??x:x;w.push(S)}w.push('"}')}else{w.push(`(1,1,${C}) = {"`);for(let M=this.height;M>=1;M--){let P="";for(let _=1;_<=this.width;_++){let S=y[this.tileIndex(_,M)];P+=S?r.get(Ot(S))??x:x}w.push(P)}w.push('"}')}}return w.join(`
`)+`
`}markSaved(e){e&&(this.sha256=e);for(let[i,t]of this.diffByZ.entries()){let n=this.layers.get(i);n&&this.originals.set(i,n),t.clear()}this.savedRevision=this.revision,this.dirtyAll=!0}collectAllPaths(){let e=new Set,i=new Set;for(let t of this.layers.values())for(let n=0;n<t.length;n++){let r=t[n];if(!(!r||e.has(r))){e.add(r);for(let s=0;s<r.length;s++)i.add(r[s].path)}}return i}getLoadedZLevels(){return Array.from(this.layers.keys()).sort((e,i)=>e-i)}toDraftSnapshot(){return{format:"dmrun-world-doc-v2",path:this.path,sha256:this.sha256,width:this.width,height:this.height,z:this.z,z_levels:[...this.zLevels],edits:this.path&&this.sha256&&!this.zSources?this.buildDiffEdits(!0):this.buildAllEdits(),updated_at:Date.now()}}applyDraftSnapshot(e){if(e.format!=="dmrun-world-doc-v2")throw new Error("Unsupported draft format");let i=0;this.beginBatch("restore_draft");for(let t of e.edits)if(this.hasZLoaded(t.z)&&this.setTileStack(t.x,t.y,t.stack,t.z)&&i++,t.repeat)for(let[n,r,s]of t.repeat)this.hasZLoaded(s)&&this.setTileStack(n,r,t.stack,s)&&i++;return this.commitBatch(),i}};var Cn=1,ql=2,ds=4,Kl=8,Jl=16,us=1,ps=2,hs=4,fs=8,bs=16,ms=32,gs=64,vs=128,Ql=/\/(wall|r_wall|table|window|grille|carpet|catwalk|shuttle|mineral|sandstone|cult|wood|titanium|plastitanium|abductor|clockwork|lattice|railing)(\/|$)/i,ec=/^(.+)-(\d+)$/,tc=/^\/turf\/closed\/wall(\/|$)/i,ic=/^\/obj\/(machinery\/door\/airlock|structure\/window\/(reinforced\/)?fulltile|effect\/spawner\/structure\/window)(\/|$)/i;function ys(a,e){let i=ri(a,e);if(i)return i;if(!a||a.type_count===0)return Ea(e)}function vr(a,e){if(a.vars?.length)for(let i=a.vars.length-1;i>=0;i--){let t=a.vars[i];if(t.key===e){let n=t.value.trim();return!n||n==="null"?"":n.length>=2&&(n.startsWith('"')&&n.endsWith('"')||n.startsWith("'")&&n.endsWith("'"))?n.slice(1,-1):n}}}function cs(a,e){if(a.vars?.length)for(let i=a.vars.length-1;i>=0;i--){let t=a.vars[i];if(t.key===e){let n=Number(t.value.trim());return Number.isFinite(n)?n:void 0}}}function nc(a,e){let i=cs(a,"smoothing_flags");if(i!==void 0)return i|0;if(e?.smoothing_flags)return e.smoothing_flags|0;let t=cs(a,"smooth");if(t&&t>0){let r=Cn;return t&4&&(r|=ql),t&8&&(r|=ds),r}let n=vr(a,"icon_state")??e?.icon_state??"";return e?.base_icon_state&&n===`${e.base_icon_state}-0`||n.endsWith("-0")&&Ql.test(a.path||"")?Cn:0}function rc(a,e){let i=vr(a,"base_icon_state");if(i)return i;if(e?.base_icon_state)return e.base_icon_state;let t=vr(a,"icon_state")??e?.icon_state??"";if(!t)return"";let n=ec.exec(t);return n?n[1]:t}function yr(a){let i=(a.startsWith("/")?a.slice(1):a).split("/");return i.length>=4&&i[0]==="turf"&&i[1]==="open"&&i[2]==="floor"?"/"+i.slice(0,4).join("/"):"/"+i.slice(0,Math.min(3,i.length)).join("/")}function ac(a,e,i){let t=i?.smoothing_groups,n=e.path||"";for(let r=0;r<a.length;r++){let s=a[r];if(s&&(t&&t.length>0&&t.includes(s)||s.charCodeAt(0)===47&&(n===s||n.startsWith(s+"/"))))return!0}return!1}function sc(a,e,i,t,n,r,s){if(r.kind==="area"||r.path.startsWith("/area"))return!1;let o=e?.can_smooth_with,c=e?.smoothing_groups;if(o&&o.length>0)return!!(ac(o,r,s)||!s&&r.path===a.path);if(c&&c.length>0){let l=s?.smoothing_groups;if(l&&l.length>0){for(let d=0;d<c.length;d++)if(l.includes(c[d]))return!0;return!1}if(s)return!1}return!!(r.path===a.path||r.kind===a.kind&&yr(r.path)===i||(n&Kl)!==0&&yr(r.path)===i||t&&ic.test(r.path))}function oc(a,e,i,t,n,r,s){let o=(r&ds)!==0,c=yr(t.path||""),l=tc.test(t.path||""),d=(k,g)=>{if(k<1||k>a.width||g<1||g>a.height)return o;let C=a.getStack(k,g);if(!C||C.length===0)return!1;for(let y=0;y<C.length;y++){let M=C[y];if(M.kind==="area")continue;let P=ys(s,M.path);if(sc(t,n,c,l,r,M,P))return!0}return!1},u=d(e,i+1),h=d(e,i-1),m=d(e+1,i),w=d(e-1,i),x=(u?us:0)|(h?ps:0)|(m?hs:0)|(w?fs:0);return u&&m&&d(e+1,i+1)&&(x|=bs),u&&w&&d(e-1,i+1)&&(x|=ms),h&&m&&d(e+1,i-1)&&(x|=gs),h&&w&&d(e-1,i-1)&&(x|=vs),x}function lc(a){let e=(a&us)!==0,i=(a&ps)!==0,t=(a&hs)!==0,n=(a&fs)!==0,r=(a&bs)!==0,s=(a&ms)!==0,o=(a&gs)!==0,c=(a&vs)!==0;return[{state:e&&n?s?"1-f":"1-nw":e?"1-n":n?"1-w":"1-i",dir:2},{state:e&&t?r?"2-f":"2-ne":e?"2-n":t?"2-e":"2-i",dir:2},{state:i&&n?c?"3-f":"3-sw":i?"3-s":n?"3-w":"3-i",dir:2},{state:i&&t?o?"4-f":"4-se":i?"4-s":t?"4-e":"4-i",dir:2}]}function xs(a,e,i,t,n){if(t.kind==="area"||t.kind==="mob")return;let r=ys(n,t.path),s=nc(t,r);if(s===0)return;let o=oc(a,e,i,t,r,s,n);if((s&Jl)!==0&&(s&Cn)===0)return lc(o);let c=rc(t,r);if(c)return[{state:`${c}-${o}`,dir:2}]}var Ri=8,Ii=16,xr=8192,cc=/^(.+)-(\d+)$/,dc=`#version 300 es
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
`,uc=`#version 300 es
precision highp float;
precision highp int;
precision highp sampler2D;

in vec2 v_uv;
in vec4 v_color;
flat in int v_texSlot;

uniform sampler2D u_tex[${Ri}];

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
`;function ws(a){let e=Math.round(Math.max(0,Math.min(1,a[0]))*255),i=Math.round(Math.max(0,Math.min(1,a[1]))*255),t=Math.round(Math.max(0,Math.min(1,a[2]))*255),n=Math.max(0,Math.min(1,a[3]));return`rgba(${e},${i},${t},${n})`}function pc(a){return typeof HTMLImageElement<"u"&&a instanceof HTMLImageElement?{w:a.naturalWidth||a.width||1,h:a.naturalHeight||a.height||1}:{w:a.width||1,h:a.height||1}}function hc(a){let e=a.replace(/^\/area\/?/,"");if(!e)return"area";let i=e.split("/");return i.length<=2?i.join("/"):i.slice(-2).join("/")}function kr(a){return a==="/area/space"||a.startsWith("/area/space/")||a==="/area/template_noop"}function Ps(a){return a==="/turf/open/openspace"||a.startsWith("/turf/open/openspace/")}function Ss(a){if(!a)return!1;for(let e=0;e<a.length;e++){let i=a[e];if((i.kind==="turf"||i.path.startsWith("/turf"))&&Ps(i.path))return!0}return!1}function wr(a,e){return[a[0]*e[0],a[1]*e[1],a[2]*e[2],a[3]]}var fc=[.68,.72,.8],bc=[.48,.52,.62];function ks(a){switch(a){case"area":return 1;case"turf":return 2;case"decals":return 2.04;case"disposals":return 2.35;case"pipes":return 2.4;case"cables":return 2.44;case"objects":return 3;case"mobs":return 4;case"helpers":return 10}}function Sr(a){switch(a){case"turf":return{w:32,h:32,ox:0,oy:0};case"decals":return{w:28,h:28,ox:2,oy:2};case"cables":return{w:12,h:12,ox:4,oy:10};case"pipes":return{w:12,h:12,ox:16,oy:10};case"disposals":return{w:14,h:14,ox:9,oy:9};case"helpers":return{w:12,h:12,ox:18,oy:18};case"mobs":return{w:20,h:24,ox:6,oy:4};default:return{w:22,h:22,ox:5,oy:5}}}function mc(a){switch(a){case"pick":return[.24,.96,.52,.96];case"delete":return[1,.3,.36,.96];case"select":return[1,.78,.26,.96];default:return[1,1,1,.62]}}function gc(a){switch(a){case"error":return[.96,.24,.3,.95];case"warning":return[.98,.72,.16,.95];case"info":return[.24,.84,.98,.92]}}function Ms(a){if(!a||a.length===0)return[8,15,28,255];let e="",i="",t=!1,n=!1,r=!1,s=!1,o=!1,c=!1,l=!1,d=!1,u=!1,h=!1;for(let k=0;k<a.length;k++){let g=a[k],C=g.path||"",y=C.toLowerCase();if(g.kind==="area"||y.startsWith("/area")){e=C;continue}if(g.kind==="turf"||y.startsWith("/turf")){i=y,y.includes("space")||y.includes("openspace")||y.includes("open_space")?l=!0:y.includes("r_wall")||y.includes("reinforced")?(n=!0,t=!0):y.includes("wall")||y.includes("/closed/")?t=!0:y.includes("lava")?d=!0:y.includes("water")||y.includes("chasm")?u=!0:y.includes("plating")&&(h=!0);continue}if(g.kind==="mob"){c=!0;continue}y.includes("window")||y.includes("grille")?r=!0:y.includes("door")||y.includes("airlock")?s=!0:!y.includes("effect/")&&!y.includes("cable")&&!y.includes("pipe")&&(o=!0)}let m=52,w=66,x=86;if(n?(m=182,w=198,x=216):t?(m=142,w=162,x=186):s?(m=222,w=172,x=74):r?(m=88,w=192,x=236):d?(m=228,w=78,x=34):u?(m=34,w=82,x=138):l||!i?(m=10,w=18,x=34):h?(m=44,w=52,x=64):c?(m=96,w=220,x=140):o&&(m=84,w=108,x=134),e&&!l&&!t&&!s&&!r&&!kr(e)){let k=ai(e,1),g=.24;m=Math.round(m*(1-g)+k[0]*255*g),w=Math.round(w*(1-g)+k[1]*255*g),x=Math.round(x*(1-g)+k[2]*255*g)}return[m,w,x,255]}var Ln=class{constructor(e,i){this._canvas=e;this._atlas=i;this.initWebGL2()?this.backend="webgl2":(this.backend="canvas2d",this.ctx2d=this._canvas.getContext("2d")),this.unwatch=i.watch?.(()=>{this.sceneCache=void 0}),typeof i?.onEvict=="function"&&(this.unsubscribeEvict=i.onEvict(t=>{this.sceneCache=void 0,this.deleteTextureForSource(t)})),this.backend==="webgl2"&&typeof e.addEventListener=="function"&&(this.onContextLostBound=t=>{t.preventDefault(),this.contextLost=!0},this.onContextRestoredBound=()=>{this.contextLost=!1,this.textures.clear(),this.initWebGL2()},e.addEventListener("webglcontextlost",this.onContextLostBound),e.addEventListener("webglcontextrestored",this.onContextRestoredBound))}_canvas;_atlas;backend;gl=null;ctx2d=null;program=null;vao=null;quadVbo=null;instanceVbo=null;uCamera=null;uViewport=null;uTex=null;whiteTex=null;textures=new Map;instanceData=new Float32Array(xr*Ii);instanceCount=0;batchTextures=[];currentLinearFilter=!1;contextLost=!1;drawList=[];areaLabels=new Map;spriteIds=new WeakMap;nextSpriteId=0;lastTint;variants=new Map;variantPixels=0;sceneCache;unwatch;lastMinimap;minimapCache=null;disposed=!1;unsubscribeEvict;onContextLostBound;onContextRestoredBound;initWebGL2(){let e=null;try{e=this._canvas.getContext("webgl2",{alpha:!1,antialias:!1,depth:!1,stencil:!1,powerPreference:"high-performance",preserveDrawingBuffer:!1})}catch{e=null}if(!e)return!1;let i=(h,m)=>{let w=e.createShader(h);return w?(e.shaderSource(w,m),e.compileShader(w),e.getShaderParameter(w,e.COMPILE_STATUS)?w:(e.deleteShader(w),null)):null},t=i(e.VERTEX_SHADER,dc),n=i(e.FRAGMENT_SHADER,uc);if(!t||!n)return t&&e.deleteShader(t),n&&e.deleteShader(n),!1;let r=e.createProgram();if(!r)return e.deleteShader(t),e.deleteShader(n),!1;if(e.attachShader(r,t),e.attachShader(r,n),e.linkProgram(r),e.deleteShader(t),e.deleteShader(n),!e.getProgramParameter(r,e.LINK_STATUS))return e.deleteProgram(r),!1;let s=e.createVertexArray(),o=e.createBuffer(),c=e.createBuffer();if(!s||!o||!c)return s&&e.deleteVertexArray(s),o&&e.deleteBuffer(o),c&&e.deleteBuffer(c),e.deleteProgram(r),!1;e.bindVertexArray(s),e.bindBuffer(e.ARRAY_BUFFER,o),e.bufferData(e.ARRAY_BUFFER,new Float32Array([0,0,1,0,0,1,1,1]),e.STATIC_DRAW),e.enableVertexAttribArray(0),e.vertexAttribPointer(0,2,e.FLOAT,!1,0,0),e.vertexAttribDivisor(0,0),e.bindBuffer(e.ARRAY_BUFFER,c),e.bufferData(e.ARRAY_BUFFER,this.instanceData.byteLength,e.STREAM_DRAW);let l=Ii*4;for(let h=1;h<=4;h++)e.enableVertexAttribArray(h),e.vertexAttribPointer(h,4,e.FLOAT,!1,l,(h-1)*16),e.vertexAttribDivisor(h,1);e.bindVertexArray(null),e.bindBuffer(e.ARRAY_BUFFER,null),e.useProgram(r),this.uCamera=e.getUniformLocation(r,"u_camera"),this.uViewport=e.getUniformLocation(r,"u_viewport"),this.uTex=e.getUniformLocation(r,"u_tex[0]");let d=new Int32Array(Ri);for(let h=0;h<Ri;h++)d[h]=h;e.uniform1iv(this.uTex,d);let u=e.createTexture();return u&&(e.activeTexture(e.TEXTURE0),e.bindTexture(e.TEXTURE_2D,u),e.texParameteri(e.TEXTURE_2D,e.TEXTURE_MIN_FILTER,e.NEAREST),e.texParameteri(e.TEXTURE_2D,e.TEXTURE_MAG_FILTER,e.NEAREST),e.texParameteri(e.TEXTURE_2D,e.TEXTURE_WRAP_S,e.CLAMP_TO_EDGE),e.texParameteri(e.TEXTURE_2D,e.TEXTURE_WRAP_T,e.CLAMP_TO_EDGE),e.texImage2D(e.TEXTURE_2D,0,e.RGBA,1,1,0,e.RGBA,e.UNSIGNED_BYTE,new Uint8Array([255,255,255,255]))),this.whiteTex=u,e.disable(e.DEPTH_TEST),e.disable(e.CULL_FACE),e.enable(e.BLEND),e.blendEquation(e.FUNC_ADD),e.blendFuncSeparate(e.SRC_ALPHA,e.ONE_MINUS_SRC_ALPHA,e.ONE,e.ONE_MINUS_SRC_ALPHA),this.gl=e,this.program=r,this.vao=s,this.quadVbo=o,this.instanceVbo=c,!0}cssSize(){if(typeof this._canvas.getBoundingClientRect=="function"){let t=this._canvas.getBoundingClientRect();if(t&&t.width>0&&t.height>0)return{left:t.left,top:t.top,width:t.width,height:t.height}}let e=this._canvas.clientWidth||this._canvas.width||1,i=this._canvas.clientHeight||this._canvas.height||1;return{left:0,top:0,width:e,height:i}}sizeCanvas(){let e=this.cssSize(),i=this._canvas.ownerDocument?.defaultView?.devicePixelRatio||(typeof window<"u"?window.devicePixelRatio:0)||1,t=Math.min(Math.max(1,i),8192/Math.max(1,e.width,e.height),Math.sqrt(16e6/Math.max(1,e.width*e.height))),n=Math.max(1,Math.round(e.width*t)),r=Math.max(1,Math.round(e.height*t));return this._canvas.width!==n&&(this._canvas.width=n),this._canvas.height!==r&&(this._canvas.height=r),{cssW:e.width,cssH:e.height,backingW:n,backingH:r,dpr:n/Math.max(1,e.width)}}screenToTile(e,i,t){let{left:n,top:r,width:s,height:o}=this.cssSize(),c=Math.max(1,t.zoom),l=e-n,d=i-r,u=t.x+(l-s*.5)/c,h=t.y-(d-o*.5)/c;return{x:Math.floor(u+.5)||0,y:Math.ceil(h-.5)||0}}tileToScreen(e,i,t){let{width:n,height:r}=this.cssSize(),s=Math.max(1,t.zoom),o=n*.5+(e-t.x-.5)*s,c=r*.5+(t.y-i-.5)*s;return{left:o,top:c,size:s}}invalidateAll(){this.sceneCache=void 0,this._atlas.beginViewport?.(""),this.drawList.length=0,this.lastMinimap=void 0,this.minimapCache=null}deleteTextureForSource(e){let i=this.textures.get(e);i&&(this.instanceCount&&this.batchTextures.includes(i.tex)&&this.flushGLBatch(),this.textures.delete(e),this.gl&&!this.gl.isContextLost()&&this.gl.deleteTexture(i.tex))}getOrUploadTexture(e,i){let t=this.gl;if(!t||this.contextLost)return null;let n=this.textures.get(e);if(n){if(n.filterLinear!==i){t.activeTexture(t.TEXTURE0),t.bindTexture(t.TEXTURE_2D,n.tex);let r=i?t.LINEAR:t.NEAREST;t.texParameteri(t.TEXTURE_2D,t.TEXTURE_MIN_FILTER,r),t.texParameteri(t.TEXTURE_2D,t.TEXTURE_MAG_FILTER,r),n.filterLinear=i}}else{this.textures.size>=2048&&this.deleteTextureForSource(this.textures.keys().next().value);let r=t.createTexture();if(!r)return null;let s=pc(e);t.activeTexture(t.TEXTURE0),t.bindTexture(t.TEXTURE_2D,r),t.pixelStorei(t.UNPACK_FLIP_Y_WEBGL,!1),t.pixelStorei(t.UNPACK_PREMULTIPLY_ALPHA_WEBGL,!1);let o=i?t.LINEAR:t.NEAREST;t.texParameteri(t.TEXTURE_2D,t.TEXTURE_MIN_FILTER,o),t.texParameteri(t.TEXTURE_2D,t.TEXTURE_MAG_FILTER,o),t.texParameteri(t.TEXTURE_2D,t.TEXTURE_WRAP_S,t.CLAMP_TO_EDGE),t.texParameteri(t.TEXTURE_2D,t.TEXTURE_WRAP_T,t.CLAMP_TO_EDGE),t.texImage2D(t.TEXTURE_2D,0,t.RGBA,t.RGBA,t.UNSIGNED_BYTE,e),n={tex:r,width:s.w,height:s.h,filterLinear:i},this.textures.set(e,n)}return n}flushGLBatch(){let e=this.gl;if(!(!e||this.instanceCount===0)){for(let i=0;i<Ri;i++)e.activeTexture(e.TEXTURE0+i),e.bindTexture(e.TEXTURE_2D,i<this.batchTextures.length?this.batchTextures[i]:this.whiteTex);e.bindBuffer(e.ARRAY_BUFFER,this.instanceVbo),e.bufferData(e.ARRAY_BUFFER,this.instanceData.byteLength,e.STREAM_DRAW),e.bufferSubData(e.ARRAY_BUFFER,0,this.instanceData,0,this.instanceCount*Ii),e.drawArraysInstanced(e.TRIANGLE_STRIP,0,4,this.instanceCount),this.instanceCount=0,this.batchTextures.length=0}}pushGLSolid(e,i,t,n,r,s,o){this.instanceCount>=xr&&this.flushGLBatch();let c=this.instanceCount*Ii,l=this.instanceData;l[c]=e,l[c+1]=i,l[c+2]=t,l[c+3]=n,l[c+4]=r,l[c+5]=s,l[c+6]=-1,l[c+7]=0,l[c+8]=0,l[c+9]=0,l[c+10]=1,l[c+11]=1,l[c+12]=o[0],l[c+13]=o[1],l[c+14]=o[2],l[c+15]=o[3],this.instanceCount++}pushGLSprite(e,i,t,n,r,s,o,c){let l=this.getOrUploadTexture(o.source,this.currentLinearFilter);if(!l)return;let d=this.batchTextures.indexOf(l.tex);d<0&&(this.batchTextures.length>=Ri&&this.flushGLBatch(),d=this.batchTextures.length,this.batchTextures.push(l.tex)),this.instanceCount>=xr&&(this.flushGLBatch(),d=0,this.batchTextures.push(l.tex));let u=o.u0??o.sx/l.width,h=o.v0??o.sy/l.height,m=o.u1??(o.sx+o.sw)/l.width,w=o.v1??(o.sy+o.sh)/l.height;if(this.currentLinearFilter&&(o.sw<l.width||o.sh<l.height)){let g=Math.min(.5/l.width,(m-u)*.25),C=Math.min(.5/l.height,(w-h)*.25);u+=g,m-=g,h+=C,w-=C}let x=this.instanceCount*Ii,k=this.instanceData;k[x]=e,k[x+1]=i,k[x+2]=t,k[x+3]=n,k[x+4]=r,k[x+5]=s,k[x+6]=d,k[x+7]=0,k[x+8]=u,k[x+9]=h,k[x+10]=m,k[x+11]=w,k[x+12]=c[0],k[x+13]=c[1],k[x+14]=c[2],k[x+15]=c[3],this.instanceCount++}resolveSmoothedSprites(e,i,t,n,r){let s=lt(r.icon)?void 0:this._atlas.getIndex();if(!r.gagsConfig&&r.icon){let o=xs(e,i,t,n,s);if(o&&o.length>0){if(o.length===1){let c=o[0],l=this._atlas.hasSheetState(r.icon,c.state);if(l===!0)return[{sprite:this._atlas.getSprite({...r,state:c.state,dir:c.dir}),dx:c.dx??0,dy:c.dy??0}];if(l===!1){let d=cc.exec(c.state);if(d){let u=Number(d[2]),h=u&15;if(h!==u){let m=`${d[1]}-${h}`;if(this._atlas.hasSheetState(r.icon,m)===!0)return[{sprite:this._atlas.getSprite({...r,state:m,dir:c.dir}),dx:c.dx??0,dy:c.dy??0}]}}}}else if(this._atlas.hasSheetState(r.icon,o[0].state)===!0)return o.map(l=>({sprite:this._atlas.getSprite({...r,state:l.state,dir:l.dir}),dx:l.dx??0,dy:l.dy??0}))}}return[{sprite:this._atlas.getSprite(r),dx:0,dy:0}]}getAreaLabelTexture(e){let i=this.areaLabels.get(e);if(i)return i;let t=this._canvas.ownerDocument;if(!t||typeof t.createElement!="function")return null;let n=t.createElement("canvas"),r=n.getContext("2d");if(!r)return null;let s=hc(e);r.font="600 11px ui-monospace, SFMono-Regular, Menlo, monospace";let o=Math.ceil(r.measureText(s).width),c=Math.min(220,Math.max(36,o+14)),l=18;if(n.width=c,n.height=l,r.fillStyle="rgba(8, 16, 28, 0.78)",r.fillRect(0,0,c,l),r.strokeStyle=ws(ai(e,.85)),r.lineWidth=1,r.strokeRect(.5,.5,c-1,l-1),r.font="600 11px ui-monospace, SFMono-Regular, Menlo, monospace",r.fillStyle="#eef6ff",r.textBaseline="middle",r.textAlign="center",r.fillText(s,c*.5,l*.5+.5,c-8),this.areaLabels.size>=256){let u=this.areaLabels.keys().next().value;this.deleteTextureForSource(this.areaLabels.get(u).canvas),this.areaLabels.delete(u)}let d={canvas:n,width:c,height:l};return this.areaLabels.set(e,d),d}render(e,i){if(this.disposed||this.contextLost)return;let t=e.consumeDirty?.(),{camera:n}=i;if(!(n.zoom>0))return;let r=this.sizeCanvas(),{cssW:s,cssH:o,backingW:c,backingH:l,dpr:d}=r,u=Math.max(1,n.zoom),h=u*d,m=h/32,w=s/u*.5,x=o/u*.5,k=Math.max(1,Math.floor(n.x-w)-2),g=Math.min(e.width,Math.ceil(n.x+w)+2),C=Math.max(1,Math.floor(n.y-x)-2),y=Math.min(e.height,Math.ceil(n.y+x)+2),M=JSON.stringify([e.revision,e.width,e.height,e.z,k,g,C,y,i.multiZPreview,n.zoom>=10,i.filter]);if(t==="all"||t?.size||this.sceneCache?.source!==e||this.sceneCache.key!==M){this._atlas.beginViewport?.(M);let E=this.buildDrawList(e,i,k,g,C,y);this.sceneCache={source:e,key:M,...E}}let{areaGrid:P,areaCentroids:_}=this.sceneCache,S=this.drawList,L={source:e,opts:i,minX:k,maxX:g,minY:C,maxY:y,tilePx:h,iconScale:m,dpr:d,backingW:c,backingH:l,areaGrid:P,areaCentroids:_};return this.backend==="webgl2"&&this.gl&&this.program&&this.vao?this.renderWebGL2(S,L):this.ctx2d&&this.renderCanvas2D(S,L),r}buildDrawList(e,i,t,n,r,s){let{filter:o,camera:c}=i,l=this._atlas.getIndex(),d=this.drawList,u=new Map;d.length=0;let h=(o.areaTint||o.areaLabels)&&o.visible.area,m=h?new Map:null,w=o.areaLabels&&o.visible.area&&c.zoom>=10?new Map:null,x=(S,L,E,V,A,O,F,G)=>{for(let X=0;X<V.length;X++){let U=V[X],ee=ri(l,U.path),ye=dt(U,ee);if(ye==="area"){if(G&&h&&ut(U,o,ee)){let J=(E-1)*e.width+(L-1);if(m.set(J,U.path),w&&!kr(U.path)){let z=w.get(U.path);z||(z={sx:0,sy:0,count:0},w.set(U.path,z)),z.sx+=L,z.sy+=E,z.count++}}continue}if(F&&ye==="turf"&&Ps(U.path)||!ut(U,o,ee))continue;u.has(U)||u.set(U,this._atlas.resolveVisual(U));let le=u.get(U);if(le){if(le.color[3]<=.002)continue;let J=this.resolveSmoothedSprites(S,L,E,U,le),z=O?wr(le.color,O):le.color,Q=!1;for(let be=0;be<J.length;be++){let ue=J[be];ue.sprite&&(Q=!0,d.push({zOffset:A,plane:le.plane,layer:le.layer,y:E,stackIndex:X,x:L,widthPx:ue.sprite.width,heightPx:ue.sprite.height,pixelOffX:le.pixelX+ue.dx,pixelOffY:le.pixelY+ue.dy,sprite:ue.sprite,matrix:le.matrix,color:z}))}if(!Q){let be=Sr(ye),ue=xn(ye,U.path);d.push({zOffset:A,plane:le.plane,layer:le.layer,y:E,stackIndex:X,x:L,widthPx:be.w,heightPx:be.h,pixelOffX:be.ox,pixelOffY:be.oy,color:O?wr(ue,O):ue})}}else{let J=Sr(ye),z=xn(ye,U.path);d.push({zOffset:A,plane:ee?.plane??0,layer:ee?.layer??ks(ye),y:E,stackIndex:X,x:L,widthPx:J.w,heightPx:J.h,pixelOffX:J.ox,pixelOffY:J.oy,color:O?wr(z,O):z})}}},k=!!(i.multiZPreview&&e.z>1&&typeof e.hasZLoaded=="function"),g=e.z-1,C=e.z-2,y=k&&e.hasZLoaded(g),M=k&&C>=1&&e.hasZLoaded(C),P=y?{width:e.width,height:e.height,z:g,revision:e.revision,getStack:(S,L)=>e.getStack(S,L,g)}:null,_=M?{width:e.width,height:e.height,z:C,revision:e.revision,getStack:(S,L)=>e.getStack(S,L,C)}:null;for(let S=r;S<=s;S++)for(let L=t;L<=n;L++){let E=e.getStack(L,S);if(!E||E.length===0)continue;let V=!1;if(y&&Ss(E)){let A=e.getStack(L,S,g);if(A&&A.length>0){V=!0;let O=!1;if(M&&Ss(A)){let F=e.getStack(L,S,C);F&&F.length>0&&(O=!0,x(_,L,S,F,-2,bc,!1,!1))}x(P,L,S,A,-1,fc,O,!1)}}x(e,L,S,E,0,null,V,!0)}return d.sort((S,L)=>S.zOffset-L.zOffset||S.plane-L.plane||S.layer-L.layer||L.y-S.y||S.stackIndex-L.stackIndex),{areaGrid:m,areaCentroids:w}}renderWebGL2(e,i){let t=this.gl,{opts:n,tilePx:r,iconScale:s,backingW:o,backingH:c}=i,{camera:l}=n;t.viewport(0,0,o,c),n.lightTheme?t.clearColor(.84,.88,.93,1):t.clearColor(.03,.06,.11,1),t.clear(t.COLOR_BUFFER_BIT),t.useProgram(this.program),t.bindVertexArray(this.vao),t.uniform4f(this.uCamera,l.x,l.y,r,s),t.uniform2f(this.uViewport,o,c),this.currentLinearFilter=r<12,this.instanceCount=0,this.batchTextures.length=0;for(let d=0;d<e.length;d++){let u=e[d];if(u.sprite){let h=u.matrix?this.variant(u.sprite,u.matrix):u.sprite;this.pushGLSprite(u.x,u.y,u.widthPx,u.heightPx,u.pixelOffX,u.pixelOffY,h,u.color)}else this.pushGLSolid(u.x,u.y,u.widthPx,u.heightPx,u.pixelOffX,u.pixelOffY,u.color)}this.emitOverlays(i,{solid:(d,u,h,m,w,x,k)=>this.pushGLSolid(d,u,h,m,w,x,k),sprite:(d,u,h,m,w,x,k,g)=>this.pushGLSprite(d,u,h,m,w,x,k,g)}),this.flushGLBatch(),t.bindVertexArray(null)}variant(e,i){let t=this.spriteIds.get(e);t===void 0&&this.spriteIds.set(e,t=++this.nextSpriteId);let n=t+":"+i.join(","),r=this.variants.get(n);if(r)return r;let{sw:s,sh:o}=e,c=s*o,l=4*1024*1024;if(c<=0||c>l)return e;let d=this._canvas.ownerDocument?.createElement("canvas");if(!d)return e;d.width=s,d.height=o;let u=d.getContext("2d",{willReadFrequently:!0});if(!u)return e;u.drawImage(e.source,e.sx,e.sy,s,o,0,0,s,o);let h=u.getImageData(0,0,s,o);for(fa(h.data,i),u.putImageData(h,0,0);this.variants.size>=512||this.variantPixels+c>l;){let w=this.variants.keys().next().value,x=this.variants.get(w);this.deleteTextureForSource(x.source),this.variants.delete(w),this.variantPixels-=x.sw*x.sh}let m={source:d,sx:0,sy:0,sw:s,sh:o,width:e.width,height:e.height};return this.variants.set(n,m),this.variantPixels+=c,m}drawTintedCanvas2D(e,i,t,n,r,s,o){let[c,l,d,u]=t;if(u<=.002)return;if(c!==1||l!==1||d!==1){let m=this.lastTint;if(m?.sprite===i&&m.r===c&&m.g===l&&m.b===d)i=m.result;else{let w=this.variant(i,[c,0,0,0,0,l,0,0,0,0,d,0,0,0,0,1,0,0,0,0]);this.lastTint={sprite:i,r:c,g:l,b:d,result:w},i=w}}let h=e.globalAlpha;e.globalAlpha=u,e.drawImage(i.source,i.sx,i.sy,i.sw,i.sh,n,r,s,o),e.globalAlpha=h}renderCanvas2D(e,i){let t=this.ctx2d,{opts:n,tilePx:r,iconScale:s,backingW:o,backingH:c}=i,{camera:l}=n;t.save(),t.imageSmoothingEnabled=r<12,t.fillStyle=n.lightTheme?"#d6e0ed":"#08101c",t.fillRect(0,0,o,c);let d=(h,m,w,x,k,g,C)=>{if(C[3]<=.002)return;let y=o*.5+(h-l.x-.5)*r,M=c*.5+(l.y-m+.5)*r,P=w*s,_=x*s,S=y+k*s,L=M-g*s-_;t.fillStyle=ws(C),t.fillRect(S,L,P,_)},u=(h,m,w,x,k,g,C,y)=>{let M=o*.5+(h-l.x-.5)*r,P=c*.5+(l.y-m+.5)*r,_=w*s,S=x*s,L=M+k*s,E=P-g*s-S,V=Math.round(L),A=Math.round(E);this.drawTintedCanvas2D(t,C,y,V,A,Math.round(L+_)-V,Math.round(E+S)-A)};for(let h=0;h<e.length;h++){let m=e[h];if(m.sprite){let w=m.matrix?this.variant(m.sprite,m.matrix):m.sprite;u(m.x,m.y,m.widthPx,m.heightPx,m.pixelOffX,m.pixelOffY,w,m.color)}else d(m.x,m.y,m.widthPx,m.heightPx,m.pixelOffX,m.pixelOffY,m.color)}this.emitOverlays(i,{solid:d,sprite:u}),t.restore()}emitOverlays(e,i){let{source:t,opts:n,minX:r,maxX:s,minY:o,maxY:c,iconScale:l,dpr:d,areaGrid:u,areaCentroids:h}=e,{camera:m,filter:w}=n,x=d/Math.max(.01,l),k=1/Math.max(.01,l),g=(y,M,P,_,S,L)=>{let E=P*32,V=_*32,A=S;i.solid(y,M,E,A,0,0,L),i.solid(y,M,E,A,0,V-A,L),i.solid(y,M,A,V,0,0,L),i.solid(y,M,A,V,E-A,0,L)},C=(y,M,P,_,S,L,E)=>{let V=P*32,A=_*32,O=S,F=L*2;for(let G=0;G<V;G+=F){let X=Math.min(L,V-G);i.solid(y,M,X,O,G,0,E),i.solid(y,M,X,O,G,A-O,E)}for(let G=0;G<A;G+=F){let X=Math.min(L,A-G);i.solid(y,M,O,X,0,G,E),i.solid(y,M,O,X,V-O,G,E)}};if(w.areaTint&&u&&u.size>0){let y=Math.max(1.5*x,1.5);for(let[M,P]of u){let _=M%t.width+1,S=Math.floor(M/t.width)+1,L=kr(P);if(i.solid(_,S,32,32,0,0,ai(P,L?.08:.26)),!L){let E=ai(P,.85),V=S<t.height&&u.get(M+t.width)===P,A=S>1&&u.get(M-t.width)===P,O=_<t.width&&u.get(M+1)===P,F=_>1&&u.get(M-1)===P;V||i.solid(_,S,32,y,0,32-y,E),A||i.solid(_,S,32,y,0,0,E),O||i.solid(_,S,y,32,32-y,0,E),F||i.solid(_,S,y,32,0,0,E)}}}if(n.grid&&m.zoom>=8&&r<=s&&o<=c){let y=n.lightTheme?[.12,.18,.28,.18]:[.62,.9,1,.16],M=k,P=(s-r+1)*32,_=(c-o+1)*32;for(let S=r;S<=s+1;S++)i.solid(S,o,M,_,0,0,y);for(let S=o;S<=c+1;S++)i.solid(r,S,P,M,0,0,y)}if(t.width>0&&t.height>0&&g(1,1,t.width,t.height,Math.max(1.5*x,1),[.36,.74,.94,.56]),t.diffTiles&&t.diffTiles.size>0){let y=Math.max(1.5*x,1.5);for(let M of t.diffTiles){let P=M%t.width+1,_=Math.floor(M/t.width)+1;P<r||P>s||_<o||_>c||(i.solid(P,_,32,32,0,0,[.14,.88,.78,.26]),g(P,_,1,1,y,[.32,.98,.88,.88]))}}if(t.searchHighlights&&t.searchHighlights.size>0){let y=Math.max(2*x,2);for(let M of t.searchHighlights){let P=M%t.width+1,_=Math.floor(M/t.width)+1;P<r||P>s||_<o||_>c||(i.solid(P,_,32,32,0,0,[.96,.28,.86,.28]),g(P,_,1,1,y,[1,.84,.24,.96]))}}if(t.lintHighlights&&t.lintHighlights.size>0){let y=Math.max(1.5*x,1.5);for(let[M,P]of t.lintHighlights){let _=M%t.width+1,S=Math.floor(M/t.width)+1;if(_<r||_>s||S<o||S>c)continue;let L=gc(P);i.solid(_,S,32,32,0,0,[L[0],L[1],L[2],.2]),g(_,S,1,1,y,L),i.solid(_,S,9,9,22,22,[.04,.07,.12,.9]),i.solid(_,S,7,7,23,23,L)}}if(h&&h.size>0)for(let[y,M]of h){if(M.count===0)continue;let P=this.getAreaLabelTexture(y);if(!P)continue;let _=M.sx/M.count,S=M.sy/M.count,L=P.width*x,E=P.height*x,V={source:P.canvas,sx:0,sy:0,sw:P.width,sh:P.height,width:P.width,height:P.height,u0:0,v0:0,u1:1,v1:1};i.sprite(_,S,L,E,16-L*.5,16-E*.5,V,[1,1,1,.96])}if(n.ghost&&n.ghost.points.length>0&&this.emitGhostPreview(n.ghost,e,i,g),n.selection&&n.selection.width>0&&n.selection.height>0){let y=n.selection;i.solid(y.x,y.y,y.width*32,y.height*32,0,0,[.34,.8,1,.14]);let M=Math.max(3*x,2.5),P=Math.max(1.5*x,1.5);g(y.x,y.y,y.width,y.height,M,[.03,.08,.14,.85]),C(y.x,y.y,y.width,y.height,P,Math.max(6*x,4),[.46,.94,1,.98])}if(n.hover){let y=n.hover;if(y.x>=r&&y.x<=s&&y.y>=o&&y.y<=c){let M=mc(y.color),P=Math.max(3*x,2.5),_=Math.max(1.5*x,1.5);g(y.x,y.y,1,1,P,[.03,.08,.14,.85]),g(y.x,y.y,1,1,_,M);let S=Math.max(4*x,4);i.solid(y.x,y.y,S,S,-S*.25,-S*.25,M),i.solid(y.x,y.y,S,S,32-S*.75,-S*.25,M),i.solid(y.x,y.y,S,S,-S*.25,32-S*.75,M),i.solid(y.x,y.y,S,S,32-S*.75,32-S*.75,M)}}t.player&&this.emitPlayerMarker(t.player,i)}emitGhostPreview(e,i,t,n){let{minX:r,maxX:s,minY:o,maxY:c,iconScale:l,dpr:d}=i,u=d/Math.max(.01,l),h=Math.max(1.5*u,1.5),m=e.valid?[.58,1,.72,.72]:[1,.44,.46,.72],w=e.valid?[.24,.94,.56,.2]:[.96,.24,.3,.26],x=e.valid?[.4,1,.66,.94]:[1,.44,.48,.96],k=(g,C,y)=>{if(g<r||g>s||C<o||C>c)return;let M=[];for(let P=0;P<y.length;P++){let _=y[P];if(_.kind==="area")continue;let S=this._atlas.resolveVisual(_);if(S){let A=this._atlas.getSprite(S);if(A){M.push({zOffset:0,plane:S.plane,layer:S.layer,y:C,stackIndex:P,x:g,widthPx:A.width,heightPx:A.height,pixelOffX:S.pixelX,pixelOffY:S.pixelY,sprite:A,matrix:S.matrix,color:[S.color[0]*m[0],S.color[1]*m[1],S.color[2]*m[2],S.color[3]*m[3]]});continue}}let L=dt(_),E=Sr(L),V=xn(L,_.path);M.push({zOffset:0,plane:S?.plane??0,layer:S?.layer??ks(L),y:C,stackIndex:P,x:g,widthPx:E.w,heightPx:E.h,pixelOffX:E.ox,pixelOffY:E.oy,color:[V[0]*m[0],V[1]*m[1],V[2]*m[2],.65]})}M.sort((P,_)=>P.plane-_.plane||P.layer-_.layer||P.stackIndex-_.stackIndex);for(let P=0;P<M.length;P++){let _=M[P];if(_.sprite){let S=_.matrix?this.variant(_.sprite,_.matrix):_.sprite;t.sprite(_.x,_.y,_.widthPx,_.heightPx,_.pixelOffX,_.pixelOffY,S,_.color)}else t.solid(_.x,_.y,_.widthPx,_.heightPx,_.pixelOffX,_.pixelOffY,_.color)}};if(e.block&&e.block.width>0&&e.block.height>0){let{width:g,height:C,tiles:y}=e.block;for(let M of e.points){for(let P=0;P<C;P++)for(let _=0;_<g;_++){let S=y[P*g+_],L=M.x+_,E=M.y+P;L<r||L>s||E<o||E>c||(S&&S.length>0&&k(L,E,S),t.solid(L,E,32,32,0,0,w))}n(M.x,M.y,g,C,h*1.4,x)}return}for(let g of e.points)if(!(g.x<r||g.x>s||g.y<o||g.y>c)){if(e.mode==="erase"){t.solid(g.x,g.y,32,32,0,0,[.95,.24,.34,.34]);for(let C=0;C<6;C++){let y=6+C*3.2;t.solid(g.x,g.y,4,4,y,y,[1,.78,.74,.92]),t.solid(g.x,g.y,4,4,28-y,y,[1,.78,.74,.92])}n(g.x,g.y,1,1,h,[1,.45,.52,.95]);continue}e.prefabs&&e.prefabs.length>0&&k(g.x,g.y,e.prefabs),t.solid(g.x,g.y,32,32,0,0,w),n(g.x,g.y,1,1,h,x)}}emitPlayerMarker(e,i){let{x:t,y:n,dir:r}=e;i.solid(t,n,18,18,7,7,[.03,.09,.16,.92]),i.solid(t,n,12,12,10,10,[.24,.95,.88,.98]),i.solid(t,n,6,6,13,13,[1,.9,.42,1]);let s=0,o=0;r&1&&(o+=1),r&2&&(o-=1),r&4&&(s+=1),r&8&&(s-=1),s===0&&o===0&&(o=-1),i.solid(t,n,8,8,12+s*10,12+o*10,[.03,.09,.16,.95]),i.solid(t,n,6,6,13+s*10,13+o*10,[1,.86,.3,1])}renderMinimap(e,i,t,n,r){if(this.disposed||i.width<=0||i.height<=0)return;let s=e.getContext("2d");if(!s)return;let o=e.width||e.clientWidth||180,c=e.height||e.clientHeight||180;e.width!==o&&(e.width=o),e.height!==c&&(e.height=c);let l=!this.minimapCache||this.minimapCache.source!==i||this.minimapCache.width!==i.width||this.minimapCache.height!==i.height||this.minimapCache.z!==i.z||this.minimapCache.revision!==i.revision,d=[o,c,n,r,t.x,t.y,t.zoom,i.player?.x,i.player?.y].join(":");if(!l&&this.lastMinimap?.target===e&&this.lastMinimap.key===d)return;if(this.lastMinimap={target:e,key:d},l){let S=e.ownerDocument??this._canvas.ownerDocument,L=this.minimapCache?.canvas;if(!L&&S&&typeof S.createElement=="function"&&(L=S.createElement("canvas")),L){L.width=i.width,L.height=i.height;let E=L.getContext("2d");if(E&&typeof E.createImageData=="function"){let V=E.createImageData(i.width,i.height),A=V.data;for(let O=1;O<=i.height;O++){let G=(i.height-O)*i.width;for(let X=1;X<=i.width;X++){let U=Ms(i.getStack(X,O)),ee=(G+(X-1))*4;A[ee]=U[0],A[ee+1]=U[1],A[ee+2]=U[2],A[ee+3]=U[3]}}E.putImageData(V,0,0),this.minimapCache={source:i,canvas:L,width:i.width,height:i.height,z:i.z,revision:i.revision}}}}s.save(),s.fillStyle="#050b14",s.fillRect(0,0,o,c);let u=Math.min(o/i.width,c/i.height),h=i.width*u,m=i.height*u,w=(o-h)*.5,x=(c-m)*.5;if(s.imageSmoothingEnabled=!1,this.minimapCache)s.drawImage(this.minimapCache.canvas,w,x,h,m);else for(let S=1;S<=i.height;S++){let L=i.height-S;for(let E=1;E<=i.width;E++){let V=Ms(i.getStack(E,S));s.fillStyle=`rgb(${V[0]},${V[1]},${V[2]})`,s.fillRect(w+(E-1)*u,x+L*u,Math.ceil(u),Math.ceil(u))}}if(s.strokeStyle="rgba(110, 199, 232, 0.35)",s.lineWidth=1,s.strokeRect(w+.5,x+.5,h-1,m-1),i.player){let S=w+(i.player.x-.5)*u,L=x+(i.height-i.player.y+.5)*u;s.fillStyle="#ffe066",s.fillRect(S-2,L-2,4,4)}let k=Math.max(1,t.zoom),g=Math.max(1,n/k),C=Math.max(1,r/k),y=w+(t.x-.5-g*.5)*u,M=x+(i.height-t.y+.5-C*.5)*u,P=g*u,_=C*u;s.fillStyle="rgba(92, 242, 255, 0.14)",s.fillRect(y,M,P,_),s.strokeStyle="#5cf2ff",s.lineWidth=1.5,s.strokeRect(y,M,P,_),s.restore()}dispose(){if(this.disposed)return;this.disposed=!0,this.unsubscribeEvict&&(this.unsubscribeEvict(),this.unsubscribeEvict=void 0),this.onContextLostBound&&typeof this._canvas.removeEventListener=="function"&&this._canvas.removeEventListener("webglcontextlost",this.onContextLostBound),this.onContextRestoredBound&&typeof this._canvas.removeEventListener=="function"&&this._canvas.removeEventListener("webglcontextrestored",this.onContextRestoredBound);let e=this.gl;if(e&&!e.isContextLost()){for(let i of this.textures.values())e.deleteTexture(i.tex);this.whiteTex&&e.deleteTexture(this.whiteTex),this.quadVbo&&e.deleteBuffer(this.quadVbo),this.instanceVbo&&e.deleteBuffer(this.instanceVbo),this.vao&&e.deleteVertexArray(this.vao),this.program&&e.deleteProgram(this.program)}this.textures.clear(),this.batchTextures.length=0,this.drawList.length=0,this.areaLabels.clear(),this.minimapCache=null,this.lastMinimap=void 0,this.unwatch?.(),this.sceneCache=void 0,this.variants.clear(),this.lastTint=void 0,this.gl=null,this.ctx2d=null,this.program=null,this.vao=null,this.quadVbo=null,this.instanceVbo=null,this.whiteTex=null}};var vc=`station|曙光站|Dawn Station|曙光站|暁ステーション|새벽 기지|Станция «Заря»|Estación Aurora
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
dragPanelTip|拖动移动位置，双击复位|Drag to move, double-click to reset|拖曳移動位置，雙擊復位|ドラッグで移動、ダブルクリックで位置をリセット|드래그하여 이동, 더블클릭으로 위치 초기화|Перетащите для перемещения, двойной щелчок — сброс|Arrastra para mover, doble clic para restablecer`,yc=new Map(vc.split(`
`).map(a=>{let[e,...i]=a.split("|");return[e,i]}));function f(a){let e=["zh-Hans","en","zh-Hant","ja","ko","ru","es"].indexOf(document.documentElement.lang),i=yc.get(a);return i?.[e]||i?.[e===2?0:1]||i?.[0]||pn(a)}var $t=30,Ts=8,Cs="dmrun.world2.favorites",Ls="dmrun.world2.recent",_s=60,_n=["/turf","/obj","/mob","/area"];function Ht(a,e,i,t){let n=a.width||24,r=a.getContext("2d");if(!r)return;if(r.clearRect(0,0,n,n),r.imageSmoothingEnabled=!1,e&&e.sw>0&&e.sh>0){let l=Math.min(n/e.sw,n/e.sh),d=Math.max(1,Math.round(e.sw*l)),u=Math.max(1,Math.round(e.sh*l)),h=Math.floor((n-d)/2),m=Math.floor((n-u)/2);try{r.drawImage(e.source,e.sx,e.sy,e.sw,e.sh,h,m,d,u);return}catch{}}let s=t?.kind??De(i),o=s==="area"?Ti(i,.55):s==="turf"?i.includes("wall")||i.includes("closed")?"#4a5c72":i.includes("space")?"#0b1424":"#2f4a5c":s==="mob"?"#7b4e8d":i.includes("cable")?"#d9822b":i.includes("pipe")||i.includes("atmospherics")?"#3694c9":i.includes("door")||i.includes("airlock")?"#4ca89b":"#3d5e7a";r.fillStyle=o,r.fillRect(2,2,n-4,n-4),r.strokeStyle="rgba(255,255,255,0.22)",r.lineWidth=1,r.strokeRect(2.5,2.5,n-5,n-5);let c=s==="turf"?"T":s==="obj"?"O":s==="mob"?"M":s==="area"?"A":"?";r.fillStyle="rgba(255,255,255,0.85)",r.font=`600 ${Math.max(9,Math.round(n*.45))}px ui-monospace, monospace`,r.textAlign="center",r.textBaseline="middle",r.fillText(c,n/2,n/2+.5)}function Es(a){try{let e=localStorage.getItem(a);if(!e)return[];let i=JSON.parse(e);return Array.isArray(i)?i.filter(t=>typeof t=="string"):[]}catch{return[]}}function As(a,e){try{localStorage.setItem(a,JSON.stringify(Array.from(e)))}catch{}}var En=class{constructor(e,i,t){this.atlas=e;this.callbacks=i;this.searchInput=te("","search"),this.searchInput.className="wb-tree-search",this.searchInput.placeholder=f("treeSearchPlaceholder"),this.searchInput.setAttribute("aria-label",f("treeSearchPlaceholder")),this.searchInput.spellcheck=!1,this.countLabel=p("span","wb-tree-count mono","0"),this.pillsRow=p("div","wb-tree-pills"),this.buildPills(),this.spacer=p("div","wb-tree-spacer"),this.content=p("div","wb-tree-items"),this.spacer.append(this.content),this.viewport=p("div","wb-tree-viewport",this.spacer),this.viewport.setAttribute("role","tree");let n=p("div","wb-tree-search-wrap",this.searchInput,this.countLabel);this.root=p("div","wb-tree-panel",n,this.pillsRow,this.viewport),this.searchInput.addEventListener("input",()=>{clearTimeout(this.searchTimer),this.searchTimer=window.setTimeout(()=>{this.query=this.searchInput.value.trim().toLowerCase(),this.recomputeVisible(),this.viewport.scrollTop=0,this.renderVisible()},90)},{signal:t}),this.viewport.addEventListener("scroll",()=>{this.scrollRaf||(this.scrollRaf=requestAnimationFrame(()=>{this.scrollRaf=0,this.renderVisible()}))},{passive:!0,signal:t});let r=new ResizeObserver(()=>this.renderVisible());r.observe(this.viewport),this.unwatchAtlas=this.atlas.watch(()=>{this.thumbRaf||(this.thumbRaf=requestAnimationFrame(()=>{this.thumbRaf=0,this.refreshVisibleThumbs()}))}),t.addEventListener("abort",()=>{clearTimeout(this.searchTimer),cancelAnimationFrame(this.scrollRaf),cancelAnimationFrame(this.thumbRaf),r.disconnect(),this.unwatchAtlas()},{once:!0})}atlas;callbacks;root;searchInput;countLabel;pillsRow;viewport;spacer;content;index;fallbackPaths=new Set;nodeMap=new Map;rootNodes=[];expanded=new Set(_n);favorites=new Set(Es(Cs));recent=Es(Ls);category="all";query="";activePath="";rows=[];scrollRaf=0;thumbRaf=0;searchTimer=0;unwatchAtlas;buildPills(){let e=[["all",f("catAll")],["turf","Turf"],["obj","Obj"],["mob","Mob"],["area","Area"],["favorites",f("catFavorites")],["recent",f("catRecent")]];this.pillsRow.replaceChildren(...e.map(([i,t])=>{let n=p("button","wb-pill",t);return n.type="button",n.dataset.cat=i,n.setAttribute("aria-pressed",String(this.category===i)),n.onclick=()=>{this.category=i;for(let r of this.pillsRow.querySelectorAll("button"))r.setAttribute("aria-pressed",String(r.dataset.cat===i));this.recomputeVisible(),this.viewport.scrollTop=0,this.renderVisible()},n}))}setData(e,i){this.index=e,this.fallbackPaths=new Set(i),this.rebuildTree(),this.recomputeVisible(),this.renderVisible()}setActivePath(e,i=!1){if(this.activePath=e,i&&e){let t=this.recent.indexOf(e);t>=0&&this.recent.splice(t,1),this.recent.unshift(e),this.recent.length>_s&&(this.recent.length=_s),As(Ls,this.recent),this.category==="recent"&&this.recomputeVisible()}this.renderVisible()}revealPath(e){this.activePath=e;let i=this.nodeMap.get(e);if(!i)return;let t=i.parentPath;for(;t;)this.expanded.add(t),t=this.nodeMap.get(t)?.parentPath??null;let n=()=>this.rows.findIndex(s=>s.node.path===e),r=n();if(r<0){this.query="",this.searchInput.value="",this.category="all";for(let s of this.pillsRow.querySelectorAll("button"))s.setAttribute("aria-pressed",String(s.dataset.cat==="all"));this.recomputeVisible(),r=n()}else this.recomputeVisible(),r=n();if(r>=0){let s=Math.max(0,r*$t-this.viewport.clientHeight/2+$t/2);this.viewport.scrollTop=s}this.renderVisible()}rebuildTree(){this.nodeMap.clear();let e=new Set(_n);if(this.index?.types)for(let t of Object.keys(this.index.types))t.startsWith("/")&&e.add(t);for(let t of this.fallbackPaths)t.startsWith("/")&&e.add(t);let i=t=>{let n=this.nodeMap.get(t);if(n)return n;let r=this.index?.types[t],s=r?.kind??De(t),o=t.lastIndexOf("/"),c=o>=0?t.slice(o+1):t,l=null;_n.includes(t)||(r?.parent&&r.parent.startsWith("/")&&r.parent!==t?l=r.parent:o>0&&(l=t.slice(0,o)));let d=(t+(r?.name?" "+r.name:"")+(r?.desc?" "+r.desc:"")).toLowerCase(),u={path:t,segment:c||t,kind:s,parentPath:l,meta:r,children:[],searchHaystack:d};return this.nodeMap.set(t,u),l&&i(l).children.push(u),u};for(let t of e)(t==="/turf"||t.startsWith("/turf/")||t==="/obj"||t.startsWith("/obj/")||t==="/mob"||t.startsWith("/mob/")||t==="/area"||t.startsWith("/area/"))&&i(t);for(let t of this.nodeMap.values())t.children.length>1&&t.children.sort((n,r)=>n.segment.localeCompare(r.segment));if(this.rootNodes=_n.map(t=>this.nodeMap.get(t)).filter(t=>!!t),this.nodeMap.size<120)for(let t of this.rootNodes){this.expanded.add(t.path);for(let n of t.children)this.expanded.add(n.path)}}recomputeVisible(){let e=[],i=this.query;if(this.category==="favorites"){let t=Array.from(this.favorites).map(n=>this.nodeMap.get(n)).filter(n=>!!n&&(!i||n.searchHaystack.includes(i))).sort((n,r)=>n.path.localeCompare(r.path));for(let n of t)e.push({node:n,depth:0,hasChildren:!1,expanded:!1,flatMode:!0})}else if(this.category==="recent")for(let t of this.recent){let n=this.nodeMap.get(t);n&&(i&&!n.searchHaystack.includes(i)||e.push({node:n,depth:0,hasChildren:!1,expanded:!1,flatMode:!0}))}else if(i){let t=i.split(/\s+/).filter(Boolean),n=[];for(let r of this.nodeMap.values()){if(this.category!=="all"&&r.kind!==this.category)continue;let s=!0;for(let l=0;l<t.length;l++)if(!r.searchHaystack.includes(t[l])){s=!1;break}if(!s)continue;let o=0,c=r.segment.toLowerCase();c===i?o+=100:c.startsWith(i)?o+=60:c.includes(i)&&(o+=30),r.meta?.name?.toLowerCase().includes(i)&&(o+=20),this.favorites.has(r.path)&&(o+=15),n.push({node:r,score:o})}n.sort((r,s)=>s.score-r.score||r.node.path.length-s.node.path.length||r.node.path.localeCompare(s.node.path));for(let r=0;r<n.length;r++)e.push({node:n[r].node,depth:0,hasChildren:!1,expanded:!1,flatMode:!0})}else{let t=this.category==="all"?this.rootNodes:this.rootNodes.filter(r=>r.kind===this.category),n=(r,s)=>{let o=r.children.length>0,c=this.expanded.has(r.path);if(e.push({node:r,depth:s,hasChildren:o,expanded:c,flatMode:!1}),o&&c)for(let l=0;l<r.children.length;l++)n(r.children[l],s+1)};for(let r of t)n(r,0)}this.rows=e,this.countLabel.textContent=String(e.length),this.spacer.style.height=`${e.length*$t}px`}renderVisible(){let e=this.rows.length;if(e===0){this.content.style.transform="translateY(0px)",this.content.replaceChildren(p("div","wb-tree-empty muted",f("noMatchingTypes")));return}let i=this.viewport.clientHeight||420,t=this.viewport.scrollTop,n=Math.max(0,Math.floor(t/$t)-Ts),r=Math.min(e,Math.ceil((t+i)/$t)+Ts);this.content.style.transform=`translateY(${n*$t}px)`;let s=document.createDocumentFragment();for(let o=n;o<r;o++){let c=this.rows[o],{node:l}=c,d=p("div","wb-tree-row");if(d.setAttribute("role","treeitem"),d.dataset.path=l.path,d.dataset.kind=l.kind,l.path===this.activePath&&d.classList.add("is-selected"),d.style.height=`${$t}px`,d.style.paddingInlineStart=`${c.flatMode?6:c.depth*13+4}px`,d.title=l.meta?.name?`${l.meta.name}
${l.path}${l.meta.desc?`
`+l.meta.desc:""}`:l.path,d.draggable=!0,d.addEventListener("dragstart",g=>{g.dataTransfer?.setData("application/x-dmrun-prefab",JSON.stringify({path:l.path})),g.dataTransfer?.setData("text/plain",l.path)}),!c.flatMode){let g=p("button","wb-tree-twisty",c.hasChildren?c.expanded?"▾":"▸":"");g.type="button",g.tabIndex=-1,c.hasChildren||(g.style.visibility="hidden"),g.onclick=C=>{C.stopPropagation(),this.expanded.has(l.path)?this.expanded.delete(l.path):this.expanded.add(l.path),this.recomputeVisible(),this.renderVisible()},d.append(g)}let u=p("canvas","wb-tree-thumb");u.width=24,u.height=24,u.dataset.thumbPath=l.path,Ht(u,this.atlas.getTypeThumbnail(l.path),l.path,l.meta);let h=p("div","wb-tree-label"),m=p("span","wb-tree-name",(c.flatMode,l.segment));if(h.append(m),c.flatMode){let g=p("span","wb-tree-sub mono",l.path);h.append(g)}else if(l.meta?.name&&l.meta.name.toLowerCase()!==l.segment.toLowerCase()){let g=p("span","wb-tree-sub",l.meta.name);h.append(g)}let w=this.favorites.has(l.path),x=p("button","wb-tree-act"+(w?" is-fav":""),w?"★":"☆");x.type="button",x.tabIndex=-1,x.title=f("toggleFavorite"),x.onclick=g=>{g.stopPropagation(),this.favorites.has(l.path)?this.favorites.delete(l.path):this.favorites.add(l.path),As(Cs,this.favorites),this.category==="favorites"&&this.recomputeVisible(),this.renderVisible()};let k=p("button","wb-tree-act","+");k.type="button",k.tabIndex=-1,k.title=f("pinHotbar"),k.onclick=g=>{g.stopPropagation(),this.callbacks.onPinToHotbar(l.path)},d.onclick=()=>{this.setActivePath(l.path,!0),this.callbacks.onSelect(l.path)},d.ondblclick=()=>{!c.flatMode&&c.hasChildren&&(this.expanded.has(l.path)?this.expanded.delete(l.path):this.expanded.add(l.path),this.recomputeVisible(),this.renderVisible())},d.append(u,h,x,k),s.append(d)}this.content.replaceChildren(s)}refreshVisibleThumbs(){let e=this.content.querySelectorAll("canvas[data-thumb-path]");for(let i of e){let t=i.dataset.thumbPath;t&&Ht(i,this.atlas.getTypeThumbnail(t),t,this.index?.types[t])}}};var xc=[[9,"↖","NW (9)"],[1,"↑","N (1)"],[5,"↗","NE (5)"],[8,"←","W (8)"],null,[4,"→","E (4)"],[10,"↙","SW (10)"],[2,"↓","S (2)"],[6,"↘","SE (6)"]];function Rs(a){let e=a.trim();return e.length>=2&&e.startsWith('"')&&e.endsWith('"')?e.slice(1,-1):e}function Di(a){let e=a.trim();return e==="null"?"null":e.startsWith('"')&&e.endsWith('"')?e:`"${e.replace(/\\/g,"\\\\").replace(/"/g,'\\"')}"`}function wc(a){if(!a)return"#ffffff";let e=Rs(a).trim();return/^#[0-9a-fA-F]{6}$/.test(e)?e.toLowerCase():/^#[0-9a-fA-F]{3}$/.test(e)?("#"+e[1]+e[1]+e[2]+e[2]+e[3]+e[3]).toLowerCase():/^#[0-9a-fA-F]{8}$/.test(e)?e.slice(0,7).toLowerCase():"#ffffff"}function Is(a,e){let i=[{name:"name",default:e?.name?Di(e.name):'""',declared_on:"/atom",val_type:"text"},{name:"desc",default:e?.desc?Di(e.desc):"null",declared_on:"/atom",val_type:"text"},{name:"icon",default:e?.icon?`'${e.icon}'`:"null",declared_on:"/atom",val_type:"resource"},{name:"icon_state",default:e?.icon_state?Di(e.icon_state):'""',declared_on:"/atom",val_type:"text"},{name:"dir",default:String(e?.dir??2),declared_on:"/atom",val_type:"dir"},{name:"color",default:e?.color?Di(e.color):"null",declared_on:"/atom",val_type:"color"},{name:"alpha",default:String(e?.alpha??255),declared_on:"/atom",val_type:"number"},{name:"layer",default:String(e?.layer??2),declared_on:"/atom",val_type:"number"},{name:"plane",default:String(e?.plane??0),declared_on:"/atom",val_type:"number"},{name:"pixel_x",default:String(e?.pixel_x??0),declared_on:"/atom",val_type:"number"},{name:"pixel_y",default:String(e?.pixel_y??0),declared_on:"/atom",val_type:"number"},{name:"density",default:e?.density?"1":"0",declared_on:"/atom",val_type:"bool"},{name:"opacity",default:e?.opacity?"1":"0",declared_on:"/atom",val_type:"bool"},{name:"invisibility",default:String(e?.invisibility??0),declared_on:"/atom",val_type:"number"}];return(a.includes("atmospherics")||e?.piping_layer!=null)&&i.push({name:"piping_layer",default:String(e?.piping_layer??2),declared_on:"/obj/machinery/atmospherics",val_type:"number"}),i}var An=class{constructor(e,i,t){this.atlas=e;this.cb=i;this.signal=t;this.headerEl=p("div","wb-insp-head"),this.stackSection=p("div","wb-insp-stack"),this.varSection=p("div","wb-insp-vars"),this.root=p("div","wb-insp-panel",this.headerEl,this.stackSection,this.varSection),this.unwatchAtlas=this.atlas.watch(()=>{this.thumbRaf||(this.thumbRaf=requestAnimationFrame(()=>{this.thumbRaf=0,this.refreshThumbs()}))}),t.addEventListener("abort",()=>{cancelAnimationFrame(this.thumbRaf),this.unwatchAtlas()},{once:!0})}atlas;cb;signal;root;headerEl;stackSection;varSection;tile=null;selectedStackIdx=0;varFilter="";typeVarsCache=new Map;inflightVars=new Map;unwatchAtlas;thumbRaf=0;datalistSeq=0;clearTypeVarsCache(){this.typeVarsCache.clear(),this.inflightVars.clear()}setTile(e){let i=!this.tile||!e||this.tile.x!==e.x||this.tile.y!==e.y;this.tile=e?{x:e.x,y:e.y}:null,i&&(this.selectedStackIdx=0),this.render()}refresh(){this.render()}async ensureTypeVars(e){let i=this.typeVarsCache.get(e);if(i)return i;let t=this.inflightVars.get(e);if(t)return t;let n=this.cb.getIndex(),r=n?.types[e],s=(async()=>{if(!W.demo)try{let c=await W.request("atelier/project/types-vars",{method:"POST",body:{paths:[e],...n?.dme?{dme:n.dme}:{}},signal:this.signal}),l;if(c&&"vars"in c&&Array.isArray(c.vars)?l=c.vars:c&&"types"in c&&c.types&&c.types[e]?.vars&&(l=c.types[e].vars),l&&l.length>0)return this.typeVarsCache.set(e,l),l}catch{}let o=Is(e,r);return this.typeVarsCache.set(e,o),o})();this.inflightVars.set(e,s);try{return await s}finally{this.inflightVars.delete(e)}}getDefaultsMap(e){let i=this.typeVarsCache.get(e);if(!i)return;let t={};for(let n of i)t[n.name]=n.default;return t}render(){let e=this.cb.getDoc();if(!this.tile||!e.contains(this.tile.x,this.tile.y)){this.headerEl.replaceChildren(p("div","wb-insp-title",p("strong","",f("tileInspector"))),ke(f("selectTileHint"))),this.stackSection.replaceChildren(),this.varSection.replaceChildren();return}let{x:i,y:t}=this.tile,n=e.getStack(i,t),r=n?.find(d=>d.kind==="area"),s=e.diffTiles.has(e.tileIndex(i,t)),o=r?p("span","wb-area-badge mono",r.path.split("/").slice(-2).join("/")):null;o&&r&&(o.title=r.path,o.style.borderColor=Ti(r.path,.8),o.style.background=Ti(r.path,.2));let c=p("button","wb-mini-btn",f("stamp"));c.type="button",c.title=f("stamp")+" (Shift+Alt+Click)",c.onclick=()=>this.cb.onCopyTileStamp(i,t);let l=p("button","wb-mini-btn",f("sanitizeTile"));if(l.type="button",l.title=f("sanitizeTileTip"),l.onclick=async()=>{if(!n)return;await Promise.all(n.map(u=>this.ensureTypeVars(u.path)));let d=e.sanitizeTile(i,t,u=>this.getDefaultsMap(u));d>0?(this.cb.onMutated(),$(f("sanitizedCount").replace("{n}",String(d)))):$(f("sanitizeNone"))},this.headerEl.replaceChildren(p("div","wb-insp-head-top",p("strong","",f("tileInspector")),Je(`(${i}, ${t}, Z${e.z})`),s?p("span","wb-dirty-pill",f("editedBadge")):null),p("div","wb-insp-head-meta",o,c,l)),!n||n.length===0){this.stackSection.replaceChildren(ke(f("hole"))),this.varSection.replaceChildren();return}this.selectedStackIdx>=n.length&&(this.selectedStackIdx=Math.max(0,n.length-1)),this.renderStackList(i,t,n),this.renderVarEditor(i,t,n,this.selectedStackIdx)}renderStackList(e,i,t){let n=this.cb.getDoc(),r=this.cb.getFilter(),s=this.cb.getIndex(),o=p("button","wb-mini-btn primary-ghost","+ "+f("addAtom"));o.type="button",o.title=f("addAtomTip"),o.onclick=()=>{let u=this.cb.getActiveBrush();if(n.addStackItem(e,i,u)){let h=n.getStack(e,i);if(h){let m=h.findIndex(w=>w.path===u.path);m>=0&&(this.selectedStackIdx=m)}this.cb.onMutated()}};let c=te("","text");c.className="wb-insp-add-input mono",c.placeholder="/obj/...",c.spellcheck=!1,c.onkeydown=u=>{if(u.key==="Enter"){let h=c.value.trim();h.startsWith("/")&&n.addStackItem(e,i,D(h))&&(c.value="",this.cb.onMutated())}};let l=p("div","wb-stack-list"),d=[];for(let u=t.length-1;u>=0;u--)t[u].kind!=="turf"&&t[u].kind!=="area"&&d.push(u);for(let u=0;u<t.length;u++)t[u].kind==="turf"&&d.push(u);for(let u=0;u<t.length;u++)t[u].kind==="area"&&d.push(u);for(let u of d){let h=t[u],m=s?.types[h.path],w=ut(h,r,m),x=Pt(h,r,m),k=u===this.selectedStackIdx,g=p("div","wb-stack-item"+(k?" is-selected":"")+(w?"":" is-hidden"));g.dataset.kind=h.kind;let C=p("canvas","wb-stack-thumb");C.width=24,C.height=24,C.dataset.stackIdx=String(u);let y=this.atlas.resolveVisual(h),M=y?this.atlas.getSprite(y):this.atlas.getTypeThumbnail(h.path);Ht(C,M,h.path,m);let P=h.path.slice(h.path.lastIndexOf("/")+1)||h.path,_=h.vars.length,S=p("div","wb-stack-info",p("div","wb-stack-name",p("span","wb-kind-tag",h.kind.slice(0,1).toUpperCase()),p("span","",m?.name||P),_>0?p("span","wb-var-count mono",`${_}v`):null,w?null:p("span","wb-vis-tag",f("hiddenTag")),x?p("span","wb-vis-tag","🔒"):null),p("div","wb-stack-path mono",h.path));S.title=h.path;let L=p("div","wb-stack-acts"),E=p("button","wb-icon-mini","◎");E.type="button",E.title=f("pickAsBrush"),E.onclick=G=>{G.stopPropagation(),this.cb.onPickPrefab(h)};let V=p("button","wb-icon-mini","↑");V.type="button",V.title=f("moveUp"),V.disabled=u>=t.length-1||h.kind==="turf"||h.kind==="area",V.onclick=G=>{G.stopPropagation(),n.reorderStack(e,i,u,u+1)&&(this.selectedStackIdx=u+1,this.cb.onMutated())};let A=p("button","wb-icon-mini","↓");A.type="button",A.title=f("moveDown"),A.disabled=u<=0||h.kind==="turf"||h.kind==="area",A.onclick=G=>{G.stopPropagation(),n.reorderStack(e,i,u,u-1)&&(this.selectedStackIdx=u-1,this.cb.onMutated())};let O=p("button","wb-icon-mini","⧉");O.type="button",O.title=f("duplicateAtom"),O.disabled=h.kind==="turf"||h.kind==="area",O.onclick=G=>{G.stopPropagation(),n.duplicateStackItem(e,i,u)&&(this.selectedStackIdx=u+1,this.cb.onMutated())};let F=p("button","wb-icon-mini danger","×");F.type="button",F.title=f("remove"),F.disabled=h.kind==="turf"&&t.filter(G=>G.kind==="turf").length<=1||h.kind==="area"&&t.filter(G=>G.kind==="area").length<=1,F.onclick=G=>{G.stopPropagation(),n.deleteStackItem(e,i,u)&&(this.selectedStackIdx=Math.max(0,Math.min(this.selectedStackIdx,t.length-2)),this.cb.onMutated())},L.append(E,V,A,O,F),g.append(C,S,L),g.onclick=()=>{this.selectedStackIdx=u,this.render()},l.append(g)}this.stackSection.replaceChildren(p("div","wb-section-bar",p("h3","",`${f("tileStack")} (${t.length})`),o),l,p("div","wb-insp-quick-add",c))}renderVarEditor(e,i,t,n){let r=this.cb.getDoc(),s=t[n];if(!s){this.varSection.replaceChildren();return}let c=this.cb.getIndex()?.types[s.path],l=this.typeVarsCache.get(s.path);if(!l){let A=s.path;this.ensureTypeVars(A).then(()=>{if(this.signal.aborted)return;let O=this.tile?r.getStack(this.tile.x,this.tile.y):null;O?.[this.selectedStackIdx]?.path===A&&this.renderVarEditor(this.tile.x,this.tile.y,O,this.selectedStackIdx)})}let d=l??Is(s.path,c),u=new Map;for(let A of d)u.set(A.name,A);let h=new Map;for(let A of s.vars)h.set(A.key,A.value);let m=te(this.varFilter,"search");m.className="wb-var-filter",m.placeholder=f("filterVars"),m.oninput=()=>{this.varFilter=m.value,P()};let w=p("button","wb-mini-btn",f("sanitizePrefab"));w.type="button",w.disabled=s.vars.length===0,w.onclick=()=>{let A={};for(let F of d)A[F.name]=F.default;let O=r.sanitizePrefab(e,i,n,A);O>0?(this.cb.onMutated(),$(f("sanitizedCount").replace("{n}",String(O)))):$(f("sanitizeNone"))};let x=p("div","wb-var-rows"),k=(A,O)=>{r.mutateVar(e,i,n,A,O)&&this.cb.onMutated()},g=h.get("icon"),C=g?g.trim().replace(/^['"]|['"]$/g,""):c?.icon??void 0,y=C?this.atlas.getSheetStates(C):void 0,M=(A,O,F)=>{let G=O!==void 0,X=O??F?.default??"",U=p("div","wb-var-row"+(G?" is-edited":"")),ee=p("button","wb-var-reset","↺");ee.type="button",ee.title=f("resetDefault"),ee.hidden=!G,ee.onclick=()=>k(A,null);let ye=p("div","wb-var-head",p("span","wb-var-name mono",A),F?p("span","wb-var-def mono",`= ${F.default}`):null,ee);F?.declared_on&&(ye.title=`${A} (${F.val_type}) · ${F.declared_on}`);let le=p("div","wb-var-ctrl");if(A==="dir"||F?.val_type==="dir"){let J=Number(X.trim()),z=p("div","wb-compass");for(let Q of xc){if(!Q){z.append(p("span","wb-compass-mid mono",Number.isFinite(J)?String(J):"·"));continue}let[be,ue,Se]=Q,N=p("button","wb-compass-btn"+(J===be?" is-active":""),ue);N.type="button",N.title=Se,N.onclick=()=>k(A,String(be)),z.append(N)}le.append(z)}else if(A==="color"||F?.val_type==="color"){let J=te(wc(X),"color");J.className="wb-color-swatch";let z=te(X,"text");z.className="mono",J.oninput=()=>{z.value=`"${J.value}"`},J.onchange=()=>k(A,`"${J.value}"`),z.onchange=()=>{let Q=z.value.trim();k(A,Q===""?null:Q)},le.append(p("div","wb-color-row",J,z))}else if(A==="piping_layer"){let J=Number(X.trim()),z=p("div","wb-pipe-pills");for(let Q of[1,2,3,4,5]){let be=p("button","wb-pipe-pill"+(J===Q?" is-active":""),`L${Q}`);be.type="button",be.onclick=()=>k(A,String(Q)),z.append(be)}le.append(z)}else if(A==="alpha"){let J=Math.max(0,Math.min(255,Number(X.trim())||255)),z=te(String(J),"range");z.min="0",z.max="255";let Q=te(String(J),"number");Q.min="0",Q.max="255",Q.className="mono wb-alpha-num",z.oninput=()=>{Q.value=z.value},z.onchange=()=>k(A,z.value),Q.onchange=()=>{let be=Math.max(0,Math.min(255,Math.round(Number(Q.value)||0)));k(A,String(be))},le.append(p("div","wb-alpha-row",z,Q))}else if(A==="icon_state"){let J=`wb-icon-states-${++this.datalistSeq}`,z=te(Rs(X),"text");if(z.className="mono",z.spellcheck=!1,y&&y.length>0){let Q=p("datalist");Q.id=J;for(let be of y.slice(0,300))Q.append(new Option(be,be));z.setAttribute("list",J),le.append(Q)}z.onchange=()=>{let Q=z.value.trim();Q?k(A,Di(Q)):k(A,'""')},le.append(z)}else if(F?.val_type==="bool"){let J=X.trim()==="1"||X.trim().toLowerCase()==="true",z=p("button","wb-pipe-pill"+(J?"":" is-active"),"0 (FALSE)"),Q=p("button","wb-pipe-pill"+(J?" is-active":""),"1 (TRUE)");z.type=Q.type="button",z.onclick=()=>k(A,"0"),Q.onclick=()=>k(A,"1"),le.append(p("div","wb-pipe-pills",z,Q))}else{let J=te(X,"text");J.className="mono",J.spellcheck=!1,J.onchange=()=>{let z=J.value.trim();k(A,z===""?null:z)},le.append(J)}return U.append(ye,le),U},P=()=>{let A=this.varFilter.trim().toLowerCase(),O=document.createDocumentFragment(),G=Array.from(h.keys()).filter(U=>!A||U.toLowerCase().includes(A));if(G.length>0){O.append(p("div","wb-var-group-title",`${f("editedVars")} (${G.length})`));for(let U of G)O.append(M(U,h.get(U),u.get(U)))}let X=d.filter(U=>!h.has(U.name)&&(!A||U.name.toLowerCase().includes(A)||U.default.toLowerCase().includes(A)));if(X.length>0){O.append(p("div","wb-var-group-title",`${f("inheritedVars")} (${X.length})`));let U=X.slice(0,120);for(let ee of U)O.append(M(ee.name,void 0,ee));X.length>U.length&&O.append(ke(f("moreVarsHint").replace("{n}",String(X.length-U.length))))}!G.length&&!X.length&&O.append(ke(f("noMatchingVars"))),x.replaceChildren(O)};P();let _=te("","text");_.placeholder=f("varKey"),_.className="mono",_.spellcheck=!1;let S=te("","text");S.placeholder=f("varValue"),S.className="mono",S.spellcheck=!1;let L=p("button","wb-mini-btn","+");L.type="button",L.title=f("addCustomVar");let E=()=>{let A=_.value.trim(),O=S.value.trim();if(!/^[A-Za-z_]\w*$/.test(A)){$(f("invalidVarName"),!0);return}k(A,O||"null"),_.value="",S.value=""};L.onclick=E,S.onkeydown=A=>{A.key==="Enter"&&E()};let V=p("div","wb-var-target mono",s.path);V.title=s.path,this.varSection.replaceChildren(p("div","wb-section-bar",p("h3","",f("varEditor")),w),V,m,x,p("div","wb-var-add-row",_,S,L))}refreshThumbs(){if(!this.tile)return;let i=this.cb.getDoc().getStack(this.tile.x,this.tile.y);if(!i)return;let t=this.cb.getIndex(),n=this.stackSection.querySelectorAll("canvas[data-stack-idx]");for(let r of n){let s=Number(r.dataset.stackIdx),o=i[s];if(!o)continue;let c=this.atlas.resolveVisual(o),l=c?this.atlas.getSprite(c):this.atlas.getTypeThumbnail(o.path);Ht(r,l,o.path,t?.types[o.path])}}};var Ds="button, input, select, textarea, a, [role='button'], [data-no-drag]",we=6;function Sc(a){try{let e=localStorage.getItem(a);if(!e)return null;let i=JSON.parse(e);return!i||typeof i!="object"?null:i}catch{return null}}function In(){let a=ei.services.svg,e=a("svg",{viewBox:"0 0 10 14",width:"10",height:"14",fill:"currentColor","aria-hidden":"true"},a("circle",{cx:"3",cy:"3",r:"1.15"}),a("circle",{cx:"7",cy:"3",r:"1.15"}),a("circle",{cx:"3",cy:"7",r:"1.15"}),a("circle",{cx:"7",cy:"7",r:"1.15"}),a("circle",{cx:"3",cy:"11",r:"1.15"}),a("circle",{cx:"7",cy:"11",r:"1.15"}));return p("span","wb-drag-grip",e)}function Mr(a,e,i,t,n,r){e.classList.add("wb-drag-handle");let s=!1,o=0,c=0,l=Sc(t),d=!1,u=!1,h=-1,m=0,w=0,x=0,k=0,g=(E,V)=>{let A=i.clientWidth,O=i.clientHeight,F=a.offsetWidth,G=a.offsetHeight;if(A<=0||O<=0||F<=0||G<=0)return!1;let X=Math.max(we,A-F-we),U=Math.max(we,O-G-we);return o=Math.max(we,Math.min(X,Math.round(E))),c=Math.max(we,Math.min(U,Math.round(V))),a.style.left=`${o}px`,a.style.top=`${c}px`,a.style.right="auto",a.style.bottom="auto",a.style.transform="none",a.classList.add("is-custom-pos"),s=!0,!0},C=()=>{let E=i.clientWidth,V=i.clientHeight,A=a.offsetWidth,O=a.offsetHeight,F=Math.max(we,E-A-we),G=Math.max(we,V-O-we),X=F>we?(o-we)/(F-we):0,U=G>we?(c-we)/(G-we):0,ee={leftRatio:Number(Math.max(0,Math.min(1,X)).toFixed(4)),topRatio:Number(Math.max(0,Math.min(1,U)).toFixed(4)),x:o,y:c};try{localStorage.setItem(t,JSON.stringify(ee))}catch{}},y=()=>{if(!l)return;let E=i.clientWidth,V=i.clientHeight,A=a.offsetWidth,O=a.offsetHeight;if(E<=0||V<=0||A<=0||O<=0)return;let F=Math.max(we,E-A-we),G=Math.max(we,V-O-we),X=null,U=null;if(typeof l.leftRatio=="number"&&Number.isFinite(l.leftRatio)){let ee=Math.max(0,Math.min(1,l.leftRatio));X=we+ee*Math.max(0,F-we)}else typeof l.x=="number"&&Number.isFinite(l.x)&&(X=l.x);if(typeof l.topRatio=="number"&&Number.isFinite(l.topRatio)){let ee=Math.max(0,Math.min(1,l.topRatio));U=we+ee*Math.max(0,G-we)}else typeof l.y=="number"&&Number.isFinite(l.y)&&(U=l.y);if(X===null||U===null){l=null;return}g(X,U)&&(l=null)},M=()=>{if(l){y();return}s&&g(o,c)},P=()=>{s=!1,l=null,a.style.left="",a.style.top="",a.style.right="",a.style.bottom="",a.style.transform="",a.classList.remove("is-custom-pos","is-dragging"),e.classList.remove("is-dragging");try{localStorage.removeItem(t)}catch{}r?.()};e.addEventListener("pointerdown",E=>{if(E.button!==0||E.target?.closest(Ds))return;let A=i.getBoundingClientRect(),O=a.getBoundingClientRect();if(!(A.width<=0||A.height<=0)){d=!0,u=!1,h=E.pointerId,m=E.clientX,w=E.clientY,x=O.left-A.left,k=O.top-A.top;try{e.setPointerCapture(E.pointerId)}catch{}e.classList.add("is-dragging"),a.classList.add("is-dragging"),E.preventDefault()}},{signal:n}),e.addEventListener("pointermove",E=>{if(!d||E.pointerId!==h)return;let V=E.clientX-m,A=E.clientY-w;!u&&Math.hypot(V,A)<2||(u=!0,l=null,g(x+V,k+A))},{signal:n});let _=E=>{if(!d||E.pointerId!==h)return;let V=u;if(d=!1,u=!1,h=-1,e.classList.remove("is-dragging"),a.classList.remove("is-dragging"),e.hasPointerCapture?.(E.pointerId))try{e.releasePointerCapture(E.pointerId)}catch{}V&&C()};e.addEventListener("pointerup",_,{signal:n}),e.addEventListener("pointercancel",_,{signal:n}),e.addEventListener("dblclick",E=>{E.target?.closest(Ds)||(E.preventDefault(),P())},{signal:n});let S=new ResizeObserver(()=>M());S.observe(i),S.observe(a),window.addEventListener("resize",M,{signal:n});let L=requestAnimationFrame(()=>M());return n.addEventListener("abort",()=>{cancelAnimationFrame(L),S.disconnect()},{once:!0}),{reset:P,clamp:M}}var zs="dmrun.world2.hotbar.v1",Nt=9,Bs={1:"↑",2:"↓",4:"→",8:"←",5:"↗",6:"↘",9:"↖",10:"↙"},kc=[{id:"common",nameKey:"hbCommon",items:[{label:"Floor",candidates:["/turf/open/floor/iron","/turf/open/floor/plasteel","/turf/simulated/floor/plasteel"],fallbackPattern:/\/turf\/.*floor/},{label:"Plating",candidates:["/turf/open/floor/plating","/turf/simulated/floor/plating"],fallbackPattern:/\/turf\/.*plating/},{label:"Wall",candidates:["/turf/closed/wall","/turf/simulated/wall"],fallbackPattern:/\/turf\/.*wall$/},{label:"R-Wall",candidates:["/turf/closed/wall/r_wall","/turf/simulated/wall/r_wall"],fallbackPattern:/\/turf\/.*r_wall/},{label:"Space",candidates:["/turf/open/space","/turf/space"],fallbackPattern:/\/turf\/.*space/},{label:"Airlock",candidates:["/obj/machinery/door/airlock","/obj/machinery/door/airlock/public"],fallbackPattern:/\/obj\/machinery\/door\/airlock/},{label:"Light",candidates:["/obj/machinery/light","/obj/machinery/light/small"],fallbackPattern:/\/obj\/machinery\/light/},{label:"Table",candidates:["/obj/structure/table","/obj/structure/table/reinforced"],fallbackPattern:/\/obj\/structure\/table/},{label:"Chair",candidates:["/obj/structure/chair","/obj/structure/chair/office"],fallbackPattern:/\/obj\/structure\/chair/}]},{id:"structure",nameKey:"hbStructure",items:[{label:"Wall",candidates:["/turf/closed/wall","/turf/simulated/wall"],fallbackPattern:/\/turf\/.*wall$/},{label:"R-Wall",candidates:["/turf/closed/wall/r_wall","/turf/simulated/wall/r_wall"],fallbackPattern:/\/turf\/.*r_wall/},{label:"Window",candidates:["/obj/structure/window/reinforced/fulltile","/obj/structure/window/fulltile","/obj/structure/window"],fallbackPattern:/\/obj\/structure\/window/},{label:"Grille",candidates:["/obj/structure/grille"],fallbackPattern:/\/obj\/structure\/grille/},{label:"Airlock",candidates:["/obj/machinery/door/airlock"],fallbackPattern:/\/obj\/machinery\/door\/airlock$/},{label:"GlassDoor",candidates:["/obj/machinery/door/airlock/public/glass","/obj/machinery/door/airlock/glass"],fallbackPattern:/\/obj\/machinery\/door\/airlock.*glass/},{label:"Firelock",candidates:["/obj/machinery/door/firedoor"],fallbackPattern:/\/obj\/machinery\/door\/firedoor/},{label:"ExtLock",candidates:["/obj/machinery/door/airlock/external"],fallbackPattern:/\/obj\/machinery\/door\/airlock\/external/},{label:"Lattice",candidates:["/obj/structure/lattice","/obj/structure/lattice/catwalk"],fallbackPattern:/\/obj\/structure\/lattice/}]},{id:"atmos",nameKey:"hbAtmos",items:[{label:"Supply",candidates:["/obj/machinery/atmospherics/pipe/smart/manifold4w/supply/hidden/layer4","/obj/machinery/atmospherics/pipe/simple/supply/hidden"],fallbackPattern:/\/obj\/machinery\/atmospherics\/pipe.*supply/},{label:"Scrub",candidates:["/obj/machinery/atmospherics/pipe/smart/manifold4w/scrubbers/hidden/layer2","/obj/machinery/atmospherics/pipe/simple/scrubbers/hidden"],fallbackPattern:/\/obj\/machinery\/atmospherics\/pipe.*scrub/},{label:"Pipe",candidates:["/obj/machinery/atmospherics/pipe/smart/manifold4w/general/visible","/obj/machinery/atmospherics/pipe/simple/general/visible"],fallbackPattern:/\/obj\/machinery\/atmospherics\/pipe/},{label:"Vent",candidates:["/obj/machinery/atmospherics/components/unary/vent_pump/on/layer4","/obj/machinery/atmospherics/unary/vent_pump/on"],fallbackPattern:/vent_pump/},{label:"Scrubber",candidates:["/obj/machinery/atmospherics/components/unary/vent_scrubber/on/layer2","/obj/machinery/atmospherics/unary/vent_scrubber/on"],fallbackPattern:/vent_scrubber/},{label:"AirAlarm",candidates:["/obj/machinery/airalarm/directional/north","/obj/machinery/airalarm"],fallbackPattern:/airalarm/},{label:"Disposal",candidates:["/obj/structure/disposalpipe/segment"],fallbackPattern:/\/obj\/structure\/disposalpipe\/segment/},{label:"Trunk",candidates:["/obj/structure/disposalpipe/trunk"],fallbackPattern:/\/obj\/structure\/disposalpipe\/trunk/},{label:"Bin",candidates:["/obj/machinery/disposal/bin","/obj/machinery/disposal"],fallbackPattern:/\/obj\/machinery\/disposal/}]},{id:"power",nameKey:"hbPower",items:[{label:"Cable",candidates:["/obj/structure/cable","/obj/structure/cable/yellow"],fallbackPattern:/\/obj\/structure\/cable/},{label:"APC",candidates:["/obj/machinery/power/apc/auto_name/directional/north","/obj/machinery/power/apc"],fallbackPattern:/\/obj\/machinery\/power\/apc/},{label:"Terminal",candidates:["/obj/machinery/power/terminal"],fallbackPattern:/\/obj\/machinery\/power\/terminal/},{label:"SMES",candidates:["/obj/machinery/power/smes/engineering","/obj/machinery/power/smes"],fallbackPattern:/\/obj\/machinery\/power\/smes/},{label:"Light",candidates:["/obj/machinery/light"],fallbackPattern:/\/obj\/machinery\/light/},{label:"FireAlarm",candidates:["/obj/machinery/firealarm/directional/north","/obj/machinery/firealarm"],fallbackPattern:/firealarm/},{label:"Console",candidates:["/obj/machinery/computer/communications","/obj/machinery/computer"],fallbackPattern:/\/obj\/machinery\/computer/},{label:"Closet",candidates:["/obj/structure/closet","/obj/structure/closet/crate"],fallbackPattern:/\/obj\/structure\/closet/},{label:"Area",candidates:["/area/station/hallway/primary","/area/station/maintenance/department","/area/space"],fallbackPattern:/\/area\/station/}]}];function Vs(a){let e=a.slice(a.lastIndexOf("/")+1)||a;return e.length>10?e.slice(0,9)+"…":e}function Mc(a,e,i){for(let t of a)if(e.has(t))return t;if(i&&e.size>0){for(let t of e)if(i.test(t))return t}return a[0]}var Rn=class{constructor(e,i,t){this.atlas=e;this.cb=i;this.pageTabsEl=p("div","wb-hb-pages"),this.slotsEl=p("div","wb-hb-slots");let n=p("button","wb-hb-nav","‹");n.type="button",n.title=f("prevPage")+" ([)",n.onclick=()=>this.stepPage(-1);let r=p("button","wb-hb-nav","›");r.type="button",r.title=f("nextPage")+" (])",r.onclick=()=>this.stepPage(1);let s=p("button","wb-hb-store",f("storeSlot"));s.type="button",s.title=f("storeSlotTip"),s.onclick=()=>this.storeCurrentBrush();let o=p("button","wb-hb-nav","+");o.type="button",o.title=f("newHotbarPage"),o.onclick=()=>this.addCustomPage();let c=In();c.title=f("dragPanelTip");let l=p("div","wb-hb-head",c,n,this.pageTabsEl,r,o,s);l.title=f("dragPanelTip"),this.headEl=l,this.root=p("div","wb-hotbar",l,this.slotsEl),this.loadPages(),this.render(),this.unwatchAtlas=this.atlas.watch(()=>{this.thumbRaf||(this.thumbRaf=requestAnimationFrame(()=>{this.thumbRaf=0,this.refreshThumbs()}))}),t.addEventListener("abort",()=>{cancelAnimationFrame(this.thumbRaf),this.unwatchAtlas()},{once:!0})}atlas;cb;root;headEl;pageTabsEl;slotsEl;pages=[];activePageIdx=0;activeSlotIdx=-1;draggingSlotIdx=null;unwatchAtlas;thumbRaf=0;userCustomized=!1;buildDefaultPages(e){return kc.map(i=>({id:i.id,name:f(i.nameKey),builtin:!0,slots:i.items.slice(0,Nt).map(t=>{let n=Mc(t.candidates,e,t.fallbackPattern);return{kind:"prefab",prefab:D(n),label:t.label}})}))}loadPages(){try{let e=localStorage.getItem(zs);if(e){let i=JSON.parse(e);if(Array.isArray(i)&&i.length>0){this.pages=i.map(t=>({id:String(t.id||Math.random()),name:String(t.name||"Page"),builtin:!!t.builtin,slots:Array.from({length:Nt},(n,r)=>t.slots?.[r]??null)})),this.userCustomized=!0;return}}}catch{}this.pages=this.buildDefaultPages(new Set)}savePages(){this.userCustomized=!0;try{localStorage.setItem(zs,JSON.stringify(this.pages))}catch{}}syncAvailablePaths(e){this.userCustomized||e.size===0||(this.pages=this.buildDefaultPages(e),this.render())}stepPage(e){this.pages.length!==0&&(this.activePageIdx=(this.activePageIdx+e+this.pages.length)%this.pages.length,this.activeSlotIdx=-1,this.render())}selectSlot(e){let i=this.pages[this.activePageIdx];if(!i||e<0||e>=Nt)return;let t=i.slots[e];if(!t){i.slots[e]=this.cloneSlot(this.cb.captureCurrent()),this.activeSlotIdx=e,this.savePages(),this.render(),$(f("slotSaved").replace("{n}",String(e+1)));return}this.activeSlotIdx=e,this.cb.onActivateSlot(this.cloneSlot(t)),this.render()}pinPath(e){let i=this.pages[this.activePageIdx];if(!i)return;let t={kind:"prefab",prefab:D(e),label:Vs(e)},n=i.slots.findIndex(s=>s===null),r=n>=0?n:this.activeSlotIdx>=0?this.activeSlotIdx:Nt-1;i.slots[r]=t,this.activeSlotIdx=r,this.savePages(),this.render(),$(f("slotSaved").replace("{n}",String(r+1)))}storeCurrentBrush(){let e=this.pages[this.activePageIdx];if(!e)return;let i=this.cloneSlot(this.cb.captureCurrent()),t=e.slots.findIndex(r=>r===null),n=t>=0?t:this.activeSlotIdx>=0?this.activeSlotIdx:0;e.slots[n]=i,this.activeSlotIdx=n,this.savePages(),this.render(),$(f("slotSaved").replace("{n}",String(n+1)))}addCustomPage(){let e=this.pages.length+1,i={id:`custom-${Date.now()}`,name:`${f("customPage")} ${e}`,builtin:!1,slots:new Array(Nt).fill(null)};this.pages.push(i),this.activePageIdx=this.pages.length-1,this.activeSlotIdx=-1,this.savePages(),this.render()}cloneSlot(e){return e.kind==="prefab"?{kind:"prefab",prefab:ie(e.prefab),label:e.label}:{kind:"stamp",stack:Oe(e.stack)??[],label:e.label}}render(){this.pageTabsEl.replaceChildren(...this.pages.map((n,r)=>{let s=p("button","wb-hb-tab"+(r===this.activePageIdx?" is-active":""),n.name);return s.type="button",s.onclick=()=>{this.activePageIdx=r,this.activeSlotIdx=-1,this.render()},n.builtin||(s.oncontextmenu=o=>{o.preventDefault(),this.pages.length>1&&(this.pages.splice(r,1),this.activePageIdx=Math.max(0,Math.min(this.activePageIdx,this.pages.length-1)),this.savePages(),this.render())},s.title=f("rightClickRemovePage")),s}));let e=this.pages[this.activePageIdx],i=this.cb.getIndex(),t=document.createDocumentFragment();for(let n=0;n<Nt;n++){let r=e?.slots[n]??null,s=p("button","wb-hb-slot"+(n===this.activeSlotIdx?" is-active":"")+(r?"":" is-empty"));s.type="button",s.dataset.slot=String(n),s.draggable=!!r;let o=p("span","wb-hb-key mono",String(n+1));if(r){let c=p("canvas","wb-hb-thumb");c.width=28,c.height=28,c.dataset.hbSlot=String(n),this.paintSlotThumb(c,r,i);let l=p("span","wb-hb-label",r.label),d=null;if(r.kind==="prefab"){let u=Re(r.prefab,"dir");u&&Bs[u]&&(d=p("span","wb-hb-dir",Bs[u])),s.title=`${r.prefab.path} (${f("rightClickClear")})`}else d=p("span","wb-hb-dir","⧉"),s.title=`${r.label} · ${r.stack.length} atoms (${f("rightClickClear")})`;s.append(o),d&&s.append(d),s.append(c,l)}else s.title=f("emptySlotTip"),s.append(o,p("span","wb-hb-plus","+"));s.onclick=()=>this.selectSlot(n),s.oncontextmenu=c=>{c.preventDefault(),e&&e.slots[n]&&(e.slots[n]=null,this.activeSlotIdx===n&&(this.activeSlotIdx=-1),this.savePages(),this.render())},r&&(s.ondragstart=c=>{this.draggingSlotIdx=n,s.classList.add("is-dragging"),c.dataTransfer&&(c.dataTransfer.effectAllowed="copyMove",c.dataTransfer.setData("application/x-dmrun-hotbar-slot",String(n)),r.kind==="prefab"&&(c.dataTransfer.setData("application/x-dmrun-prefab",JSON.stringify({path:r.prefab.path})),c.dataTransfer.setData("text/plain",r.prefab.path)))},s.ondragend=()=>{this.draggingSlotIdx=null,s.classList.remove("is-dragging");for(let c of this.slotsEl.querySelectorAll(".is-drop"))c.classList.remove("is-drop")}),s.ondragover=c=>{if(c.preventDefault(),c.dataTransfer){let l=this.draggingSlotIdx!==null||Array.from(c.dataTransfer.types??[]).includes("application/x-dmrun-hotbar-slot");c.dataTransfer.dropEffect=l?"move":"copy"}this.draggingSlotIdx!==n&&s.classList.add("is-drop")},s.ondragleave=()=>s.classList.remove("is-drop"),s.ondrop=c=>{if(c.preventDefault(),s.classList.remove("is-drop"),!e)return;let l=c.dataTransfer?.getData("application/x-dmrun-hotbar-slot");if(l!==void 0&&l!==""||this.draggingSlotIdx!==null){let h=l!==void 0&&l!==""?Number(l):this.draggingSlotIdx;if(this.draggingSlotIdx=null,Number.isInteger(h)&&h>=0&&h<Nt&&h!==n){let m=e.slots[h];e.slots[h]=e.slots[n],e.slots[n]=m,this.activeSlotIdx===h?this.activeSlotIdx=n:this.activeSlotIdx===n&&(this.activeSlotIdx=h),this.savePages(),this.render()}return}let u=c.dataTransfer?.getData("application/x-dmrun-prefab");if(u)try{let h=JSON.parse(u);h.path&&h.path.startsWith("/")&&(e.slots[n]={kind:"prefab",prefab:D(h.path),label:Vs(h.path)},this.activeSlotIdx=n,this.savePages(),this.render())}catch{}},t.append(s)}this.slotsEl.replaceChildren(t)}paintSlotThumb(e,i,t){let n=i.kind==="prefab"?i.prefab:i.stack.find(o=>o.kind==="obj"||o.kind==="mob")??i.stack.find(o=>o.kind==="turf")??i.stack[0];if(!n)return;let r=this.atlas.resolveVisual(n),s=r?this.atlas.getSprite(r):this.atlas.getTypeThumbnail(n.path);Ht(e,s,n.path,t?.types[n.path])}refreshThumbs(){let e=this.pages[this.activePageIdx];if(!e)return;let i=this.cb.getIndex(),t=this.slotsEl.querySelectorAll("canvas[data-hb-slot]");for(let n of t){let r=Number(n.dataset.hbSlot),s=e.slots[r];s&&this.paintSlotThumb(n,s,i)}}};var Pr=100;function Pc(a,e,i){return e?i==="exact"?a===e:i==="subtype"?a===e||a.startsWith(e+"/"):a.toLowerCase().includes(e.toLowerCase()):!0}function Tc(a,e,i){if(!e&&!i)return!0;let t=e.toLowerCase(),n=i.toLowerCase();for(let r of a.vars){let s=!t||r.key.toLowerCase()===t,o=!n||r.value.toLowerCase().includes(n);if(s&&o)return!0}return!1}function Cc(a,e,i=5e4){let t=e.pathQuery.trim(),n=e.varKey.trim(),r=e.varValue.trim();if(!t&&!n&&!r)return{hits:[],truncated:!1};let s=e.allLoadedZ?a.getLoadedZLevels():[a.z],o=[],c=!1;for(let l of s)for(let d=1;d<=a.height;d++)for(let u=1;u<=a.width;u++){let h=a.getStack(u,d,l);if(h)for(let m=0;m<h.length;m++){let w=h[m];if(Pc(w.path,t,e.matchMode)&&Tc(w,n,r)){if(o.length>=i)return c=!0,{hits:o,truncated:c};o.push({x:u,y:d,z:l,stackIdx:m,prefab:w})}}}return{hits:o,truncated:c}}var Dn=class{constructor(e,i){this.cb=e;this.pathInput=te("","search"),this.pathInput.className="mono",this.pathInput.placeholder="/obj/machinery/door/airlock",this.pathInput.spellcheck=!1,this.modeSelect=ii([["contains",f("matchContains")],["subtype",f("matchSubtype")],["exact",f("matchExact")]],"contains"),this.varKeyInput=te("","text"),this.varKeyInput.className="mono",this.varKeyInput.placeholder=f("varKeyOptional"),this.varKeyInput.spellcheck=!1,this.varValInput=te("","text"),this.varValInput.className="mono",this.varValInput.placeholder=f("varValOptional"),this.varValInput.spellcheck=!1,this.allZCheck=te("","checkbox");let t=p("label","check wb-srch-check",this.allZCheck,f("searchAllZ")),n=p("button","primary wb-mini-btn",f("searchRun"));n.type="button",n.onclick=()=>this.runSearch();let r=p("button","wb-mini-btn",f("clearHighlight"));r.type="button",r.onclick=()=>this.clearHighlights();let s=p("button","wb-icon-mini","×");s.type="button",s.title="Esc",s.onclick=()=>this.close(),this.replaceModeSelect=ii([["path",f("replacePath")],["set_var",f("replaceSetVar")],["del_var",f("replaceDelVar")],["delete",f("replaceDeleteAtom")]],"path"),this.replaceValA=te("","text"),this.replaceValA.className="mono",this.replaceValA.placeholder="/obj/...",this.replaceValA.spellcheck=!1,this.replaceValB=te("","text"),this.replaceValB.className="mono",this.replaceValB.placeholder=f("varValue"),this.replaceValB.spellcheck=!1,this.replaceValB.hidden=!0,this.replaceModeSelect.onchange=()=>this.updateReplaceInputs();let o=p("button","wb-mini-btn danger",f("batchReplaceBtn"));o.type="button",o.onclick=()=>this.runBatchReplace(),this.summaryEl=p("div","wb-srch-summary muted",f("searchReady")),this.resultsEl=p("div","wb-srch-results"),this.pagerEl=p("div","wb-srch-pager");let c=h=>{h.key==="Enter"?(h.preventDefault(),this.runSearch()):h.key==="Escape"&&(h.preventDefault(),this.close())};for(let h of[this.pathInput,this.varKeyInput,this.varValInput])h.addEventListener("keydown",c,{signal:i});let l=p("div","wb-srch-head",p("strong","",f("globalSearchTitle")),s),d=p("div","wb-srch-form",p("div","wb-srch-row",this.pathInput,this.modeSelect),p("div","wb-srch-row",this.varKeyInput,this.varValInput),p("div","wb-srch-row wb-srch-actions",t,r,n)),u=p("details","wb-srch-replace",p("summary","",f("batchReplaceTitle")),p("div","wb-srch-replace-body",this.replaceModeSelect,this.replaceValA,this.replaceValB,o));this.root=p("section","wb-search-modal",l,d,u,this.summaryEl,this.resultsEl,this.pagerEl),this.root.hidden=!0}cb;root;pathInput;modeSelect;varKeyInput;varValInput;allZCheck;replaceModeSelect;replaceValA;replaceValB;summaryEl;resultsEl;pagerEl;hits=[];truncated=!1;page=0;activeHitIdx=-1;get isOpen(){return!this.root.hidden}open(e){this.root.hidden=!1,e&&!this.pathInput.value&&(this.pathInput.value=e),this.pathInput.focus(),this.pathInput.select()}close(){this.root.hidden=!0}toggle(e){this.isOpen?this.close():this.open(e)}updateReplaceInputs(){let e=this.replaceModeSelect.value;e==="path"?(this.replaceValA.hidden=!1,this.replaceValA.placeholder="/turf/... or /obj/...",this.replaceValB.hidden=!0):e==="set_var"?(this.replaceValA.hidden=!1,this.replaceValA.placeholder=f("varKey"),this.replaceValB.hidden=!1,this.replaceValB.placeholder=f("varValue")):e==="del_var"?(this.replaceValA.hidden=!1,this.replaceValA.placeholder=f("varKey"),this.replaceValB.hidden=!0):(this.replaceValA.hidden=!0,this.replaceValB.hidden=!0)}clearHighlights(){this.cb.getDoc().searchHighlights.clear(),this.hits=[],this.page=0,this.activeHitIdx=-1,this.summaryEl.textContent=f("searchReady"),this.resultsEl.replaceChildren(),this.pagerEl.replaceChildren(),this.cb.onHighlightsChanged()}syncHighlightsForActiveZ(){let e=this.cb.getDoc();e.searchHighlights.clear();for(let i of this.hits)i.z===e.z&&e.searchHighlights.add(e.tileIndex(i.x,i.y));this.cb.onHighlightsChanged()}runSearch(){let e=this.cb.getDoc(),i={pathQuery:this.pathInput.value,matchMode:this.modeSelect.value,varKey:this.varKeyInput.value,varValue:this.varValInput.value,allLoadedZ:this.allZCheck.checked},{hits:t,truncated:n}=Cc(e,i);this.hits=t,this.truncated=n,this.page=0,this.activeHitIdx=-1,this.syncHighlightsForActiveZ(),this.renderResults()}renderResults(){let e=this.hits.length;if(e===0){this.summaryEl.textContent=f("searchNoHits"),this.resultsEl.replaceChildren(ke(f("searchNoHits"))),this.pagerEl.replaceChildren();return}let i=Math.ceil(e/Pr);this.page=Math.max(0,Math.min(this.page,i-1));let t=this.page*Pr,n=Math.min(e,t+Pr);this.summaryEl.textContent=f("searchHitCount").replace("{n}",String(e))+(this.truncated?" (50,000+)":"");let r=document.createDocumentFragment();for(let s=t;s<n;s++){let o=this.hits[s],c=o.prefab.vars.length?o.prefab.vars.slice(0,3).map(d=>`${d.key}=${d.value}`).join("; ")+(o.prefab.vars.length>3?" …":""):"",l=p("button","wb-srch-hit"+(s===this.activeHitIdx?" is-active":""),Je(`(${o.x},${o.y},Z${o.z})`),p("span","wb-srch-hit-path mono",o.prefab.path),c?p("span","wb-srch-hit-vars mono",c):null);l.type="button",l.title=o.prefab.path+(c?`
${c}`:""),l.onclick=()=>{this.activeHitIdx=s,this.cb.onJumpTo(o.x,o.y,o.z),this.renderResults()},r.append(l)}if(this.resultsEl.replaceChildren(r),i>1){let s=p("button","wb-mini-btn","‹");s.type="button",s.disabled=this.page<=0,s.onclick=()=>{this.page--,this.renderResults()};let o=p("button","wb-mini-btn","›");o.type="button",o.disabled=this.page>=i-1,o.onclick=()=>{this.page++,this.renderResults()},this.pagerEl.replaceChildren(s,Je(`${this.page+1} / ${i}`),o)}else this.pagerEl.replaceChildren()}runBatchReplace(){if(this.hits.length===0){$(f("searchNoHits"),!0);return}let e=this.replaceModeSelect.value,i=this.replaceValA.value.trim(),t=this.replaceValB.value.trim();if(e==="path"&&!/^\/[A-Za-z_][\w/]*$/.test(i)){$(f("invalidReplacePath"),!0);return}if((e==="set_var"||e==="del_var")&&!/^[A-Za-z_]\w*$/.test(i)){$(f("invalidVarName"),!0);return}let n=this.cb.getDoc(),r=new Map;for(let o of this.hits){let c=`${o.z}:${o.x}:${o.y}`,l=r.get(c);l||(l=[],r.set(c,l)),l.push(o)}let s=0;n.beginBatch("batch_replace");for(let o of r.values()){let{x:c,y:l,z:d}=o[0],u=n.getStack(c,l,d);if(!u)continue;let h=u.map(w=>({kind:w.kind,path:w.path,vars:w.vars.map(x=>({key:x.key,value:x.value}))}));o.sort((w,x)=>x.stackIdx-w.stackIdx);let m=!1;for(let w of o){let x=w.stackIdx;if(x<0||x>=h.length)continue;let k=h[x];if(e==="path")h[x]={kind:De(i),path:i,vars:k.vars},m=!0,s++;else if(e==="set_var")h[x]=ze(k,i,t||"null"),m=!0,s++;else if(e==="del_var")k.vars.some(g=>g.key===i)&&(h[x]=ze(k,i,null),m=!0,s++);else if(e==="delete"){if(k.kind==="turf"||k.kind==="area")continue;h.splice(x,1),m=!0,s++}}m&&n.setTileStack(c,l,h,d)}n.commitBatch(),s>0?(this.cb.onMutated(),this.runSearch(),$(f("batchReplacedCount").replace("{n}",String(s)))):$(f("sanitizeNone"))}};var se=1,q=2,K=4,ae=8,Ns=[{dir:se,opp:q,dx:0,dy:1},{dir:q,opp:se,dx:0,dy:-1},{dir:K,opp:ae,dx:1,dy:0},{dir:ae,opp:K,dx:-1,dy:0}],Ws=/^\/obj\/structure\/cable(?:\/|$)/,Lc=/^\/obj\/machinery\/atmospherics\/(?:pipe|components|unary|binary|trinary)(?:\/|$)/,_c=/^\/obj\/machinery\/atmospherics\/pipe\/(?:smart|simple|manifold|manifold4w)(?:\/|$)/,Ec=/^\/obj\/machinery\/atmospherics\/pipe\/smart(?:\/|$)/,Ac=/^\/obj\/structure\/disposalpipe(?:\/|$)/,Ic=/^\/obj\/structure\/disposalpipe\/(?:segment|junction)(?:\/|$)/,si=/\/layer_?([1-5])$/i;function ft(a,e){return`${a},${e}`}function Fs(a){if(!a)return"";let e=a.trim();return e.length>=2&&(e.startsWith('"')&&e.endsWith('"')||e.startsWith("'")&&e.endsWith("'"))?e.slice(1,-1).replace(/\\(["'\\])/g,"$1"):e}function Cr(a){let e=a.trim();return e==="null"?"null":e.length>=2&&e.startsWith('"')&&e.endsWith('"')?e:`"${e.replace(/\\/g,"\\\\").replace(/"/g,'\\"')}"`}function Rc(a){switch(a){case se:return q;case q:return se;case K:return ae;case ae:return K;default:return 0}}function Tr(a){let e=[];return a&se&&e.push(se),a&q&&e.push(q),a&K&&e.push(K),a&ae&&e.push(ae),e}function Dc(a,e){return a<=e?`${a}-${e}`:`${e}-${a}`}function Ir(a,e,i,t,n){let r=[{x:a,y:e}],s=i-a,o=t-e,c=n??Math.abs(s)>=Math.abs(o),l=a,d=e,u=()=>{let m=s>0?1:-1;for(;l!==i;)l+=m,r.push({x:l,y:d})},h=()=>{let m=o>0?1:-1;for(;d!==t;)d+=m,r.push({x:l,y:d})};return c?(u(),h()):(h(),u()),r}function Zs(a,e,i){if(a.length===0)return[{x:e,y:i}];let t=a.slice(),n=t[t.length-1];if(n.x===e&&n.y===i)return t;if(t.length>=2){let s=t[t.length-2];if(s.x===e&&s.y===i)return t.pop(),t}let r=Ir(n.x,n.y,e,i);for(let s=1;s<r.length;s++){let o=r[s];if(t.length>=2){let c=t[t.length-2];if(c.x===o.x&&c.y===o.y){t.pop();continue}}t.push(o)}return t}function Lr(a){switch(a&15){case 0:return["0-2"];case se:return["0-1"];case q:return["0-2"];case K:return["0-4"];case ae:return["0-8"];case se|q:return["1-2"];case K|ae:return["4-8"];case se|K:return["1-4"];case se|ae:return["1-8"];case q|K:return["2-4"];case q|ae:return["2-8"];case se|q|K:return["1-2","2-4"];case se|q|ae:return["1-2","2-8"];case se|K|ae:return["4-8","1-4"];case q|K|ae:return["4-8","2-4"];case 15:return["1-2","4-8"];default:return["0-2"]}}function zc(a,e){let i=Fs(kn(a,"icon_state"))||(e?.types[a.path]?.icon_state??""),t=/^([01248])-([01248])$/.exec(i.trim());if(t){let s=Number(t[1]),o=Number(t[2]),c=Math.min(s,o),l=Math.max(s,o);if(l>0)return{d1:c,d2:l,state:`${c}-${l}`,prefab:a}}let n=Re(a,"d1"),r=Re(a,"d2");if(n!==void 0&&r!==void 0){let s=Math.min(n,r),o=Math.max(n,r);if(o>0)return{d1:s,d2:o,state:`${s}-${o}`,prefab:a}}return null}function js(a){return Fs(a).trim().toLowerCase()}function Bc(a){return Ws.test(a)}function Us(a,e){if(!Bc(a.path))return!1;let i=js(kn(a,"color")),t=js(e.color);if(a.path===e.basePath)return!(i&&t&&i!==t);let n=a.path==="/obj/structure/cable",r=e.basePath==="/obj/structure/cable";return n||r?!(i&&t&&i!==t):!1}function _r(a,e){let i=[{key:"icon_state",value:Cr(e)}];return a.color&&a.color.trim()&&i.push({key:"color",value:Cr(a.color.trim())}),D(a.basePath,i)}function Os(a,e,i,t){let n=[],r=[],s=[],o=new Set;for(let d of a){if(!Us(d,i)){n.push(ie(d));continue}let u=zc(d,t);if(!u){n.push(ie(d));continue}u.d1>0&&u.d2>0?o.has(u.state)||(o.add(u.state),r.push(u)):u.d1===0&&u.d2>0&&s.push(u)}let c=0;for(let d of s)c|=d.d2;let l=[];if(r.length===0){let d=(e|c)&15,u=Lr(d);for(let h of u)l.push(_r(i,h))}else{let d=0,u=new Map,h=(g,C)=>{u.has(g)||u.set(g,new Set),u.has(C)||u.set(C,new Set),u.get(g).add(C),u.get(C).add(g)};for(let g of r)l.push(ie(g.prefab)),d|=g.d1|g.d2,h(g.d1,g.d2);let m=(g,C)=>{let y=Dc(g,C);o.has(y)||(o.add(y),l.push(_r(i,y)),d|=g|C,h(g,C))},w=(e|c)&~d&15,x=Tr(w);if(x.length===1){let g=x[0],C=Rc(g),y=0;d&C?y=C:(g===K||g===ae)&&d&q?y=q:(g===se||g===q)&&d&K?y=K:y=Tr(d)[0]??0,y>0?m(g,y):m(0,g)}else if(x.length===2)m(x[0],x[1]);else if(x.length>=3)for(let g of Lr(w)){let[C,y]=g.split("-").map(Number);m(C,y)}let k=Tr(e&d);if(k.length>=2){let g=y=>{let M=new Set([y]),P=[y];for(;P.length;){let _=P.shift();for(let S of u.get(_)??[])M.has(S)||(M.add(S),P.push(S))}return M},C=g(k[0]);for(let y=1;y<k.length;y++)C.has(k[y])||(m(k[0],k[y]),C=g(k[0]))}}return Rr(n,l)}function Gs(a,e){let i=e?.types[a.path],t=Pi(a,i);return t!==void 0&&t>=1&&t<=5?t:2}function Er(a){return Ec.test(a)}function Vc(a){return Lc.test(a)}function jc(a){return _c.test(a)}function Oc(a){switch(a&15){case 0:case se:case q:case se|q:return{shape:"simple",dir:q};case K:case ae:case K|ae:return{shape:"simple",dir:K};case se|K:return{shape:"simple",dir:5};case q|K:return{shape:"simple",dir:6};case se|ae:return{shape:"simple",dir:9};case q|ae:return{shape:"simple",dir:10};case q|K|ae:return{shape:"manifold",dir:se};case se|K|ae:return{shape:"manifold",dir:q};case se|q|ae:return{shape:"manifold",dir:K};case se|q|K:return{shape:"manifold",dir:ae};case 15:return{shape:"manifold4w",dir:q};default:return{shape:"simple",dir:q}}}function $c(a,e,i,t,n,r,s){let o=a.path,c=Re(a,"dir")??e?.types[o]?.dir??q;if(!Er(o)&&/\/manifold4w(?:\/|$)/.test(o))return 15;if(!Er(o)&&/\/manifold(?:\/|$)/.test(o))return c===se||c===q||c===K||c===ae?15&~c:15&~q;if(c===5||c===6||c===9||c===10)return c;let l=c===K||c===ae,d=l?K:se,u=l?ae:q;if(i&&t!==void 0&&n!==void 0&&r){let h=l?[t+1,n]:[t,n+1],m=l?[t-1,n]:[t,n-1],w=!s?.has(ft(h[0],h[1]))&&i.contains(h[0],h[1])&&Ar(i.getStack(h[0],h[1]),r,e),x=!s?.has(ft(m[0],m[1]))&&i.contains(m[0],m[1])&&Ar(i.getStack(m[0],m[1]),r,e);if(w&&!x)return d;if(x&&!w)return u}return d|u}function Hc(a,e,i){let t;if(/\/(?:simple|manifold4w|manifold)(?:\/|$)/.test(a)?t=a.replace(/\/(?:simple|manifold4w|manifold)(?=\/|$)/,`/${e}`):t=`${a.replace(/\/+$/,"")}/${e}`,!i||i.types[t])return t;let n=t.replace(si,"");if(i.types[n])return n;let r=`/obj/machinery/atmospherics/pipe/${e}`;return i.types[r]?r:t}function Nc(a,e,i){let t=si.exec(a);if(t){let n=a.slice(0,t.index),r=`${n}/layer${e}`;if(i?.types[r])return{path:r,pathEncodesLayer:!0};if(Number(t[1])===e)return{path:a,pathEncodesLayer:!0};if(!i||i.types[n])return{path:n,pathEncodesLayer:!1}}else if(i&&e!==2){let n=`${a}/layer${e}`;if(i.types[n])return{path:n,pathEncodesLayer:!0}}return{path:a,pathEncodesLayer:!1}}function Xs(a,e,i,t){let n=t?.path??e.basePath,{shape:r,dir:s}=Oc(a),o=Er(n),c,l=!1;if(o){let h=Nc(n,e.pipingLayer,i);c=h.path,l=h.pathEncodesLayer}else{let h=n,m=si.exec(h);m&&Number(m[1])!==e.pipingLayer&&(h=h.slice(0,m.index)),c=Hc(h,r,i)}let d=t?{kind:De(c),path:c,vars:t.vars.map(h=>({key:h.key,value:h.value}))}:D(c);d=ze(d,"dir",String(s));let u=i?.types[c]?.piping_layer;return e.pipingLayer!==2?d=ze(d,"piping_layer",String(e.pipingLayer)):l||typeof u=="number"&&u!==2?d=ze(d,"piping_layer","2"):d=ze(d,"piping_layer",null),e.color&&e.color.trim()&&!t&&(d=ze(d,"pipe_color",Cr(e.color.trim()))),d}function $s(a,e,i,t,n,r,s,o,c){let l=[],d,u=0;for(let w of a)jc(w.path)&&Gs(w,n)===i.pipingLayer?(u|=$c(w,n,r,s,o,i,c),d||(d=w)):l.push(ie(w));if(t&&!d)return a.map(ie);let h=(e|u)&15,m=Xs(h,i,n,t?d:void 0);return Rr(l,[m])}function Wc(a){return Ac.test(a)}function Fc(a){return Ic.test(a)}function Zc(a,e){let i=a.replace(/\/(?:segment|junction|broken)(?:\/.*)?$/,"")||"/obj/structure/disposalpipe",t=a.includes("/segment")?a:e?.types[`${i}/segment`]?`${i}/segment`:"/obj/structure/disposalpipe/segment",n=e?.types[`${i}/junction`]?`${i}/junction`:"/obj/structure/disposalpipe/junction";return{segment:t,junction:n}}function Uc(a,e){let i=a.path,t=Re(a,"dir")??e?.types[i]?.dir??q;if(/\/junction(?:\/|$)/.test(i))switch(t){case se:return se|q|K;case q:return se|q|ae;case K:return K|ae|q;case ae:return K|ae|se;default:return se|q|K}return t===5||t===6||t===9||t===10?t:t===K||t===ae?K|ae:se|q}function Ys(a,e,i){let{segment:t,junction:n}=Zc(e.basePath,i);switch(a&15){case 0:case se:case q:case se|q:return[D(t,[{key:"dir",value:String(q)}])];case K:case ae:case K|ae:return[D(t,[{key:"dir",value:String(K)}])];case se|K:return[D(t,[{key:"dir",value:"5"}])];case q|K:return[D(t,[{key:"dir",value:"6"}])];case se|ae:return[D(t,[{key:"dir",value:"9"}])];case q|ae:return[D(t,[{key:"dir",value:"10"}])];case se|q|K:return[D(n,[{key:"dir",value:String(se)}])];case se|q|ae:return[D(n,[{key:"dir",value:String(q)}])];case K|ae|q:return[D(n,[{key:"dir",value:String(K)}])];case K|ae|se:return[D(n,[{key:"dir",value:String(ae)}])];case 15:return[D(t,[{key:"dir",value:String(q)}]),D(t,[{key:"dir",value:String(K)}])];default:return[D(t,[{key:"dir",value:String(q)}])]}}function Hs(a,e,i,t,n){let r=[],s=!1,o=0;for(let d of a)Fc(d.path)?(s=!0,o|=Uc(d,n)):r.push(ie(d));if(t&&!s)return a.map(ie);let c=(e|o)&15,l=Ys(c,i,n);return Rr(r,l)}function Rr(a,e){let i=a.slice(),t=i.findIndex(n=>n.kind==="turf"||n.kind==="area");return t>=0?i.splice(t,0,...e):i.push(...e),i}function Ar(a,e,i){return a?e.kind==="cable"?a.some(t=>Us(t,e)):e.kind==="pipe"?a.some(t=>Vc(t.path)&&Gs(t,i)===e.pipingLayer):a.some(t=>Wc(t.path)):!1}function qs(a){let e=[],i=new Map,t=new Map;for(let n of a){let r=Math.round(n.x),s=Math.round(n.y),o=ft(r,s);if(!i.has(o)){let c={x:r,y:s};i.set(o,c),e.push(c),t.set(o,0)}}for(let n of e){let r=ft(n.x,n.y),s=t.get(r)??0;for(let o of Ns)i.has(ft(n.x+o.dx,n.y+o.dy))&&(s|=o.dir);t.set(r,s)}return{ordered:e,byKey:i,masks:t}}function zn(a,e){let i=a.startsWith(e)?a.slice(e.length).replace(/^\/+/,""):a;return i?i.replace(/\//g," · "):a.split("/").at(-1)||a}function Dr(a){let e=[{kind:"cable",basePath:"/obj/structure/cable",pipingLayer:2,label:"Default Cable"},{kind:"cable",basePath:"/obj/structure/cable/yellow",pipingLayer:2,color:"#ffd447",label:"Yellow"},{kind:"cable",basePath:"/obj/structure/cable/red",pipingLayer:2,color:"#ff4d4d",label:"Red (HV)"},{kind:"cable",basePath:"/obj/structure/cable/blue",pipingLayer:2,color:"#4da6ff",label:"Blue"},{kind:"cable",basePath:"/obj/structure/cable/green",pipingLayer:2,color:"#4dff88",label:"Green"}],i=[{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/smart/manifold4w/supply/hidden",pipingLayer:4,color:"#0099ff",label:"Smart Supply (hidden)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/smart/manifold4w/scrubbers/hidden",pipingLayer:2,color:"#ff3333",label:"Smart Scrubbers (hidden)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/smart/manifold4w/general/visible",pipingLayer:3,label:"Smart General (visible)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/simple/supply/hidden",pipingLayer:2,label:"Classic Supply (hidden)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/simple/scrubbers/hidden",pipingLayer:2,label:"Classic Scrubbers (hidden)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/simple/general/visible",pipingLayer:2,label:"Classic General (visible)"}],t=[{kind:"disposal",basePath:"/obj/structure/disposalpipe/segment",pipingLayer:2,label:"Disposal Segment"}];if(!a?.types)return{cable:e,pipe:i,disposal:t};let n=Object.keys(a.types),r=[],s=new Set,o=["/obj/structure/cable","/obj/structure/cable/yellow","/obj/structure/cable/red","/obj/structure/cable/blue","/obj/structure/cable/green","/obj/structure/cable/orange","/obj/structure/cable/cyan","/obj/structure/cable/white"],c=S=>{if(s.has(S)||!a.types[S])return;s.add(S);let L=a.types[S];r.push({kind:"cable",basePath:S,pipingLayer:2,color:L?.color??void 0,label:S==="/obj/structure/cable"?"cable (default)":zn(S,"/obj/structure/cable")})};for(let S of o)c(S);for(let S of n){if(r.length>=12)break;if(!Ws.test(S))continue;let L=S.slice(20);!L||L.split("/").length>3||/\/(?:debug|abstract|broken|multiz|coil)/i.test(L)||c(S)}let l=[],d=new Set,u="/obj/machinery/atmospherics/pipe/smart/manifold4w",h=[`${u}/supply/hidden`,`${u}/scrubbers/hidden`,`${u}/general/hidden`,`${u}/general/visible`,`${u}/supply/visible`,`${u}/scrubbers/visible`,`${u}/cyan/hidden`,`${u}/orange/hidden`,`${u}/yellow/hidden`,`${u}/green/hidden`,`${u}/purple/hidden`,`${u}/dark/hidden`],m=S=>{let L=S.replace(si,""),E=a.types[L]?L:S;if(d.has(E))return;d.add(E);let V=a.types[E],A=V?.piping_layer,O=si.exec(E),F=typeof A=="number"&&A>=1&&A<=5?A:O?Number(O[1]):E.includes("/supply")?4:E.includes("/scrubbers")?2:3;l.push({kind:"pipe",basePath:E,pipingLayer:F,color:V?.color??void 0,label:`Smart · ${zn(E,u)}`})};for(let S of h)a.types[S]&&m(S);for(let S of n){if(l.length>=14)break;(S===u||S.startsWith(`${u}/`))&&m(S)}let w=[],x=new Set,k="/obj/machinery/atmospherics/pipe/simple",g=[`${k}/supply/hidden`,`${k}/scrubbers/hidden`,`${k}/hidden/supply`,`${k}/hidden/scrubbers`,`${k}/general/hidden`,`${k}/general/visible`,`${k}/visible`,`${k}/hidden`,k],C=S=>{let L=S.replace(si,""),E=a.types[L]?L:S;if(x.has(E)||!a.types[E])return;x.add(E);let V=a.types[E],A=V?.piping_layer,O=typeof A=="number"&&A>=1&&A<=5?A:2;w.push({kind:"pipe",basePath:E,pipingLayer:O,color:V?.color??void 0,label:`Classic · ${zn(E,k)}`})};for(let S of g)C(S);for(let S of n){if(w.length>=10)break;if(S===k||S.startsWith(`${k}/`)){if(/\/(?:insulated|heat_exchanging|abstract|broken)/i.test(S))continue;C(S)}}let y=[...l,...w],M=[],P=new Set,_=["/obj/structure/disposalpipe/segment",...n.filter(S=>/^\/obj\/structure\/disposalpipe\/segment(?:\/|$)/.test(S))];for(let S of _)if(!(P.has(S)||!a.types[S])&&(P.add(S),M.push({kind:"disposal",basePath:S,pipingLayer:2,label:zn(S,"/obj/structure/disposalpipe")}),M.length>=6))break;return{cable:r.length?r:e,pipe:y.length?y:i,disposal:M.length?M:t}}function Ks(a,e,i,t){let n=e.filter(h=>a.contains(Math.round(h.x),Math.round(h.y)));if(n.length===0)return 0;let{ordered:r,byKey:s,masks:o}=qs(n),c=new Map;for(let h of r){let m=ft(h.x,h.y),w=o.get(m)??0;for(let x of Ns){let k=h.x+x.dx,g=h.y+x.dy;if(!a.contains(k,g))continue;let C=ft(k,g);if(s.has(C))continue;let y=a.getStack(k,g);if(Ar(y,i,t)){w|=x.dir;let M=c.get(C);M?M.addMask|=x.opp:c.set(C,{x:k,y:g,addMask:x.opp})}}o.set(m,w)}let l=new Set(s.keys()),d=[];for(let h of r){let m=a.getStack(h.x,h.y);if(!m)continue;let w=o.get(ft(h.x,h.y))??0,x;i.kind==="cable"?x=Os(m,w,i,t):i.kind==="pipe"?x=$s(m,w,i,!1,t,a,h.x,h.y,l):x=Hs(m,w,i,!1,t),d.push({x:h.x,y:h.y,nextStack:x})}for(let h of c.values()){let m=a.getStack(h.x,h.y);if(!m)continue;let w;i.kind==="cable"?w=Os(m,h.addMask,i,t):i.kind==="pipe"?w=$s(m,h.addMask,i,!0,t,a,h.x,h.y,l):w=Hs(m,h.addMask,i,!0,t),d.push({x:h.x,y:h.y,nextStack:w})}let u=0;a.beginBatch(`smart_${i.kind}`);try{for(let h of d)a.setTileStack(h.x,h.y,h.nextStack)&&u++}finally{a.commitBatch()}return u}function Gc(a,e,i){if(!a.length)return[];let{ordered:t,masks:n}=qs(a),r=[];for(let s of t){let o=n.get(ft(s.x,s.y))??0,c;e.kind==="cable"?c=Lr(o).map(l=>_r(e,l)):e.kind==="pipe"?c=[Xs(o,e,i)]:c=Ys(o,e,i),r.push({x:s.x,y:s.y,prefabs:c})}return r}function zr(a,e,i){let t=Gc(a,e,i),n=[];for(let r of t)for(let s of r.prefabs)n.push(s);return n}var Xc=1500,oi=25e3,Yc=1e4,Br=5e3,qc=250,Bn=64;function Ce(a,e){return document.documentElement.lang?.toLowerCase().startsWith("zh")?a:e}function zi(){if(window.parent===window)return!1;try{return new URLSearchParams(window.location.search).get("embed")==="1"}catch{return!1}}function Js(a){if(!a)return"";try{let e=new URL(a,window.location.origin),i=e.hostname.toLowerCase();return(i==="127.0.0.1"||i==="localhost"||i==="[::1]"||i==="::1")&&(e.searchParams.set("autoconnect","1"),e.searchParams.set("player","Mapper")),e.href}catch{return a}}function Kc(a){if(!a||!a.trim())return"";try{let e=new URL(a.trim(),window.location.origin);if(e.protocol==="http:"||e.protocol==="https:")return e.href}catch{}return""}function Bi(a){if(a==null)return"null";if(typeof a=="string")return a;if(typeof a=="number"||typeof a=="boolean")return String(a);try{return JSON.stringify(a)}catch{return String(a)}}function Qs(a){if(!a||typeof a!="object")return null;let e=a,i=typeof e.path=="string"?e.path:typeof e.type=="string"?e.type:typeof e.type_path=="string"?e.type_path:"";if(!i)return null;let t=[];if(Array.isArray(e.vars)){for(let n of e.vars)if(n&&typeof n=="object"){let r=n,s=typeof r.key=="string"?r.key:typeof r.name=="string"?r.name:"";s&&t.push({key:s,value:Bi(r.value)})}}else if(e.vars&&typeof e.vars=="object")for(let[n,r]of Object.entries(e.vars))t.push({key:n,value:Bi(r)});return{kind:typeof e.kind=="string"&&e.kind?e.kind:De(i),path:i,vars:t}}function Jc(a){let e=[];if(Array.isArray(a))e=a;else if(a&&typeof a=="object"){let t=a,n=t.atoms??t.objects??t.items??t.contents;if(Array.isArray(n))e=n;else{let r=[];Array.isArray(t.movables)&&r.push(...t.movables),t.turf&&typeof t.turf=="object"&&r.push(t.turf),t.area&&typeof t.area=="object"&&r.push(t.area),e=r}}if(!Array.isArray(e))return[];let i=[];for(let t of e){if(!t||typeof t!="object")continue;let n=t,r=n.id??n.obj_id??n.ref;if(r==null)continue;let s=String(n.path??n.type??n.type_path??"/datum");i.push({id:typeof r=="number"||typeof r=="string"?r:String(r),path:s,name:typeof n.name=="string"?n.name:void 0,icon_state:typeof n.icon_state=="string"?n.icon_state:void 0,dir:typeof n.dir=="number"?n.dir:void 0,kind:typeof n.kind=="string"?n.kind:De(s)})}return i}function Qc(a){let e=a&&typeof a=="object"?a:{},i=String(e.id??e.obj_id??""),t=String(e.path??e.type??e.type_path??""),n=typeof e.name=="string"?e.name:"",r=typeof e.kind=="string"&&e.kind?e.kind:De(t),s=new Map,o=(l,d)=>{if(!(!l||typeof l!="object")){if(Array.isArray(l)){for(let u of l){if(!u||typeof u!="object")continue;let h=u,m=typeof h.name=="string"?h.name:typeof h.key=="string"?h.key:"";if(!m)continue;let w=Bi(h.value),x=h.default!==void 0?Bi(h.default):void 0,k=typeof h.is_own=="boolean"?h.is_own:typeof h.modified=="boolean"?h.modified:typeof h.overridden=="boolean"?h.overridden:d,g=s.get(m);s.set(m,{name:m,value:w,defaultValue:x??g?.defaultValue??(k?void 0:w),isOwn:k||!!g?.isOwn})}return}for(let[u,h]of Object.entries(l)){let m=Bi(h),w=s.get(u);d?s.set(u,{name:u,value:m,defaultValue:w?.defaultValue,isOwn:!0}):w?w.defaultValue=m:s.set(u,{name:u,value:m,defaultValue:m,isOwn:!1})}}};o(e.default_vars??e.defaults,!1),o(e.vars,!1),o(e.own_vars??e.overrides??e.modified_vars,!0);let c=Array.from(s.values()).sort((l,d)=>l.isOwn!==d.isOwn?l.isOwn?-1:1:l.name.localeCompare(d.name));return{id:i,path:t,name:n,kind:r,vars:c}}var Vn=class{constructor(e,i){this.cb=e;this.signal=i;this.barEl=p("div","wb-live-bar"),this.barEl.hidden=!0,this.splitUrlBadge=p("span","wb-live-split-url mono",""),this.splitOpenTabLink=p("a","wb-icon-mini","↗"),this.splitOpenTabLink.target="_blank",this.splitOpenTabLink.rel="noopener noreferrer",this.splitOpenTabLink.title=f("liveOpenTab"),this.splitOpenTabLink.onclick=s=>{if(zi()){s.preventDefault();let o=this.splitOpenTabLink.href;o&&window.parent.postMessage({type:"dmrun:open-external-url",url:o},"*")}};let t=p("button","wb-icon-mini","↻");t.type="button",t.title=f("liveReloadView"),t.onclick=()=>{if(this.iframeLoadedUrl){let s=this.iframeLoadedUrl;this.iframeEl.src="about:blank",requestAnimationFrame(()=>{!this.signal.aborted&&this.splitOpen&&(this.iframeEl.src=s)})}};let n=p("button","wb-icon-mini","×");n.type="button",n.title=f("liveSplitClose"),n.onclick=()=>{this.setSplitOpen(!1)},this.iframeEl=p("iframe","wb-live-iframe"),this.iframeEl.name="dmrun-live-preview",this.iframeEl.setAttribute("title",f("liveWebGpuView")),this.iframeEl.setAttribute("allow","fullscreen; pointer-lock");let r=p("div","wb-live-split-head",p("span","wb-live-split-title",f("liveWebGpuView")),this.splitUrlBadge,p("div","wb-live-split-acts",t,this.splitOpenTabLink,n));this.splitPaneEl=p("section","wb-live-split",r,this.iframeEl),this.splitPaneEl.hidden=!0,this.splitResizerEl=p("div","wb2-resizer wb-live-split-resizer"),this.splitResizerEl.hidden=!0,this.wireSplitResizer(),this.vvHeadEl=p("div","wb-insp-head wb-vv-head"),this.vvAtomsEl=p("div","wb-vv-atoms-sec"),this.vvVarsEl=p("div","wb-vv-vars-sec"),this.vvPanelEl=p("div","wb-vv-panel",this.vvHeadEl,this.vvAtomsEl,this.vvVarsEl),i.addEventListener("abort",()=>{this.stopPolling(),this.stopBootTimer(),this.startAbortCtrl?.abort(),this.startAbortCtrl=null},{once:!0}),this.renderBar(),this.renderVvPanel()}cb;signal;barEl;splitPaneEl;splitResizerEl;vvPanelEl;barOpen=!1;splitOpen=!1;logsExpanded=!1;phase="idle";sessionMode="";paused=!0;tick=0;httpUrl="";instanceId="";instanceName="";studioInstances=[];selectedStudioInstanceId="";errorMsg="";bootLogs=[];snapshots=[];stationZLevels=[];selectedSnapshot="";checkpointSeq=1;busyAction=!1;stopping=!1;checkedInitialStatus=!1;attachUrlValue="http://127.0.0.1:8380";attachTokenValue="";checkpointInputValue="";pollTimer=0;pollInFlight=!1;bootElapsedTimer=0;bootStartedAtMs=0;elapsedMs=0;startAbortCtrl=null;sessionOpSeq=0;iframeEl;iframeLoadedUrl="";splitUrlBadge;splitOpenTabLink;vvTile=null;vvAtoms=[];vvSelectedId=null;vvSelectedObj=null;vvTileLoading=!1;vvObjLoading=!1;vvVarFilter="";vvError="";renderedPhase=null;statusPillEl=null;pushBtnEl=null;bootPillEl=null;bootTailEl=null;bootLogsEl=null;vvHeadEl;vvAtomsEl;vvVarsEl;get isOpen(){return this.barOpen}get isActive(){return this.phase==="booting"||this.phase==="ready"}get isReady(){return this.phase==="ready"}get isSplitOpen(){return this.splitOpen&&this.phase==="ready"&&!!this.httpUrl}get currentPhase(){return this.phase}toggleBar(){this.barOpen=!this.barOpen,this.barEl.hidden=!this.barOpen,this.barOpen&&(!this.checkedInitialStatus||this.phase==="idle")&&!W.demo&&(this.checkedInitialStatus=!0,this.fetchStatus(!0)),this.renderBar(),this.cb.onStateChanged()}openBar(){this.barOpen||(this.barOpen=!0,this.barEl.hidden=!1,(!this.checkedInitialStatus||this.phase==="idle")&&!W.demo&&(this.checkedInitialStatus=!0,this.fetchStatus(!0)),this.renderBar(),this.cb.onStateChanged())}setSplitOpen(e){let i=e&&this.phase==="ready"&&!!this.httpUrl;this.splitOpen=i,this.splitPaneEl.hidden=!i,this.splitResizerEl.hidden=!i,i&&this.syncIframeUrl(),this.renderBar(),this.cb.onStateChanged()}notifyDocDirtyChanged(){this.barOpen&&this.phase==="ready"&&this.renderBar()}onTileSelected(e){if(!e)return;let i=this.cb.getDoc().z,t=!this.vvTile||this.vvTile.x!==e.x||this.vvTile.y!==e.y||this.vvTile.z!==i;this.vvTile={x:e.x,y:e.y,z:i},this.phase==="ready"&&t?this.inspectLiveTile(e.x,e.y,i):t&&this.renderVvPanel()}async inspectLiveTile(e,i,t=this.cb.getDoc().z){if(this.vvTile={x:e,y:i,z:t},this.phase!=="ready"){this.renderVvPanel();return}this.vvTileLoading=!0,this.vvError="",this.renderVvPanel();try{let n=await W.request("atelier/live/vv/tile",{query:{x:e,y:i,z:this.resolveLiveZ(t)},signal:this.signal});if(this.signal.aborted||!this.vvTile||this.vvTile.x!==e||this.vvTile.y!==i||this.vvTile.z!==t)return;if(this.vvAtoms=Jc(n),this.vvSelectedId&&this.vvAtoms.some(r=>String(r.id)===this.vvSelectedId))this.inspectLiveObj(this.vvSelectedId);else if(this.vvAtoms.length>0){let r=String(this.vvAtoms[0].id);this.vvSelectedId=r,this.inspectLiveObj(r)}else this.vvSelectedId=null,this.vvSelectedObj=null}catch(n){if(this.signal.aborted)return;this.vvError=n.message||f("error"),this.vvAtoms=[],this.vvSelectedId=null,this.vvSelectedObj=null}finally{this.vvTileLoading=!1,this.renderVvPanel()}}async inspectLiveObj(e){let i=String(e);if(this.vvSelectedId=i,this.phase==="ready"){this.vvObjLoading=!0,this.renderVvPanel();try{let t=await W.request("atelier/live/vv/obj",{query:{id:i},signal:this.signal});if(this.signal.aborted||this.vvSelectedId!==i)return;this.vvSelectedObj=Qc(t)}catch(t){if(this.signal.aborted)return;$(t.message||f("error"),!0)}finally{this.vvObjLoading=!1,this.renderVvPanel()}}}startPolling(){this.pollTimer||this.signal.aborted||(this.pollTimer=window.setInterval(()=>{if(this.signal.aborted){this.stopPolling();return}this.phase==="booting"||this.phase==="ready"?this.fetchStatus(!1):this.stopPolling()},Xc))}stopPolling(){this.pollTimer&&(clearInterval(this.pollTimer),this.pollTimer=0)}startBootTimer(){this.bootElapsedTimer||this.signal.aborted||(this.bootElapsedTimer=window.setInterval(()=>{if(this.signal.aborted||this.phase!=="booting"){this.stopBootTimer();return}this.bootPillEl&&(this.bootPillEl.textContent=this.formatBootPillText())},1e3))}stopBootTimer(){this.bootElapsedTimer&&(clearInterval(this.bootElapsedTimer),this.bootElapsedTimer=0)}formatBootPillText(){let e=this.bootStartedAtMs>0?Math.max(this.elapsedMs,Date.now()-this.bootStartedAtMs):this.elapsedMs,i=Math.max(0,Math.floor(e/1e3));return`${f("liveBooting")} (${i}s)`}createTimedSignal(e){let i=new AbortController,t=!1,n=()=>i.abort();this.signal.aborted?i.abort():this.signal.addEventListener("abort",n,{once:!0});let r=window.setTimeout(()=>{t=!0,i.abort()},e);return{controller:i,isTimedOut:()=>t,cleanup:()=>{clearTimeout(r),this.signal.removeEventListener("abort",n)}}}applyStatus(e){let i=(e.state??e.status??"").toLowerCase(),t=this.phase,n=this.studioInstances.map(d=>`${d.id}:${d.name}`).join("|");Array.isArray(e.studio_instances)&&(this.studioInstances=e.studio_instances.filter(d=>!!(d&&d.id)),this.studioInstances.length>0&&!this.studioInstances.some(d=>d.id===this.selectedStudioInstanceId)&&(this.selectedStudioInstanceId=this.studioInstances[0].id),this.studioInstances.length>0&&this.attachUrlValue==="http://127.0.0.1:8380"&&(this.attachUrlValue=this.studioInstances[0].base_url||this.attachUrlValue)),e.mode==="attached"||e.mode==="managed"?this.sessionMode=e.mode:(i==="idle"||e.active===!1)&&(this.sessionMode=""),typeof e.instance_id=="string"?this.instanceId=e.instance_id:(i==="idle"||e.active===!1)&&(this.instanceId=""),typeof e.instance_name=="string"?this.instanceName=e.instance_name:(i==="idle"||e.active===!1)&&(this.instanceName="");let r=e.boot_logs??e.logs;Array.isArray(r)&&(this.bootLogs=r.slice(-200)),i==="exited"?(this.phase="error",this.errorMsg=e.error||(e.exit_code!==void 0&&e.exit_code!==null?`Live VM exited (code ${e.exit_code})`:f("liveStartError")),this.stopPolling(),this.stopBootTimer(),this.bootStartedAtMs=0,this.elapsedMs=0,this.splitOpen&&(this.splitOpen=!1,this.splitPaneEl.hidden=!0,this.splitResizerEl.hidden=!0)):i==="error"||i==="failed"||e.error?(this.phase="error",this.errorMsg=e.error||f("liveStartError"),this.stopPolling(),this.stopBootTimer(),this.bootStartedAtMs=0,this.elapsedMs=0,this.splitOpen&&(this.splitOpen=!1,this.splitPaneEl.hidden=!0,this.splitResizerEl.hidden=!0)):i==="starting"||i==="booting"||i==="compiling"?(this.phase="booting",this.errorMsg="",typeof e.elapsed_ms=="number"&&Number.isFinite(e.elapsed_ms)&&e.elapsed_ms>=0?(this.elapsedMs=e.elapsed_ms,this.bootStartedAtMs=Date.now()-e.elapsed_ms):this.bootStartedAtMs||(this.bootStartedAtMs=Date.now()),this.startPolling(),this.startBootTimer()):i==="ready"||i==="paused"||i==="running"||e.active===!0?(this.phase="ready",this.errorMsg="",this.stopBootTimer(),this.bootStartedAtMs=0,this.elapsedMs=0,this.startPolling()):(this.phase="idle",this.errorMsg="",this.stopPolling(),this.stopBootTimer(),this.bootStartedAtMs=0,this.elapsedMs=0,this.splitOpen&&(this.splitOpen=!1,this.splitPaneEl.hidden=!0,this.splitResizerEl.hidden=!0)),typeof e.paused=="boolean"?this.paused=e.paused:i==="paused"?this.paused=!0:(i==="running"||e.running===!0)&&(this.paused=!1);let s=e.tick??e.ticks??e.tick_count;typeof s=="number"&&Number.isFinite(s)&&(this.tick=s);let o=Kc(e.public_url??e.http_url??e.target_url??e.url);o?this.httpUrl=o:this.phase==="idle"&&(this.httpUrl="",this.iframeLoadedUrl="",this.iframeEl.src="about:blank");let c=e.snapshots??e.checkpoints;if(Array.isArray(c)&&(this.snapshots=c,c.length>0&&!c.includes(this.selectedSnapshot)&&(this.selectedSnapshot=c[c.length-1])),Array.isArray(e.station_z_levels)?this.stationZLevels=e.station_z_levels.map(d=>Number(d)).filter(d=>Number.isFinite(d)&&d>=1):this.phase==="idle"&&(this.stationZLevels=[]),this.splitOpen&&this.phase==="ready"&&this.httpUrl&&this.syncIframeUrl(),t!=="ready"&&this.phase==="ready"){let d=this.cb.getSelectedTile();d&&this.inspectLiveTile(d.x,d.y,this.cb.getDoc().z)}let l=this.studioInstances.map(d=>`${d.id}:${d.name}`).join("|");this.renderBar(t!==this.phase||n!==l),t!==this.phase&&(this.renderVvPanel(),this.cb.onStateChanged())}syncIframeUrl(){if(!this.httpUrl)return;let e=Js(this.httpUrl);this.splitUrlBadge.textContent=this.httpUrl,this.splitOpenTabLink.href=e,this.iframeLoadedUrl!==e&&(this.iframeLoadedUrl=e,this.iframeEl.src=e)}async fetchStatus(e=!1){if(this.pollInFlight||this.signal.aborted||W.demo)return;let i=this.sessionOpSeq;this.pollInFlight=!0;try{let t=await W.request("atelier/live/status",{signal:this.signal});if(this.signal.aborted||i!==this.sessionOpSeq)return;this.applyStatus(t??{})}catch(t){if(this.signal.aborted||i!==this.sessionOpSeq)return;if(!e){let n=t.status;(n===404||n===501)&&this.stopPolling()}}finally{this.pollInFlight=!1}}async startManaged(){if(this.busyAction||this.stopping)return;if(W.demo){$(f("liveDemoUnavailable"),!0);return}let e=++this.sessionOpSeq,i=this.createTimedSignal(oi);this.startAbortCtrl=i.controller,this.busyAction=!0,this.errorMsg="",this.bootLogs=[],this.bootStartedAtMs=Date.now(),this.elapsedMs=0,this.phase="booting",this.logsExpanded=!0,this.startBootTimer(),this.renderBar(),this.cb.onStateChanged();try{let t=this.cb.getDoc(),n=this.cb.getIndex(),r=await W.request("atelier/live/start",{method:"POST",body:{...n?.dme?{dme:n.dme}:{},...t.path?{map_path:t.path}:{},start_paused:!0},signal:i.controller.signal});if(this.signal.aborted||e!==this.sessionOpSeq)return;this.applyStatus(r??{state:"booting"}),(this.phase==="booting"||this.phase==="ready")&&(this.startPolling(),$(f("liveStartedToast")))}catch(t){if(this.signal.aborted||e!==this.sessionOpSeq)return;this.phase="error",this.errorMsg=i.isTimedOut()?`Live start request timed out after ${Math.round(oi/1e3)}s — check Studio logs or workspace .dme and retry.`:t.message||f("liveStartError"),this.stopPolling(),this.stopBootTimer(),$(this.errorMsg,!0)}finally{i.cleanup(),this.startAbortCtrl===i.controller&&(this.startAbortCtrl=null),e===this.sessionOpSeq&&(this.busyAction=!1,this.renderBar(),this.renderVvPanel(),this.cb.onStateChanged())}}async attachStudioInstance(e){if(this.busyAction||this.stopping)return;if(W.demo){$(f("liveDemoUnavailable"),!0);return}let i=(e??this.selectedStudioInstanceId??this.studioInstances[0]?.id??"").trim();if(!i){$(f("liveAttachUrlHint"),!0);return}let t=++this.sessionOpSeq,n=this.createTimedSignal(oi);this.startAbortCtrl=n.controller,this.busyAction=!0,this.errorMsg="",this.bootLogs=[],this.bootStartedAtMs=Date.now(),this.elapsedMs=0,this.phase="booting",this.startBootTimer(),this.renderBar(),this.cb.onStateChanged();try{let r=await W.request("atelier/live/start",{method:"POST",body:{instance_id:i},signal:n.controller.signal});if(this.signal.aborted||t!==this.sessionOpSeq)return;this.applyStatus(r??{state:"ready"}),(this.phase==="booting"||this.phase==="ready")&&(this.startPolling(),$(f("liveAttachedToast")))}catch(r){if(this.signal.aborted||t!==this.sessionOpSeq)return;this.phase="error",this.errorMsg=n.isTimedOut()?`Live attach request timed out after ${Math.round(oi/1e3)}s.`:r.message||f("liveStartError"),this.stopPolling(),this.stopBootTimer(),$(this.errorMsg,!0)}finally{n.cleanup(),this.startAbortCtrl===n.controller&&(this.startAbortCtrl=null),t===this.sessionOpSeq&&(this.busyAction=!1,this.renderBar(),this.renderVvPanel(),this.cb.onStateChanged())}}async attachExisting(){if(this.busyAction||this.stopping)return;if(W.demo){$(f("liveDemoUnavailable"),!0);return}let e=this.attachUrlValue.trim();if(!e){$(f("liveAttachUrlHint"),!0);return}let i=++this.sessionOpSeq,t=this.createTimedSignal(oi);this.startAbortCtrl=t.controller,this.busyAction=!0,this.errorMsg="",this.bootLogs=[],this.bootStartedAtMs=Date.now(),this.elapsedMs=0,this.phase="booting",this.startBootTimer(),this.renderBar(),this.cb.onStateChanged();try{let n=await W.request("atelier/live/start",{method:"POST",body:{target_url:e,...this.attachTokenValue.trim()?{admin_token:this.attachTokenValue.trim()}:{}},signal:t.controller.signal});if(this.signal.aborted||i!==this.sessionOpSeq)return;this.applyStatus(n??{state:"ready",http_url:e}),(this.phase==="booting"||this.phase==="ready")&&(this.startPolling(),$(f("liveAttachedToast")))}catch(n){if(this.signal.aborted||i!==this.sessionOpSeq)return;this.phase="error",this.errorMsg=t.isTimedOut()?`Live attach request timed out after ${Math.round(oi/1e3)}s.`:n.message||f("liveStartError"),this.stopPolling(),this.stopBootTimer(),$(this.errorMsg,!0)}finally{t.cleanup(),this.startAbortCtrl===t.controller&&(this.startAbortCtrl=null),i===this.sessionOpSeq&&(this.busyAction=!1,this.renderBar(),this.renderVvPanel(),this.cb.onStateChanged())}}async stop(){if(this.stopping)return;this.sessionOpSeq++,this.stopping=!0,this.stopPolling(),this.stopBootTimer(),this.startAbortCtrl?.abort(),this.startAbortCtrl=null,this.busyAction=!0,this.renderBar();let e=this.createTimedSignal(Yc);try{W.demo||await W.request("atelier/live/stop",{method:"POST",body:{},signal:e.controller.signal})}catch(i){!this.signal.aborted&&!e.isTimedOut()&&$(i.message||f("error"),!0)}finally{e.cleanup(),this.stopping=!1,this.busyAction=!1,this.phase="idle",this.paused=!0,this.tick=0,this.bootStartedAtMs=0,this.elapsedMs=0,this.httpUrl="",this.iframeLoadedUrl="",this.iframeEl.src="about:blank",this.bootLogs=[],this.stationZLevels=[],this.errorMsg="",this.splitOpen=!1,this.splitPaneEl.hidden=!0,this.splitResizerEl.hidden=!0,this.vvAtoms=[],this.vvSelectedId=null,this.vvSelectedObj=null,this.renderBar(),this.renderVvPanel(),this.cb.onStateChanged(),$(f("liveStoppedToast"))}}async runLivePost(e,i={},t){if(!(this.busyAction||this.signal.aborted)){this.busyAction=!0,this.renderBar();try{let n=await W.request(e,{method:"POST",body:i,signal:this.signal});if(this.signal.aborted)return;if(n&&typeof n=="object"){typeof n.paused=="boolean"&&(this.paused=n.paused);let r=n.tick??n.ticks??n.tick_count;typeof r=="number"&&Number.isFinite(r)&&(this.tick=r),Array.isArray(n.snapshots)&&(this.snapshots=n.snapshots)}return t&&$(t),n}catch(n){this.signal.aborted||$(n.message||f("error"),!0);return}finally{this.busyAction=!1,this.renderBar()}}}async togglePauseResume(){this.paused?await this.runLivePost("atelier/live/resume",{})!==void 0&&(this.paused=!1,this.renderBar()):await this.runLivePost("atelier/live/pause",{})!==void 0&&(this.paused=!0,this.renderBar())}resolveLiveZ(e){if(this.stationZLevels.length>0){let i=Math.max(0,Math.min(this.stationZLevels.length-1,Math.round(e)-1));return this.stationZLevels[i]}return e}resolveEditorZ(e,i){if(this.stationZLevels.length>0){let t=this.stationZLevels.indexOf(e);if(t>=0)return t+1}return e===this.resolveLiveZ(i)?i:e}resolveControlTargetCoords(){let e=this.cb.getDoc();if(this.cb.getControlTargetTile){let o=this.cb.getControlTargetTile();return{x:Math.max(1,Math.min(e.width,Math.round(o.x))),y:Math.max(1,Math.min(e.height,Math.round(o.y))),z:o.z||e.z}}let i=this.cb.getSelectedTile();if((this.cb.isSelectedTileExplicit?this.cb.isSelectedTileExplicit():!!i)&&i)return{x:Math.max(1,Math.min(e.width,Math.round(i.x))),y:Math.max(1,Math.min(e.height,Math.round(i.y))),z:e.z};let n=this.cb.getViewportCaptureBounds(),r=Math.round(n.x+Math.max(0,n.width-1)/2),s=Math.round(n.y+Math.max(0,n.height-1)/2);return{x:Math.max(1,Math.min(e.width,r)),y:Math.max(1,Math.min(e.height,s)),z:n.z||e.z}}focusLiveIframe(){this.splitOpen&&requestAnimationFrame(()=>{if(!(this.signal.aborted||!this.splitOpen))try{this.iframeEl.focus(),this.iframeEl.contentWindow?.focus()}catch{}})}async waitForLiveClientConnected(e=Br){let i=Date.now()+e;for(;!this.signal.aborted&&Date.now()<i;){try{let t=await W.request("atelier/live/clients",{signal:this.signal});if(Array.isArray(t?.clients)&&t.clients.length>0)return!0}catch{}await new Promise(t=>{let n=window.setTimeout(t,qc),r=()=>{clearTimeout(n),t()};this.signal.aborted?(clearTimeout(n),t()):this.signal.addEventListener("abort",r,{once:!0})})}return!1}isNoConnectedClientError(e){if(!e||typeof e!="object")return!1;let i=e.status,t=e instanceof Error?e.message:String(e);return i===409&&t.includes("no_connected_client")}async invokeLiveControl(e,i){if(this.busyAction||this.signal.aborted||this.phase!=="ready")return;i.ensureSplitVisibleIfLoaded&&this.iframeLoadedUrl&&!this.splitOpen&&this.httpUrl&&this.setSplitOpen(!0);let t=n=>{typeof n?.paused=="boolean"&&(this.paused=n.paused),$(i.formatSuccess(n)),this.splitOpen&&this.focusLiveIframe(),this.vvTile&&this.inspectLiveTile(this.vvTile.x,this.vvTile.y,this.vvTile.z)};this.busyAction=!0,this.renderBar(),this.renderVvPanel();try{let n=await W.request("atelier/live/control",{method:"POST",body:e,signal:this.signal});if(this.signal.aborted)return;t(n??{})}catch(n){if(this.signal.aborted)return;if(this.isNoConnectedClientError(n)){let r=zi()&&!!this.httpUrl;r?this.openNativeGameWindow():(this.httpUrl&&!this.splitOpen&&this.setSplitOpen(!0),$(Ce("已打开实时画面，正在等待客户端自动连入…","Opened Live View — waiting for client to auto-connect…")));let s=await this.waitForLiveClientConnected(r?Math.max(Br,12e3):Br);if(this.signal.aborted)return;if(s)try{let o=await W.request("atelier/live/control",{method:"POST",body:e,signal:this.signal});if(this.signal.aborted)return;t(o??{});return}catch(o){this.signal.aborted||$(o.message||f("error"),!0);return}$(Ce(`实时客户端尚未连入，请等待画面连接后再点击一次「${i.retryLabel}」`,`No live client connected yet — click "${i.retryLabel}" again once Live View connects.`),!0);return}$(n.message||f("error"),!0)}finally{this.busyAction=!1,this.renderBar(),this.renderVvPanel()}}async controlHumanAtTarget(){let e=this.resolveControlTargetCoords(),i=this.resolveLiveZ(e.z),t=this.stationZLevels.length===0;await this.invokeLiveControl({action:"human",x:e.x,y:e.y,z:i,...t?{relative_z:!0}:{},resume:!0},{retryLabel:Ce("操控角色","Control Character"),ensureSplitVisibleIfLoaded:!0,formatSuccess:n=>Ce(`已切换操控角色 ${n.mob_path||"/mob"} @ (${n.x??e.x}, ${n.y??e.y}, Z${n.z??i}) — 可直接使用 WASD 移动`,`Controlling ${n.mob_path||"/mob"} @ (${n.x??e.x}, ${n.y??e.y}, Z${n.z??i}) — use WASD to move`)})}async controlGhostAtTarget(){let e=this.resolveControlTargetCoords(),i=this.resolveLiveZ(e.z),t=this.stationZLevels.length===0;await this.invokeLiveControl({action:"ghost",x:e.x,y:e.y,z:i,...t?{relative_z:!0}:{},resume:!0},{retryLabel:Ce("自由视角","Free Ghost"),ensureSplitVisibleIfLoaded:!0,formatSuccess:n=>Ce(`已切换自由观察视角 @ (${n.x??e.x}, ${n.y??e.y}, Z${n.z??i})`,`Free Ghost camera active @ (${n.x??e.x}, ${n.y??e.y}, Z${n.z??i})`)})}async teleportToSelectedTile(){let e=this.resolveControlTargetCoords(),i=this.resolveLiveZ(e.z),t=this.stationZLevels.length===0;await this.invokeLiveControl({action:"teleport",x:e.x,y:e.y,z:i,...t?{relative_z:!0}:{},resume:!1},{retryLabel:Ce("传送到此格","Teleport Here"),ensureSplitVisibleIfLoaded:!0,formatSuccess:n=>Ce(`已传送到 (${n.x??e.x}, ${n.y??e.y}, Z${n.z??i})`,`Teleported to (${n.x??e.x}, ${n.y??e.y}, Z${n.z??i})`)})}async possessLiveMob(e){let i=Number(e);Number.isFinite(i)&&await this.invokeLiveControl({action:"possess",mob_id:i,resume:!0},{retryLabel:Ce("附身控制","Possess"),ensureSplitVisibleIfLoaded:!0,formatSuccess:t=>Ce(`已附身控制 #${t.mob_id??i} (${t.mob_path||"/mob"})`,`Possessing #${t.mob_id??i} (${t.mob_path||"/mob"})`)})}openNativeGameWindow(){!this.httpUrl||!zi()||(window.parent.postMessage({type:"dmrun:open-native-game",url:this.httpUrl,playerName:"Mapper",title:"DMRun Live Mapping"},window.location.origin),$(Ce("已打开原生客户端窗口（Mapper）","Opened native client window (Mapper)")))}async stepTicks(e){await this.runLivePost("atelier/live/step",{ticks:e})!==void 0&&(this.paused=!0,await this.fetchStatus(!0),this.vvTile&&this.inspectLiveTile(this.vvTile.x,this.vvTile.y,this.vvTile.z))}async saveCheckpoint(){let i=this.checkpointInputValue.trim()||`pre-test-${this.checkpointSeq++}`;await this.runLivePost("atelier/live/snapshot/save",{name:i},f("liveCheckpointSaved").replace("{name}",i))!==void 0&&(this.snapshots.includes(i)||(this.snapshots=[...this.snapshots,i]),this.selectedSnapshot=i,this.checkpointInputValue="",this.renderBar())}async rewindCheckpoint(){let e=this.selectedSnapshot||this.snapshots[this.snapshots.length-1];if(!e){$(f("liveNoCheckpoint"),!0);return}await this.runLivePost("atelier/live/snapshot/restore",{name:e},f("liveRewound").replace("{name}",e))!==void 0&&(this.paused=!0,await this.fetchStatus(!0),this.vvTile&&this.inspectLiveTile(this.vvTile.x,this.vvTile.y,this.vvTile.z))}async pushEditsToLive(){let e=this.cb.getDoc(),i=e.buildDiffEdits(!1);if(i.length===0){let r=this.cb.getSelectionRect();if(r){let s=Math.min(Bn,r.width),o=Math.min(Bn,r.height);for(let c=0;c<o;c++)for(let l=0;l<s;l++){let d=r.x+l,u=r.y+c,h=e.getStack(d,u);h&&i.push({x:d,y:u,z:e.z,stack:h.map(ie)})}}else{let s=this.cb.getSelectedTile();if(s){let o=e.getStack(s.x,s.y);o&&i.push({x:s.x,y:s.y,z:e.z,stack:o.map(ie)})}}}if(i.length===0){$(f("liveNothingToPush"));return}let t=i.map(r=>({...r,z:this.resolveLiveZ(r.z),...r.repeat?{repeat:r.repeat.map(([s,o,c])=>[s,o,this.resolveLiveZ(c)])}:{}}));await this.runLivePost("atelier/live/patch",{edits:t},f("livePushedToast").replace("{n}",String(t.length)))!==void 0&&this.vvTile&&this.inspectLiveTile(this.vvTile.x,this.vvTile.y,this.vvTile.z)}async captureFromLive(){if(this.busyAction||this.signal.aborted)return;let e=this.cb.getDoc(),i=this.cb.getViewportCaptureBounds(),t=Math.max(1,Math.min(e.width,Math.round(i.x))),n=Math.max(1,Math.min(e.height,Math.round(i.y))),r=i.z||e.z,s=this.resolveLiveZ(r),o=Math.max(1,Math.min(Bn,e.width-t+1,Math.round(i.width))),c=Math.max(1,Math.min(Bn,e.height-n+1,Math.round(i.height)));this.busyAction=!0,this.renderBar();try{let l=await W.request("atelier/live/capture",{method:"POST",body:{x:t,y:n,z:s,width:o,height:c},signal:this.signal});if(this.signal.aborted)return;let d=this.applyCaptureResponse(e,l,t,n,r,o,c);d>0&&this.cb.onDocMutated(),$(f("liveCapturedToast").replace("{n}",String(d)).replace("{w}",String(o)).replace("{h}",String(c)))}catch(l){this.signal.aborted||$(l.message||f("error"),!0)}finally{this.busyAction=!1,this.renderBar()}}applyCaptureResponse(e,i,t,n,r,s,o){if(!i||typeof i!="object")return 0;let c=0;e.beginBatch("live_capture");try{let l=Array.isArray(i.tiles)?i.tiles:Array.isArray(i.edits)?i.edits:null;if(l)for(let d=0;d<l.length;d++){let u=l[d];if(u){if(!Array.isArray(u)&&typeof u=="object"&&"stack"in u){let h=u,m=Number(h.x),w=Number(h.y),x=h.z!==void 0?this.resolveEditorZ(Number(h.z),r):r,g=(Array.isArray(h.stack)?h.stack:[]).map(Qs).filter(C=>C!==null);Number.isFinite(m)&&Number.isFinite(w)&&g.length>0&&e.hasZLoaded(x)&&e.setTileStack(m,w,g,x)&&c++;continue}if(Array.isArray(u)&&d<s*o){let h=d%s,m=Math.floor(d/s),w=t+h,x=n+m,k=u.map(Qs).filter(g=>g!==null);k.length>0&&e.hasZLoaded(r)&&e.setTileStack(w,x,k,r)&&c++}}}}finally{e.commitBatch()}return c}async setLiveVar(e,i,t){if(i.trim())try{if(await W.request("atelier/live/vv/set",{method:"POST",body:{id:/^\d+$/.test(e)?Number(e):e,var:i.trim(),value:t},signal:this.signal}),this.signal.aborted)return;$(`VV ${i.trim()} = ${t}`),await this.inspectLiveObj(e)}catch(n){this.signal.aborted||$(n.message||f("error"),!0)}}async spawnActiveBrushLive(){if(!this.vvTile)return;let e=this.cb.getActiveBrush();try{if(await W.request("atelier/live/vv/spawn",{method:"POST",body:{path:e.path,x:this.vvTile.x,y:this.vvTile.y,z:this.resolveLiveZ(this.vvTile.z),...e.vars.length?{vars:e.vars}:{}},signal:this.signal}),this.signal.aborted)return;$(f("liveVvSpawned").replace("{path}",e.path)),await this.inspectLiveTile(this.vvTile.x,this.vvTile.y,this.vvTile.z)}catch(i){this.signal.aborted||$(i.message||f("error"),!0)}}async deleteLiveAtom(e){try{if(await W.request("atelier/live/vv/delete",{method:"POST",body:{id:typeof e=="string"&&/^\d+$/.test(e)?Number(e):e},signal:this.signal}),this.signal.aborted)return;this.vvSelectedId===String(e)&&(this.vvSelectedId=null,this.vvSelectedObj=null),$(f("liveVvDeleted").replace("{id}",String(e))),this.vvTile&&await this.inspectLiveTile(this.vvTile.x,this.vvTile.y,this.vvTile.z)}catch(i){this.signal.aborted||$(i.message||f("error"),!0)}}renderBar(e=!0){if(!e&&this.renderedPhase===this.phase){let V=document.activeElement,A=V!==null&&this.barEl.contains(V)&&(V instanceof HTMLInputElement||V instanceof HTMLSelectElement);if(this.phase==="ready"&&A&&this.statusPillEl){let O=(this.paused?f("livePausedStatus"):f("liveRunningStatus")).replace("{tick}",String(this.tick));if(this.statusPillEl.textContent=O,this.statusPillEl.className=`wb-live-pill ${this.paused?"is-paused":"is-running"} mono`,this.pushBtnEl){let F=this.cb.getDoc().totalChangedTiles,G=F>0?`${f("livePushMap")} (${F})`:f("livePushMap");this.pushBtnEl.textContent="↑ "+G}return}if(this.phase==="booting"&&this.bootTailEl){this.bootPillEl&&(this.bootPillEl.textContent=this.formatBootPillText()),this.bootTailEl.textContent=this.bootLogs[this.bootLogs.length-1]??"",this.bootLogsEl&&(this.bootLogsEl.textContent=this.bootLogs.length?this.bootLogs.join(`
`):f("liveBootingWait"),this.bootLogsEl.scrollTop=this.bootLogsEl.scrollHeight);return}}if(this.renderedPhase=this.phase,this.statusPillEl=null,this.pushBtnEl=null,this.bootPillEl=null,this.bootTailEl=null,this.bootLogsEl=null,this.barEl.dataset.phase=this.phase,this.phase==="idle"){let V=this.studioInstances.length>0,A=[];if(V){if(this.studioInstances.length>1){let Q=p("select","wb-live-snap-sel mono");for(let be of this.studioInstances)Q.add(new Option(be.name||be.id,be.id));Q.value=this.selectedStudioInstanceId||this.studioInstances[0].id,Q.onchange=()=>{this.selectedStudioInstanceId=Q.value},A.push(Q)}let le=this.studioInstances.find(Q=>Q.id===this.selectedStudioInstanceId)??this.studioInstances[0],J=this.studioInstances.length===1&&le?.name?`⚡ ${f("liveLinkStudioBtn")}: ${le.name}`:`⚡ ${f("liveLinkStudioBtn")}`,z=p("button","wb-live-btn primary",J);z.type="button",z.title=f("liveLinkStudioTip"),z.disabled=this.busyAction,z.onclick=()=>{this.attachStudioInstance(le?.id)},A.push(z,p("span","wb2-sep"))}let O=p("button",`wb-live-btn ${V?"":"primary"}`,"▶ "+f("liveLaunchManaged"));O.type="button",O.disabled=this.busyAction,O.onclick=()=>{this.startManaged()};let F=te(this.attachUrlValue,"text");F.className="wb-live-url-inp mono",F.placeholder="http://127.0.0.1:8380",F.oninput=()=>{this.attachUrlValue=F.value};let G=te(this.attachTokenValue,"password");G.className="wb-live-tok-inp mono",G.placeholder=f("liveAdminTokenOpt"),G.oninput=()=>{this.attachTokenValue=G.value};let X=p("button","wb-live-btn",f("liveAttachBtn"));X.type="button",X.disabled=this.busyAction,X.onclick=()=>{this.attachExisting()},F.onkeydown=G.onkeydown=le=>{le.key==="Enter"&&(le.preventDefault(),this.attachExisting())};let U=p("button","wb-icon-mini","×");U.type="button",U.title=f("close"),U.onclick=()=>{this.barOpen=!1,this.barEl.hidden=!0,this.cb.onStateChanged()};let ee=this.cb.getIndex()?.dme,ye=ee?p("span","wb-live-dme-hint mono",ee.split(/[\\/]/).at(-1)||ee):null;this.barEl.replaceChildren(p("div","wb-live-bar-row",p("span","wb-live-pill is-idle",f("liveMode")),...A,O,ye,p("span","wb2-sep"),p("span","wb-live-lbl",f("liveAttachLabel")),F,G,X,p("span","wb-live-spacer"),U));return}if(this.phase==="booting"){let V=p("button","wb-live-btn",this.logsExpanded?f("liveHideLogs"):f("liveShowLogs"));V.type="button",V.onclick=()=>{this.logsExpanded=!this.logsExpanded,this.renderBar()};let A=p("button","wb-live-btn danger",f("liveStop"));A.type="button",A.disabled=this.stopping,A.onclick=()=>{this.stop()};let O=p("span","wb-live-pill is-booting",this.formatBootPillText()),F=this.bootLogs.length?this.bootLogs.join(`
`):f("liveBootingWait"),G=p("span","wb-live-boot-tail mono",this.bootLogs[this.bootLogs.length-1]??""),X=this.logsExpanded?p("pre","wb-live-logs mono",F):null;this.bootPillEl=O,this.bootTailEl=G,this.bootLogsEl=X;let U=p("div","wb-live-bar-row",p("span","wb-live-spinner"),O,G,p("span","wb-live-spacer"),V,A);X?this.barEl.replaceChildren(U,X):this.barEl.replaceChildren(U),X&&(X.scrollTop=X.scrollHeight);return}if(this.phase==="error"){let V=p("button","wb-live-btn primary",f("liveRetry"));V.type="button",V.onclick=()=>{this.startManaged()};let A=p("button","wb-live-btn",f("liveBackIdle"));A.type="button",A.onclick=()=>{this.phase="idle",this.errorMsg="",this.renderBar(),this.cb.onStateChanged()};let O=this.bootLogs.length?p("pre","wb-live-logs mono",this.bootLogs.slice(-30).join(`
`)):null,F=p("div","wb-live-bar-row",p("span","wb-live-pill is-error",f("liveError")),p("span","wb-live-err-msg",this.errorMsg),p("span","wb-live-spacer"),V,A);O?this.barEl.replaceChildren(F,O):this.barEl.replaceChildren(F);return}let i=(this.paused?f("livePausedStatus"):f("liveRunningStatus")).replace("{tick}",String(this.tick)),t=p("span",`wb-live-pill ${this.paused?"is-paused":"is-running"} mono`,i);this.statusPillEl=t;let n=p("button",`wb-live-btn ${this.paused?"primary":""}`,this.paused?"▶ "+f("liveResume"):"⏸ "+f("livePause"));n.type="button",n.disabled=this.busyAction,n.onclick=()=>{this.togglePauseResume()};let r=p("button","wb-live-btn mono","+1");r.type="button",r.title=f("liveStep1Tip"),r.disabled=this.busyAction,r.onclick=()=>{this.stepTicks(1)};let s=p("button","wb-live-btn mono","+10");s.type="button",s.title=f("liveStep10Tip"),s.disabled=this.busyAction,s.onclick=()=>{this.stepTicks(10)};let o=te(this.checkpointInputValue,"text");o.className="wb-live-ck-inp mono",o.placeholder=`pre-test-${this.checkpointSeq}`,o.oninput=()=>{this.checkpointInputValue=o.value};let c=p("button","wb-live-btn",f("liveSaveCheckpoint"));c.type="button",c.disabled=this.busyAction,c.onclick=()=>{this.saveCheckpoint()};let l=p("select","wb-live-snap-sel mono");if(this.snapshots.length===0)l.add(new Option(f("liveNoSnapshotsOpt"),"")),l.disabled=!0;else{for(let V of this.snapshots)l.add(new Option(V,V));(!this.selectedSnapshot||!this.snapshots.includes(this.selectedSnapshot))&&(this.selectedSnapshot=this.snapshots[this.snapshots.length-1]),l.value=this.selectedSnapshot,l.onchange=()=>{this.selectedSnapshot=l.value}}let d=p("button","wb-live-btn wb-live-rewind","⏪ "+f("liveRewind"));d.type="button",d.disabled=this.busyAction||this.snapshots.length===0,d.onclick=()=>{this.rewindCheckpoint()};let u=this.cb.getDoc().totalChangedTiles,h=u>0?`${f("livePushMap")} (${u})`:f("livePushMap"),m=p("button","wb-live-btn","↑ "+h);m.type="button",m.title=f("livePushTip"),m.disabled=this.busyAction,m.onclick=()=>{this.pushEditsToLive()},this.pushBtnEl=m;let w=p("button","wb-live-btn","↓ "+f("liveCaptureMap"));w.type="button",w.title=f("liveCaptureTip"),w.disabled=this.busyAction,w.onclick=()=>{this.captureFromLive()};let x=p("button","wb-live-btn wb-live-ctrl-human","👤 "+Ce("操控角色","Control Character"));x.type="button",x.disabled=this.busyAction||!this.httpUrl,x.onclick=()=>{this.controlHumanAtTarget()};let k=p("button","wb-live-btn wb-live-ctrl-ghost","👻 "+Ce("自由视角","Free Ghost"));k.type="button",k.disabled=this.busyAction||!this.httpUrl,k.onclick=()=>{this.controlGhostAtTarget()};let g=p("button","wb-live-btn wb-live-ctrl-tp","📍 "+Ce("传送到此格","Teleport Here"));g.type="button",g.disabled=this.busyAction||!this.httpUrl,g.onclick=()=>{this.teleportToSelectedTile()};let C=()=>{let V=this.resolveControlTargetCoords(),A=this.resolveLiveZ(V.z);x.title=Ce(`在 (${V.x}, ${V.y}, Z${A}) 生成/切换可操控角色并启用 WASD 移动`,`Control Character (WASD) at (${V.x}, ${V.y}, Z${A})`),k.title=Ce(`切换到穿墙自由观察者视角 @ (${V.x}, ${V.y}, Z${A})`,`Free Ghost noclip camera @ (${V.x}, ${V.y}, Z${A})`),g.title=Ce(`将当前实时角色传送到 (${V.x}, ${V.y}, Z${A})`,`Teleport active live character to (${V.x}, ${V.y}, Z${A})`)};C(),x.onmouseenter=k.onmouseenter=g.onmouseenter=C;let y=zi()?p("button","wb-live-btn wb-live-ctrl-native","🖥️ "+Ce("原生窗口","Native Window")):null;y&&(y.type="button",y.title=Ce("在独立原生 wgpu 客户端窗口中运行实时映射测试","Open Live Mapping in native wgpu client window"),y.disabled=!this.httpUrl,y.onclick=()=>this.openNativeGameWindow());let M=p("button","wb-live-btn",f("liveSplitToggle"));M.type="button",M.setAttribute("aria-pressed",String(this.splitOpen)),M.disabled=!this.httpUrl,M.onclick=()=>this.setSplitOpen(!this.splitOpen);let P=p("a","wb-live-btn wb-live-link","↗ "+f("liveOpenTab"));this.httpUrl?(P.href=Js(this.httpUrl),P.target="_blank",P.rel="noopener noreferrer",P.onclick=V=>{if(zi()){V.preventDefault();let A=P.href;A&&window.parent.postMessage({type:"dmrun:open-external-url",url:A},"*")}}):P.setAttribute("aria-disabled","true");let _=p("button","wb-live-btn",f("liveVvBtn"));_.type="button",_.onclick=()=>{this.cb.onRequestVvFocus();let V=this.cb.getSelectedTile();V&&this.inspectLiveTile(V.x,V.y,this.cb.getDoc().z)};let S=p("button","wb-live-btn danger",this.sessionMode==="attached"?f("liveDetach"):f("liveStop"));S.type="button",S.disabled=this.busyAction,S.onclick=()=>{this.stop()};let L=this.instanceName?p("span","wb-live-dme-hint mono",this.instanceName):null,E=[x,k,g,y];this.barEl.replaceChildren(p("div","wb-live-bar-row",t,L,p("div","wb-live-grp",n,r,s),p("span","wb2-sep"),p("div","wb-live-grp wb-live-ctrl-grp",...E),p("span","wb2-sep"),p("div","wb-live-grp",o,c,l,d),p("span","wb2-sep"),p("div","wb-live-grp",m,w),p("span","wb2-sep"),p("div","wb-live-grp",M,P,_,S)))}renderVvPanel(){if(this.phase!=="ready"){let x=p("button","wb-mini-btn primary",f("liveOpenControls"));x.type="button",x.onclick=()=>this.openBar(),this.vvHeadEl.replaceChildren(p("div","wb-insp-head-top",p("strong","",f("liveVvTitle"))),ke(f("liveVvInactiveHint"))),this.vvAtomsEl.replaceChildren(x),this.vvVarsEl.replaceChildren();return}let e=this.vvTile??(this.cb.getSelectedTile()?{...this.cb.getSelectedTile(),z:this.cb.getDoc().z}:null),i=p("button","wb-mini-btn","↻");i.type="button",i.title=f("liveVvRefresh"),i.disabled=!e||this.vvTileLoading,i.onclick=()=>{e&&this.inspectLiveTile(e.x,e.y,e.z)};let t=p("button","wb-mini-btn primary-ghost","+ "+f("liveVvSpawnBrush"));t.type="button",t.title=this.cb.getActiveBrush().path,t.disabled=!e,t.onclick=()=>{this.spawnActiveBrushLive()};let n=e?this.resolveLiveZ(e.z):null;this.vvHeadEl.replaceChildren(p("div","wb-insp-head-top",p("strong","",f("liveVvTitle")),e?Je(n!==null&&n!==e.z?`(${e.x}, ${e.y}, Z${e.z}→${n})`:`(${e.x}, ${e.y}, Z${e.z})`):ke(f("selectTileHint"))),p("div","wb-insp-head-meta",i,t));let r=p("div","wb-stack-list wb-vv-atom-list");if(this.vvTileLoading)r.append(ke(f("loading")));else if(this.vvError)r.append(p("div","wb-vv-err",this.vvError));else if(!e)r.append(ke(f("liveVvClickTileHint")));else if(this.vvAtoms.length===0)r.append(ke(f("liveVvEmptyTile")));else for(let x of this.vvAtoms){let k=String(x.id),g=x.path||x.type||"/datum",C=x.kind||De(g),y=k===this.vvSelectedId,P=C!=="turf"&&C!=="area"?p("button","wb-icon-mini danger","×"):null;P&&(P.type="button",P.title=f("liveVvDeleteTip"),P.onclick=S=>{S.stopPropagation(),this.deleteLiveAtom(x.id)});let _=p("div","wb-stack-item wb-vv-atom"+(y?" is-selected":""),p("span","wb-vv-id mono",`#${k}`),p("div","wb-stack-info",p("div","wb-stack-name",x.name||g.split("/").at(-1)||g),p("div","wb-stack-path mono",g)),P);_.onclick=()=>{this.inspectLiveObj(k)},r.append(_)}if(this.vvAtomsEl.replaceChildren(p("div","wb-section-bar",p("h3","",`${f("liveVvAtoms")} (${this.vvAtoms.length})`)),r),!this.vvSelectedId){this.vvVarsEl.replaceChildren(ke(f("liveVvPickAtomHint")));return}let s=this.vvSelectedObj,o=te(this.vvVarFilter,"search");o.className="wb-var-filter",o.placeholder=f("filterVars"),o.oninput=()=>{this.vvVarFilter=o.value,this.renderVvVarRows(l)};let c=p("button","wb-icon-mini","↻");c.type="button",c.title=f("liveVvRefresh"),c.onclick=()=>{this.vvSelectedId&&this.inspectLiveObj(this.vvSelectedId)};let l=p("div","wb-var-rows");this.vvObjLoading&&!s?l.append(ke(f("loading"))):this.renderVvVarRows(l);let d=te("","text");d.className="mono",d.placeholder=f("varKey");let u=te("","text");u.className="mono",u.placeholder=f("varValue");let h=p("button","wb-mini-btn primary","✓");h.type="button",h.title=f("liveVvSetVar");let m=()=>{if(!this.vvSelectedId)return;let x=d.value.trim();if(!/^[A-Za-z_][A-Za-z0-9_]*$/.test(x)){$(f("invalidVarName"),!0);return}this.setLiveVar(this.vvSelectedId,x,u.value.trim()||"null"),d.value="",u.value=""};h.onclick=m,u.onkeydown=x=>{x.key==="Enter"&&(x.preventDefault(),m())};let w=[p("div","wb-section-bar",p("h3","",`${f("liveVvVars")} #${this.vvSelectedId}`),c)];if(s?.path&&w.push(p("div","wb-var-target mono",s.path)),s&&(s.path.startsWith("/mob")||s.kind==="mob")){let x=p("button","wb-live-btn wb-live-possess-btn","🎮 "+Ce("附身控制","Possess"));x.type="button",x.title=Ce(`切换实时客户端操控此生物 #${s.id} (${s.path})`,`Possess and control #${s.id} (${s.path})`),x.disabled=this.busyAction||!Number.isFinite(Number(s.id)),x.onclick=()=>{this.possessLiveMob(s.id)},w.push(p("div","wb-live-vv-actions",x))}w.push(o,l,p("div","wb-var-add-row",d,u,h)),this.vvVarsEl.replaceChildren(...w)}renderVvVarRows(e){let i=this.vvSelectedObj;if(!i){e.replaceChildren(ke(f("loading")));return}let t=this.vvVarFilter.trim().toLowerCase(),n=t?i.vars.filter(l=>l.name.toLowerCase().includes(t)||l.value.toLowerCase().includes(t)):i.vars,r=n.filter(l=>l.isOwn),s=n.filter(l=>!l.isOwn),o=document.createDocumentFragment(),c=l=>{let d=te(l.value,"text");d.className="mono wb-vv-val-inp";let u=p("button","wb-icon-mini","✓");u.type="button",u.title=f("liveVvSetVar");let h=()=>{if(!this.vvSelectedId)return;let w=d.value.trim();w!==l.value&&this.setLiveVar(this.vvSelectedId,l.name,w||"null")};u.onclick=h,d.onkeydown=w=>{w.key==="Enter"&&(w.preventDefault(),h())};let m=p("div","wb-var-row"+(l.isOwn?" is-edited":""),p("div","wb-var-head",p("span","wb-var-name mono",l.name),l.defaultValue!==void 0&&l.isOwn?p("span","wb-var-def mono",`= ${l.defaultValue}`):null),p("div","wb-var-ctrl wb-vv-var-ctrl",d,u));o.append(m)};if(r.length>0){o.append(p("div","wb-var-group-title",`${f("liveVvOwnVars")} (${r.length})`));for(let l of r)c(l)}if(s.length>0){o.append(p("div","wb-var-group-title",`${f("liveVvDefaultVars")} (${s.length})`));let l=t?120:60;for(let d of s.slice(0,l))c(d);s.length>l&&o.append(ke(f("moreVarsHint").replace("{n}",String(s.length-l))))}n.length===0&&o.append(ke(f("noMatchingVars"))),e.replaceChildren(o)}wireSplitResizer(){let e=!1,i=0,t=0;this.splitResizerEl.addEventListener("pointerdown",r=>{r.button===0&&(e=!0,i=r.clientX,t=this.splitPaneEl.getBoundingClientRect().width||420,this.splitResizerEl.setPointerCapture(r.pointerId),this.splitResizerEl.classList.add("is-dragging"),this.iframeEl.style.pointerEvents="none")},{signal:this.signal}),this.splitResizerEl.addEventListener("pointermove",r=>{if(!e)return;let s=this.splitPaneEl.closest(".wb2");if(!s)return;let o=i-r.clientX,c=Math.max(320,Math.round(s.getBoundingClientRect().width*.65)),l=Math.max(260,Math.min(c,Math.round(t+o)));s.style.setProperty("--wb-live-w",`${l}px`)},{signal:this.signal});let n=()=>{e&&(e=!1,this.splitResizerEl.classList.remove("is-dragging"),this.iframeEl.style.pointerEvents="")};this.splitResizerEl.addEventListener("pointerup",n,{signal:this.signal}),this.splitResizerEl.addEventListener("pointercancel",n,{signal:this.signal})}};var eo=`/* DMRun World Studio 2.0 — 3-Pane SS13 Map Editor Workbench */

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
`;document.head.append(p("style","",eo));var Ct="dmrun.world2.autosave",Vr="dmrun.world2.prefabs.local",td="dmrun.world2.minimap.pos.v1",id="dmrun.world2.hotbar.pos.v1",nd={1:"↑",2:"↓",4:"→",8:"←",5:"↗",6:"↘",9:"↖",10:"↙"},to={brush:"M19 3c2-1 3 0 2 2L11 16l-4-4z M7 12c-4 0-3 6-5 8 3 0 8 1 9-4",line:"M5 17 17 5 M3 17h4v4H3z M17 3h4v4h-4z",connect:"M4 6h7v6h2v6h7 M4 6m-2 0a2 2 0 1 0 4 0a2 2 0 1 0-4 0 M20 18m-2 0a2 2 0 1 0 4 0a2 2 0 1 0-4 0 M11 12h4",rect:"M3 5h18v14H3z",rect_outline:"M4 5h16v14H4z M8 9h8v6H8z",fill:"m3 12 9-9 9 9-9 9z M6 2l7 7 M6 14h12 M21 16v5",erase:"m3 14 11-11 7 7-11 11H8z M8 9l7 7 M9 21h12",select:"M3 6V3h3M10 3h4M18 3h3v3M3 10v4M21 10v4M3 18v3h3M10 21h4M18 21h3v-3",paste:"M9 9h12v12H9z M15 6V3H3v12h3",inspect:"M19 11a8 8 0 1 0-16 0 8 8 0 0 0 16 0ZM17 17l5 5M8 11h6M11 8v6",pan:"M12 2v20M2 12h20M9 5l3-3 3 3M19 9l3 3-3 3M9 19l3 3 3-3M5 9l-3 3 3 3",undo:"m8 4-6 6 6 6 M3 10h12a6 6 0 0 1 6 6v3",redo:"m16 4 6 6-6 6 M21 10H9a6 6 0 0 0-6 6v3",rotate:"M3 4v6h6 M3 10a9 9 0 1 1 3 9",mirrorH:"M12 3v18 M4 8l5 4-5 4z M20 8l-5 4 5 4z",mirrorV:"M3 12h18 M8 4l4 5 4-5z M8 20l4-5 4 5z",grid:"M3 3h18v18H3z M9 3v18M15 3v18M3 9h18M3 15h18",layers:"M12 3 2 8l10 5 10-5-10-5z M2 13l10 5 10-5 M2 18l10 5 10-5",search:"M11 19a8 8 0 1 0 0-16 8 8 0 0 0 0 16z M21 21l-4.3-4.3",lint:"M12 2 2 20h20L12 2z M12 9v5 M12 17h.01",fit:"M9 3H3v6 M15 3h6v6 M9 21H3v-6 M15 21h6v-6",expand:"M3 9V3h6M15 3h6v6M3 15v6h6M15 21h6v-6",open:"M3 19V5h7l3 3h7v3M3 19l3-8h16l-3 8z",folder:"M3 7a2 2 0 0 1 2-2h5l2 2h7a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z",new:"M4 12h16M12 4v16",save:"M5 3h11l5 5v13H3V3h2z M7 3v6h9V3 M7 21v-7h10v7",export:"M12 3v12 M7 10l5 5 5-5 M4 17v4h16v-4",play:"M6 4v16l14-8z",panelLeft:"M3 4h18v16H3z M9 4v16",panelRight:"M3 4h18v16H3z M15 4v16",smart:"M13 2 3 14h7l-1 8 10-12h-7l1-8z",areaTint:"M12 3a9 9 0 1 0 9 9c0-1.5-1-2.5-2.5-2.5H16a2 2 0 0 1 0-4h2"};function ve(a,e=16){let i=ei.services.svg;return i("svg",{viewBox:"0 0 24 24",width:String(e),height:String(e),stroke:"currentColor","stroke-width":"1.75","stroke-linecap":"round","stroke-linejoin":"round",fill:a==="play"?"currentColor":"none","aria-hidden":"true"},i("path",{d:to[a]??to.new}))}function Or(a,e){let i=typeof e=="string"?new Blob([e],{type:"application/octet-stream"}):e,t=URL.createObjectURL(i),n=p("a");n.download=a,n.href=t,document.body.append(n),n.click(),n.remove(),setTimeout(()=>URL.revokeObjectURL(t),6e4)}var rd=new Intl.Collator(void 0,{numeric:!0,sensitivity:"base"}).compare;function Vi(a){if(a.path)return a.path.split(/[\\/]/).at(-1)?.replace(/\.dmm$/i,"")??"map";if(a.displayTitle){let e=a.displayTitle.replace(/[^\w.-]+/g,"_").replace(/^_+|_+$/g,"");if(e)return e}return"untitled"}function ro(a){let e=a.toDraftSnapshot();Or(`${Vi(a)}.draft.json`,JSON.stringify(e,null,2))}function io(a,e){let i=[];for(let n=1;n<=a.height&&i.length<500;n++)for(let r=1;r<=a.width&&i.length<500;r++){let s=a.getStack(r,n);if(!s||s.length===0)continue;let o=0,c=0;for(let l of s)l.kind==="turf"&&o++,l.kind==="area"&&c++,e&&!e.types[l.path]&&l.path!=="/turf"&&l.path!=="/area"&&i.push({code:"unknown_type",severity:"warning",message:`Type not found in .dme index: ${l.path}`,x:r,y:n,z:a.z,path:l.path});o===0?i.push({code:"missing_turf",severity:"error",message:"Tile is missing a /turf",x:r,y:n,z:a.z}):o>1&&i.push({code:"duplicate_turf",severity:"warning",message:`Tile has ${o} /turf atoms`,x:r,y:n,z:a.z}),c===0?i.push({code:"missing_area",severity:"error",message:"Tile is missing an /area",x:r,y:n,z:a.z}):c>1&&i.push({code:"duplicate_area",severity:"warning",message:`Tile has ${c} /area atoms`,x:r,y:n,z:a.z})}return i}var bt,jn,On=!1;W.worldDraft={confirmSwitch:()=>!bt?.dirty||Ne(f("discard"),{danger:!0}),forget:()=>{bt=void 0,delete document.documentElement.dataset.worldDirty;try{sessionStorage.removeItem(Ct)}catch{}},recovery:()=>bt?.dirty?Xe(f("exportDraft"),()=>{bt&&ro(bt)}):void 0};window.addEventListener("beforeunload",a=>{bt?.dirty&&(a.preventDefault(),a.returnValue=!0)});function ad(a){if(!(a instanceof HTMLElement))return!1;let e=a.tagName;return e==="INPUT"||e==="TEXTAREA"||e==="SELECT"||a.isContentEditable}var jr=!1;async function $n(a,e){if(W.demo)return null;if(jr)return{cancelled:!0};jr=!0;try{let i=await W.request("system/pick-path",{method:"POST",body:a,signal:e});return!i||typeof i!="object"?null:{path:i.path,relative_path:i.relative_path??null,in_workspace:!!i.in_workspace,cancelled:!!i.cancelled}}catch(i){let t=i.status;if(t===403||t===404||t===501)return null;throw i}finally{jr=!1}}function ao(a,e,i){let t=bt??Fe.createStarterStation();bt=t;let n=jn,r=Ga(),s="brush",o=!0,c=!1,l=t.zLevels.length>1,d=!0,u=!1,h="replace",m=D("/turf/closed/wall"),w=null,x=null,k=null,g=null,C=!1,y=null,M=!1,P=!1,_=!1,S=!1,L=!1,E="types",V="inspector",A=!1,O=[],F=[],G=!1,X=!1,U=Dr(n),ee="cable",ye={cable:0,pipe:0,disposal:0},le=U.pipe[0]?.pipingLayer??2;function J(){let b=U[ee],v=Math.max(0,Math.min(b.length-1,ye[ee]??0)),T=b[v]??b[0];return{...T,pipingLayer:ee==="pipe"?le:T.pipingLayer}}let z={x:t.width/2+.5,y:t.height/2+.5,zoom:32},Q=0,be=0,ue=p("canvas","wb-canvas wb-map");ue.tabIndex=0,ue.setAttribute("role","application");let Se=()=>ue.focus({preventScroll:!0}),N=(b=!1)=>{Q||e.aborted||(Q=requestAnimationFrame(()=>{Q=0,!e.aborted&&Mo()}))},et=new yn(()=>N());n&&et.setIndex(n);let Ze=new Ln(ue,et),so=()=>{clearTimeout(be),be=window.setTimeout(()=>{if(!t.dirty){try{sessionStorage.removeItem(Ct)}catch{}return}try{let b=JSON.stringify(t.toDraftSnapshot());b.length<=262144&&sessionStorage.setItem(Ct,b)}catch{}},1200)},Lt=new En(et,{onSelect:b=>{w=null,m=D(b),s==="inspect"||s==="pan"||s==="paste"||s==="select"||s==="connect"?_e("brush"):pe(),Se()},onPinToHotbar:b=>{mt.pinPath(b)}},e),Me=new An(et,{getDoc:()=>t,getFilter:()=>r,getIndex:()=>n,getActiveBrush:()=>ie(m),onMutated:()=>{Pe()},onPickPrefab:b=>{w=null,m=ie(b),Lt.revealPath(b.path),_e("brush"),pe(),Se()},onCopyTileStamp:(b,v)=>{let T=Oe(t.getStack(b,v));T&&(w=T,_e("brush"),$(`${f("stamp")} (${b}, ${v})`),pe(),Se())}},e),mt=new Rn(et,{getIndex:()=>n,captureCurrent:()=>{if(w)return{kind:"stamp",stack:Oe(w)??[],label:`${f("stamp")}(${w.length})`};let b=m.path.slice(m.path.lastIndexOf("/")+1)||m.path;return{kind:"prefab",prefab:ie(m),label:b.length>10?b.slice(0,9)+"…":b}},onActivateSlot:b=>{b.kind==="prefab"?(w=null,m=ie(b.prefab),Lt.setActivePath(m.path,!0)):w=Oe(b.stack),s==="inspect"||s==="pan"||s==="erase"||s==="paste"||s==="connect"?_e("brush"):pe(),Se()}},e),_t=new Dn({getDoc:()=>t,onJumpTo:(b,v,T)=>{ta(b,v,T)},onHighlightsChanged:()=>N(!0),onMutated:()=>Pe()},e);function $r(){let b=ue.getBoundingClientRect(),v=b.width||640,T=b.height||480,I=v/Math.max(4,z.zoom)*.5,R=T/Math.max(4,z.zoom)*.5;return{minX:Math.max(1,Math.floor(z.x-I)),maxX:Math.min(t.width,Math.ceil(z.x+I)),minY:Math.max(1,Math.floor(z.y-R)),maxY:Math.min(t.height,Math.ceil(z.y+R))}}function oo(){if(C&&g){let b=$r();if(g.x>=b.minX&&g.x<=b.maxX&&g.y>=b.minY&&g.y<=b.maxY)return{x:Math.max(1,Math.min(t.width,Math.round(g.x))),y:Math.max(1,Math.min(t.height,Math.round(g.y))),z:t.z}}return{x:Math.max(1,Math.min(t.width,Math.round(z.x))),y:Math.max(1,Math.min(t.height,Math.round(z.y))),z:t.z}}function lo(){if(k)return{x:Math.max(1,Math.min(t.width,k.x)),y:Math.max(1,Math.min(t.height,k.y)),z:t.z,width:Math.max(1,Math.min(64,k.width)),height:Math.max(1,Math.min(64,k.height))};let{minX:b,maxX:v,minY:T,maxY:I}=$r();if(v-b+1>64){let R=Math.max(1,Math.min(t.width,Math.round(z.x)));b=Math.max(1,Math.min(t.width-63,R-32)),v=Math.min(t.width,b+63)}if(I-T+1>64){let R=Math.max(1,Math.min(t.height,Math.round(z.y)));T=Math.max(1,Math.min(t.height-63,R-32)),I=Math.min(t.height,T+63)}return{x:b,y:T,z:t.z,width:Math.max(1,Math.min(64,v-b+1)),height:Math.max(1,Math.min(64,I-T+1))}}let me=new Vn({getDoc:()=>t,getIndex:()=>n,getActiveBrush:()=>ie(m),getSelectedTile:()=>g?{...g}:null,isSelectedTileExplicit:()=>C,getControlTargetTile:()=>oo(),getSelectionRect:()=>k?{...k}:null,getViewportCaptureBounds:()=>lo(),onDocMutated:()=>Pe(),onStateChanged:()=>{pe(),N(!0)},onRequestVvFocus:()=>{L&&(L=!1,Ae.classList.remove("wb2-right-collapsed"),Wt.setAttribute("aria-pressed","true")),Zn("live_vv")}},e),Ae=p("section","wb wb2"),Hn=p("strong","wb-title"),Hr=p("span","wb2-chip mono"),tt=ii([["1","Z1"]],"1");tt.className="wb2-z-select mono",tt.setAttribute("aria-label","Z-Level"),tt.onchange=()=>{let b=Number(tt.value);Number.isFinite(b)&&ea(b)};let gt=p("button","wb2-chip-btn",ve("layers",14),p("span","",f("multiZPreview")));gt.type="button",gt.dataset.action="multiZPreview",gt.title=f("multiZPreviewTip"),gt.hidden=t.zLevels.length<=1,gt.onclick=()=>{l=!l,l&&cn(),pe(),N(!1),Se()};let Ve=p("button","wb2-dme-badge mono",f("dmeIndexing"));Ve.type="button",Ve.title=f("reindexDme"),Ve.onclick=()=>{qt(!0)};let Et=p("button","wb2-icon-btn",ve("folder",15));Et.type="button",Et.dataset.action="switchWorkspace",Et.title=f("switchWorkspace"),Et.setAttribute("aria-label",f("switchWorkspace")),Et.hidden=!!W.demo,Et.onclick=()=>{qn()};let vt=p("button","wb2-cmd primary",ve("save",15),p("span","",f("saveMap")));vt.type="button",vt.dataset.action="save",vt.title=`${f("saveMap")} (Ctrl+S)`,vt.onclick=()=>{ia()};let li=p("button","wb2-cmd",ve("open",15),p("span","",f("openMap")));li.type="button",li.dataset.action="openMap",li.title=`${f("openMap")} (Ctrl+O)`,li.onclick=()=>na();let ji=p("button","wb2-cmd",ve("new",15),p("span","",f("new")));ji.type="button",ji.dataset.action="newMap",ji.onclick=()=>wo();let Oi=p("button","wb2-cmd",ve("export",15),p("span","",f("exportDmm")));Oi.type="button",Oi.dataset.action="export",Oi.onclick=()=>Kn();let At=p("button","wb2-cmd wb2-live-btn",ve("play",14),p("span","",f("liveMode")));At.type="button",At.dataset.action="live",At.onclick=()=>So();let It=p("button","wb2-icon-btn",ve("expand",16));It.type="button",It.dataset.action="expand",It.title=f("expand"),It.onclick=()=>{Ae.classList.toggle("wb-focus"),It.setAttribute("aria-pressed",String(Ae.classList.contains("wb-focus"))),N(!1),Se()};let ci=p("button","wb2-icon-btn",ve("panelLeft",16));ci.type="button",ci.title=f("toggleLeft"),ci.onclick=()=>{S=!S,Ae.classList.toggle("wb2-left-collapsed",S),ci.setAttribute("aria-pressed",String(!S)),N(!1)};let Wt=p("button","wb2-icon-btn",ve("panelRight",16));Wt.type="button",Wt.title=f("toggleRight"),Wt.onclick=()=>{L=!L,Ae.classList.toggle("wb2-right-collapsed",L),Wt.setAttribute("aria-pressed",String(!L)),N(!1)};let co=p("header","wb2-topbar",p("div","wb2-top-left",ci,Hn,Hr,tt,gt,Ve,Et),p("div","wb2-top-right",li,ji,vt,Oi,At,It,Wt)),uo=[{id:"brush",icon:"brush",labelKey:"brush",key:"B"},{id:"line",icon:"line",labelKey:"line",key:"L"},{id:"connect",icon:"connect",labelKey:"connectTool",key:"C"},{id:"rect",icon:"rect",labelKey:"rect",key:"R"},{id:"rect_outline",icon:"rect_outline",labelKey:"rectOutline",key:""},{id:"fill",icon:"fill",labelKey:"fill",key:"F"},{id:"erase",icon:"erase",labelKey:"erase",key:"E"},{id:"select",icon:"select",labelKey:"selectBox",key:"S"},{id:"paste",icon:"paste",labelKey:"pasteSlot",key:"V"},{id:"inspect",icon:"inspect",labelKey:"inspect",key:"I"},{id:"pan",icon:"pan",labelKey:"pan",key:"Space"}],Nr=new Map,Wr=p("div","wb2-tgroup");for(let b of uo){let v=p("button","wb2-tool-btn",ve(b.icon,15));v.type="button",v.dataset.tool=b.id,v.title=`${f(b.labelKey)}${b.key?` (${b.key})`:""}`,v.setAttribute("aria-label",f(b.labelKey)),v.onclick=()=>{if(b.id==="paste"&&!x){$(f("blockHint"));return}_e(b.id),Se()},Nr.set(b.id,v),Wr.append(v)}let Ft=p("button","wb2-tool-btn",ve("undo",15));Ft.type="button",Ft.dataset.action="undo",Ft.title=`${f("undo")} (Ctrl+Z)`,Ft.onclick=()=>{t.undo()&&Pe(),Se()};let Zt=p("button","wb2-tool-btn",ve("redo",15));Zt.type="button",Zt.dataset.action="redo",Zt.title=`${f("redo")} (Ctrl+Y)`,Zt.onclick=()=>{t.redo()&&Pe(),Se()};let $i=p("button","wb2-tool-btn",ve("rotate",15));$i.type="button",$i.title=`${f("rotate")} (Q / R)`,$i.onclick=()=>{Qn(),Se()};let Hi=p("button","wb2-tool-btn",ve("mirrorH",15));Hi.type="button",Hi.title=`${f("mirrorH")} (H)`,Hi.onclick=()=>{dn("h"),Se()};let Ni=p("button","wb2-tool-btn",ve("mirrorV",15));Ni.type="button",Ni.title=`${f("mirrorV")} (J)`,Ni.onclick=()=>{dn("v"),Se()};let Ut=p("button","wb2-chip-btn",f("pasteModeReplace"));Ut.type="button",Ut.hidden=!0,Ut.onclick=()=>{h=h==="replace"?"overlay":"replace",pe()};let di=p("button","wb2-chip-btn",ve("smart",14),p("span","",f("smartReplace")));di.type="button",di.title=f("smartReplaceTip"),di.onclick=()=>{o=!o,pe(),Se()};let ui=p("button","wb2-chip-btn",ve("grid",14),p("span","",f("grid")));ui.type="button",ui.title=`${f("grid")} (G)`,ui.onclick=()=>{c=!c,pe(),N(!1),Se()};let Wi=p("button","wb2-chip-btn",ve("areaTint",14),p("span","",f("areaTint")));Wi.type="button",Wi.onclick=()=>{r.areaTint=!r.areaTint,r.areaLabels=r.areaTint,pe(),sn(),N(!1),Se()};let $e=p("div","wb2-layer-popover");$e.hidden=!0;let yt=p("button","wb2-chip-btn",ve("layers",14),p("span","",f("layerFilter")));yt.type="button",yt.onclick=b=>{b.stopPropagation(),$e.hidden=!$e.hidden,yt.setAttribute("aria-pressed",String(!$e.hidden)),$e.hidden||sn()};let Fi=p("button","wb2-chip-btn",ve("search",14),p("span","",f("globalSearch")));Fi.type="button",Fi.title=`${f("globalSearch")} (Ctrl+F)`,Fi.onclick=()=>{_t.toggle(m.path)};let Zi=p("button","wb2-chip-btn",ve("lint",14),p("span","",f("lintMap")));Zi.type="button",Zi.dataset.action="lint",Zi.onclick=()=>{qr()};let pi=p("button","wb2-tool-btn",ve("fit",15));pi.type="button",pi.dataset.action="fit",pi.title=`${f("fit")} (0)`,pi.onclick=()=>{rt(),Se()};let po=p("div","wb2-toolbar",Wr,p("span","wb2-sep"),p("div","wb2-tgroup",Ft,Zt),p("span","wb2-sep"),p("div","wb2-tgroup",$i,Hi,Ni,Ut),p("span","wb2-sep"),p("div","wb2-tgroup",di,ui,Wi,yt,Fi,Zi,pi)),Ui=p("div","wb2-connect-bar");Ui.hidden=!0;function Gt(){let b=[{id:"cable",labelKey:"connectKindCable"},{id:"pipe",labelKey:"connectKindPipe"},{id:"disposal",labelKey:"connectKindDisposal"}],v=p("div","wb2-connect-kinds");for(let H of b){let Y=p("button","wb2-connect-kind",f(H.labelKey));Y.type="button",Y.setAttribute("aria-pressed",String(ee===H.id)),Y.onclick=()=>{ee=H.id,Gt(),je(),N(!1),Se()},v.append(Y)}let T=U[ee],I=Math.max(0,Math.min(T.length-1,ye[ee]??0));ye[ee]=I;let R=p("select","wb2-connect-preset mono");R.setAttribute("aria-label",f("connectPreset")),T.forEach((H,Y)=>{let he=H.label?`${H.label} (${H.basePath.split("/").slice(-2).join("/")})`:H.basePath;R.add(new Option(he,String(Y)))}),R.value=String(I),R.onchange=()=>{let H=Number(R.value)||0;ye[ee]=H;let Y=T[H];ee==="pipe"&&Y?.pipingLayer&&(le=Y.pipingLayer),Gt(),je(),N(!1),Se()};let B=null;if(ee==="pipe"){B=p("div","wb2-connect-layers",p("span","wb2-connect-lbl",f("connectLayer")));for(let H of[1,2,3,4,5]){let Y=p("button","wb-pipe-pill"+(le===H?" is-active":""),`L${H}`);Y.type="button",Y.onclick=()=>{le=H,Gt(),je(),N(!1),Se()},B.append(Y)}}let Z=[p("span","wb2-connect-lbl",f("connectTool")),v,R];B&&Z.push(B),Z.push(p("span","wb2-connect-hint",f("connectHint"))),Ui.replaceChildren(...Z)}Gt();let Xt=p("span","wb2-tab-badge mono","");Xt.hidden=!0;let Gi=p("button","wb2-tab is-active",f("tabTypes")),Xi=p("button","wb2-tab",f("tabPrefabs")),Yi=p("button","wb2-tab",f("tabLint"),Xt);Gi.type=Xi.type=Yi.type="button";let qi=p("div","wb2-side-pane wb2-prefabs-pane"),Ki=p("div","wb2-side-pane wb2-lint-pane");qi.hidden=!0,Ki.hidden=!0;let Ji=b=>{E=b,Gi.classList.toggle("is-active",b==="types"),Xi.classList.toggle("is-active",b==="prefabs"),Yi.classList.toggle("is-active",b==="lint"),Lt.root.hidden=b!=="types",qi.hidden=b!=="prefabs",Ki.hidden=b!=="lint",b==="prefabs"&&Yt(),b==="lint"&&on()};Gi.onclick=()=>Ji("types"),Xi.onclick=()=>{Ji("prefabs"),go()},Yi.onclick=()=>Ji("lint");let ho=p("aside","wb2-left",p("div","wb2-side-tabs",Gi,Xi,Yi),Lt.root,qi,Ki),Fr=p("div","wb2-resizer"),Zr=p("div","wb2-resizer wb2-right-resizer");no(Fr,"--wb-left-w",210,460,1,e),no(Zr,"--wb-right-w",240,480,-1,e);let Ue=p("canvas","wb2-minimap-canvas");Ue.width=164,Ue.height=164;let hi=p("button","wb2-minimap-toggle","−");hi.type="button",hi.title="Minimap";let Nn=p("div","wb2-minimap-bar",p("span","wb2-minimap-label",In(),p("span","mono","MAP")),hi);Nn.title=f("dragPanelTip");let Ur=p("div","wb2-minimap",Nn,Ue);hi.onclick=()=>{A=!A,Ue.hidden=A,hi.textContent=A?"+":"−",A||N(!0)};let Qi=!1,Gr=b=>{let v=Ue.getBoundingClientRect();if(v.width<=0||v.height<=0)return;let T=Math.min(v.width/t.width,v.height/t.height),I=t.width*T,R=t.height*T,B=(v.width-I)*.5,Z=(v.height-R)*.5,H=Math.max(0,Math.min(1,(b.clientX-v.left-B)/Math.max(1,I))),Y=Math.max(0,Math.min(1,(b.clientY-v.top-Z)/Math.max(1,R)));z.x=1+H*Math.max(0,t.width-1),z.y=1+(1-Y)*Math.max(0,t.height-1),N(!1)};Ue.addEventListener("pointerdown",b=>{b.button===0&&(Qi=!0,Ue.setPointerCapture(b.pointerId),Gr(b))},{signal:e}),Ue.addEventListener("pointermove",b=>{Qi&&Gr(b)},{signal:e}),Ue.addEventListener("pointerup",()=>{Qi=!1},{signal:e}),Ue.addEventListener("pointercancel",()=>{Qi=!1},{signal:e});let Wn=p("div","wb2-viewport",ue,$e,_t.root,Ur,mt.root);Mr(Ur,Nn,Wn,td,e),Mr(mt.root,mt.headEl,Wn,id,e);let en=p("button","wb2-tab is-active",f("tabInspector")),Fn=p("span","wb2-tab-badge mono","LIVE");Fn.hidden=!0;let tn=p("button","wb2-tab",f("tabLiveVv"),Fn);en.type=tn.type="button",me.vvPanelEl.hidden=!0;function Zn(b){V=b,en.classList.toggle("is-active",b==="inspector"),tn.classList.toggle("is-active",b==="live_vv"),Me.root.hidden=b!=="inspector",me.vvPanelEl.hidden=b!=="live_vv",b==="live_vv"&&g&&me.isReady&&me.inspectLiveTile(g.x,g.y,t.z)}en.onclick=()=>Zn("inspector"),tn.onclick=()=>Zn("live_vv");let fo=p("aside","wb2-right",p("div","wb2-side-tabs",en,tn),Me.root,me.vvPanelEl),bo=p("div","wb2-workspace",ho,Fr,Wn,me.splitResizerEl,me.splitPaneEl,Zr,fo),Xr=p("span","wb2-stat mono","X 1 Y 1 Z 1"),Un=p("button","wb2-stat-btn","−"),nn=p("button","wb2-stat-btn mono","100%"),Gn=p("button","wb2-stat-btn","+");Un.type=nn.type=Gn.type="button",Un.onclick=()=>Jn(1/1.25),Gn.onclick=()=>Jn(1.25),nn.onclick=()=>{z.zoom=32,je(),N(!1)};let fi=p("span","wb2-stat wb2-backend mono",Ze.backend.toUpperCase());fi.title=Ze.backend==="webgl2"?f("backendWebgl2Tip"):f("backendCanvas2dTip");let rn=p("span","wb2-stat wb2-brush-stat mono",""),it=p("span","wb2-mod-pill","");it.hidden=!0;let Xn=p("span","wb2-stat mono",""),Yr=p("span","wb2-stat mono",""),mo=p("footer","wb2-statusbar",p("div","wb2-stat-group",Xr,p("div","wb2-zoom-ctrl",Un,nn,Gn),fi),p("div","wb2-stat-group",it,rn),p("div","wb2-stat-group",Xn,Yr)),nt=p("div","wb-nodme-banner");nt.setAttribute("role","status"),nt.hidden=!0;let bi=p("button","wb-nodme-dismiss","×");bi.type="button",bi.title=f("noDmeBannerDismiss"),bi.setAttribute("aria-label",f("noDmeBannerDismiss")),bi.onclick=()=>{On=!0,nt.hidden=!0,N(!1)};let an=p("button","wb-mini-btn primary",ve("folder",13),p("span","",f("switchWorkspace")));an.type="button",an.hidden=!!W.demo,an.onclick=()=>{qn()},nt.append(p("span","wb-nodme-pill mono",f("noDmeBannerTitle")),p("span","wb-nodme-msg",f("noDmeBannerBody")),an,bi),Ae.append(co,po,Ui,me.barEl,nt,bo,mo),a.replaceChildren(Ae);function sn(){let b=p("div","wb2-lp-presets"),v=["all","structure","atmos","power","areas","playview"];for(let B of v){let Z=p("button","wb-mini-btn",f(`preset_${B}`));Z.type="button",Z.onclick=()=>{r=Xa(B,r),sn(),pe(),N(!0)},b.append(Z)}let T=p("div","wb2-lp-table");T.append(p("div","wb2-lp-head",p("span","",f("layerFilter")),p("span","",f("visibleCol")),p("span","",f("lockedCol"))));for(let B of Ua){let Z=te("","checkbox");Z.checked=r.visible[B],Z.onchange=()=>{r.visible[B]=Z.checked,N(!0),Me.refresh()};let H=te("","checkbox");H.checked=r.locked[B],H.onchange=()=>{r.locked[B]=H.checked,Me.refresh()},T.append(p("div","wb2-lp-row",p("span","",f(`cat_${B}`)),Z,H))}let I=p("div","wb2-lp-pipes");for(let B of[1,2,3,4,5]){let Z=p("button","wb-pipe-pill"+(r.pipeLayers[B]?" is-active":""),`L${B}`);Z.type="button",Z.onclick=()=>{r.pipeLayers[B]=!r.pipeLayers[B],sn(),N(!1)},I.append(Z)}let R=p("button","wb-icon-mini","×");R.type="button",R.onclick=()=>{$e.hidden=!0,yt.setAttribute("aria-pressed","false")},$e.replaceChildren(p("div","wb2-lp-top",p("strong","",f("layerFilter")),R),p("div","wb2-lp-sec-label",f("layerPreset")),b,T,p("div","wb2-lp-sec-label",f("pipeLayersLabel")),I)}document.addEventListener("pointerdown",b=>{!$e.hidden&&!$e.contains(b.target)&&!yt.contains(b.target)&&($e.hidden=!0,yt.setAttribute("aria-pressed","false"))},{signal:e});async function go(){if(!W.demo)try{let b=await W.request("atelier/prefabs/list",{signal:e}),v=Array.isArray(b)?b:b?.prefabs;if(Array.isArray(v)){O=v,Yt();return}}catch{}try{let b=localStorage.getItem(Vr);O=b?JSON.parse(b):[]}catch{O=[]}Yt()}async function vo(){if(!x){$(f("blockHint"),!0);return}let b=prompt(f("prefabNamePrompt"),x.label||`Prefab ${x.width}x${x.height}`);if(!b||!b.trim())return;let v={id:`pf-${Date.now()}-${Math.random().toString(36).slice(2,7)}`,name:b.trim(),width:x.width,height:x.height,created_at:Date.now(),tiles:x.tiles.map(I=>Oe(I))},T=!1;if(!W.demo)try{let I=await W.request("atelier/prefabs/save",{method:"POST",body:{id:v.id,name:v.name,width:v.width,height:v.height,tiles:v.tiles},signal:e}),R=I&&"prefab"in I&&I.prefab?I.prefab:I;R?.id&&(v.id=R.id,v.created_at=R.created_at??v.created_at),T=!0}catch{}if(O.unshift(v),!T)try{localStorage.setItem(Vr,JSON.stringify(O.slice(0,50)))}catch{}$(f("prefabSaved")),Yt()}async function yo(b){if(!W.demo)try{await W.request("atelier/prefabs/delete",{method:"POST",body:{id:b},signal:e})}catch{}O=O.filter(v=>v.id!==b);try{localStorage.setItem(Vr,JSON.stringify(O.slice(0,50)))}catch{}$(f("prefabDeleted")),Yt()}function Yt(){let b=p("button","primary wb-mini-btn","+ "+f("savePrefabBtn"));b.type="button",b.disabled=!x,b.onclick=()=>{vo()};let v=p("div","wb2-prefab-list");if(!O.length)v.append(ke(f("prefabsEmpty")));else for(let T of O){let I=p("button","wb-icon-mini danger","×");I.type="button",I.title=f("remove"),I.onclick=B=>{B.stopPropagation(),yo(T.id)};let R=p("div","wb2-prefab-card",p("div","wb2-prefab-info",p("strong","",T.name),Je(`${T.width}×${T.height}`)),I);R.onclick=()=>{x={width:T.width,height:T.height,tiles:T.tiles.map(B=>Oe(B)),label:T.name},_e("paste"),Se()},v.append(R)}qi.replaceChildren(p("div","wb2-pane-head",b),v)}async function qr(){if(!G){G=!0,Ji("lint"),S&&(S=!1,Ae.classList.remove("wb2-left-collapsed")),on();try{if(!W.demo&&t.path&&t.sha256&&!t.isMerged)try{F=(await W.request("atelier/dmm/lint",{method:"POST",body:{path:t.path,z:t.z,...n?.dme?{dme:n.dme}:{},max_issues:500},signal:e})).issues??[]}catch{F=io(t,n)}else F=io(t,n);Yn()}finally{G=!1,on()}}}function Yn(){t.lintHighlights.clear();let b={info:1,warning:2,error:3};for(let v of F){if(v.z!==t.z||!t.contains(v.x,v.y))continue;let T=t.tileIndex(v.x,v.y),I=t.lintHighlights.get(T),R=v.severity==="error"||v.severity==="warning"?v.severity:"info";(!I||b[R]>b[I])&&t.lintHighlights.set(T,R)}F.length>0?(Xt.textContent=String(F.length),Xt.hidden=!1):Xt.hidden=!0,N(!0)}function on(){let b=p("button","primary wb-mini-btn",G?f("lintRunning"):f("lintMap"));b.type="button",b.disabled=G,b.onclick=()=>{qr()};let v=p("button","wb-mini-btn",f("clearHighlight"));v.type="button",v.disabled=F.length===0,v.onclick=()=>{F=[],Yn(),on()};let T=0,I=0,R=0;for(let H of F)H.severity==="error"?T++:H.severity==="warning"?I++:R++;let B=F.length===0?f("lintClean"):f("lintSummary").replace("{e}",String(T)).replace("{w}",String(I)).replace("{i}",String(R)),Z=p("div","wb2-lint-list");for(let H of F.slice(0,300)){let Y=p("button",`wb2-lint-item sev-${H.severity}`,p("div","wb2-lint-top",Je(`(${H.x},${H.y},Z${H.z})`),p("span","mono",H.code)),p("div","wb2-lint-msg",H.message));Y.type="button",Y.onclick=()=>{ta(H.x,H.y,H.z)},Z.append(Y)}Ki.replaceChildren(p("div","wb2-pane-head",b,v),p("div","wb2-lint-summary mono",B),Z)}async function qt(b=!1){if(W.demo){nt.hidden=!0,Ve.textContent=f("dmeFallback"),Rt();return}b&&(On=!1),Ve.textContent=f("dmeIndexing");try{let v=await W.request("atelier/project/dmes",{signal:e});if(e.aborted)return;if(Array.isArray(v?.dmes)&&v.dmes.length===0){n=void 0,jn=void 0,Ve.textContent=f("dmeFallback"),Ve.title=f("reindexDme"),Ve.classList.remove("is-ready"),nt.hidden=On,Rt(),N(!1);return}nt.hidden=!0}catch{}try{let v=await W.request("atelier/project/index",{query:b?{refresh:1}:void 0,signal:e});if(e.aborted)return;if(v&&v.types&&typeof v.types=="object"){n=v,jn=v,nt.hidden=!0,et.setIndex(v),Me.clearTypeVarsCache(),Ve.textContent=f("dmeReady").replace("{n}",String(v.type_count??Object.keys(v.types).length)).replace("{ms}",String(v.parse_ms??0)),Ve.title=`${v.dme||".dme"} · ${f("reindexDme")}`,Ve.classList.add("is-ready"),U=Dr(v),ye.cable=Math.min(ye.cable,Math.max(0,U.cable.length-1)),ye.pipe=Math.min(ye.pipe,Math.max(0,U.pipe.length-1)),ye.disposal=Math.min(ye.disposal,Math.max(0,U.disposal.length-1)),le=U.pipe[ye.pipe]?.pipingLayer??le,Gt(),Rt(),Ze.invalidateAll(),N(!0);return}}catch{}e.aborted||(Ve.textContent=f("dmeFallback"),Ve.classList.remove("is-ready"),Rt())}function Rt(){let b=t.collectAllPaths();Lt.setData(n,b),Lt.setActivePath(m.path);let v=new Set(b);if(n?.types)for(let T of Object.keys(n.types))v.add(T);mt.syncAvailablePaths(v)}async function ln(b){let v=await W.request("system/workspace",{method:"POST",body:{path:b},signal:e});return n=void 0,jn=void 0,On=!1,et.setIndex(void 0),Me.clearTypeVarsCache(),Ze.invalidateAll(),v}async function qn(b){try{let v=await $n({kind:"folder",title:f("switchWorkspace")},e);if(v===null)return $(f("pickerUnavailable"),!0),!1;if(v.cancelled||!v.path)return!1;let T=await ln(v.path);return await qt(!0),$(f("workspaceSwitched").replace("{path}",T.workspace_root)),b?.(),!0}catch(v){return v instanceof DOMException&&v.name==="AbortError"||$(v.message||f("error"),!0),!1}}function Kr(b){let v=te("","file");v.accept=".dmm",v.multiple=!0,v.hidden=!0,v.addEventListener("cancel",()=>v.remove(),{once:!0}),v.onchange=async()=>{let T=Array.from(v.files??[]);if(v.remove(),T.length!==0)try{if(t.dirty&&!await Ne(f("discard"),{danger:!0,signal:e}))return;if(T.length===1){let I=T[0],R=await I.text(),B=wn(R,I.name),Z=Fe.fromFullMap(B[0]);for(let H=1;H<B.length;H++)Z.loadZLevel(B[H],{switchTo:!1,targetZ:B[H].z});Z.switchZ(B[0].z),Z.savedRevision=Z.revision,wt(Z),rt(),$(`${I.name} (${t.width}×${t.height} · Z${t.z})`)}else{T.sort((B,Z)=>rd(B.name,Z.name));let I=await Promise.all(T.map(async B=>({name:B.name,text:await B.text()}))),R=Fe.mergeParsedMaps(I);wt(R),rt(),$(f("mergeOpenedToast").replace("{n}",String(T.length)).replace("{w}",String(t.width)).replace("{h}",String(t.height)).replace("{z}",String(t.zLevels.length)))}b?.()}catch(I){$(I.message||f("error"),!0)}},document.body.append(v),v.click()}let mi=new Map;async function gi(b){if(t.hasZLoaded(b))return!0;if(!t.zLevels.includes(b)||W.demo)return!1;let v=mi.get(b);if(v)return v;let T=t,I=t.zSources?.get(b),R=I?I.path:t.path,B=I?I.sourceZ:b;if(!R)return!1;let Z;return Z=(async()=>{try{let H=await W.request("atelier/dmm/map",{method:"POST",body:{path:R,z:B},signal:e});return e.aborted||t!==T?!1:(I?t.loadZLevelPadded(H,b,!1):t.loadZLevel(H,{switchTo:!1,targetZ:b}),N(!0),!0)}catch{return!1}finally{mi.get(b)===Z&&mi.delete(b)}})(),mi.set(b,Z),Z}function cn(){if(!l||t.z<=1||W.demo)return;let b=t.z-1,v=t.z-2,T=t.zLevels.includes(b)&&!t.hasZLoaded(b),I=v>=1&&t.zLevels.includes(v)&&!t.hasZLoaded(v);!T&&!I||t.hasOpenspaceTurf(t.z)&&(T?gi(b).then(R=>{R&&l&&t.z===b+1&&t.z>2&&t.zLevels.includes(v)&&!t.hasZLoaded(v)&&t.hasOpenspaceTurf(b)&&gi(v)}):I&&t.hasOpenspaceTurf(b)&&gi(v))}async function Jr(){if(!(!t.zSources||t.zSources.size===0)){for(let b of t.zLevels)if(!t.hasZLoaded(b)&&!await gi(b))throw new Error(`Failed to load Z${b}`)}}async function xt(b,v=1,T){let I=await W.request("atelier/dmm/map",{method:"POST",body:{path:b,z:v},signal:e});e.aborted||(wt(Fe.fromFullMap(I)),T?(z.x=Math.max(1,Math.min(t.width,T.centerX)),z.y=Math.max(1,Math.min(t.height,T.centerY)),z.zoom=T.zoom??32,N(!0)):rt(),$(`${b} (${t.width}×${t.height} · Z${t.z})`))}async function Qr(b,v,T){if(b.length===0)return;if(b.length===1&&(!T||T.length===0)){await xt(b[0],1);return}let I=await W.request("atelier/dmm/merge",{method:"POST",body:{paths:b},signal:e});e.aborted||(wt(Fe.fromMergedMap(I,v,T)),rt(),$(f("mergeOpenedToast").replace("{n}",String(b.length)).replace("{w}",String(t.width)).replace("{h}",String(t.height)).replace("{z}",String(t.zLevels.length))))}async function ea(b){if(t.hasZLoaded(b))t.switchZ(b);else if(!W.demo&&(t.zSources?.has(b)||t.path)){let v=await gi(b);if(e.aborted)return;if(!v||!t.switchZ(b)){$(f("error"),!0),tt.value=String(t.z);return}}else return;cn(),_t.syncHighlightsForActiveZ(),Yn(),Rt(),Me.refresh(),me.onTileSelected(g),pe(),N(!0)}function wt(b){mi.clear(),t=b,bt=b,l=b.zLevels.length>1,k=null,g={x:Math.ceil(t.width/2),y:Math.ceil(t.height/2)},C=!1,F=[],Xt.hidden=!0,_t.clearHighlights(),Ze.invalidateAll(),Rt(),Me.setTile(g),me.onTileSelected(g),pe(),cn(),N(!0)}async function ta(b,v,T){T!==t.z&&await ea(T),z.x=b,z.y=v,z.zoom=Math.max(z.zoom,32),g={x:b,y:v},C=!0,Me.setTile(g),me.onTileSelected(g),je(),N(!0)}async function ia(){if(!X){if(!t.path||!t.sha256||t.isMerged||W.demo){Kn();return}if(!t.dirty){$(f("saveNoChanges"));return}X=!0,vt.disabled=!0;try{let b=t.buildSavePayload({sanitize:d,pruneUnusedKeys:u,dme:n?.dme}),v=await W.request("atelier/dmm/save",{method:"POST",body:b,signal:e});if(e.aborted)return;t.markSaved(v.sha256);try{sessionStorage.removeItem(Ct)}catch{}pe(),Me.refresh(),N(!0),$(f("saveSuccess").replace("{path}",v.path).replace("{n}",String(v.edited_tiles)))}catch(b){b.status===409?($(f("saveConflict"),!0),Kn(f("saveConflict"))):$(b.message||f("error"),!0)}finally{X=!1,vt.disabled=!1}}}async function xo(){if(W.demo||!t.path||!t.sha256||t.isMerged){!W.demo&&t.isMerged&&await Jr(),Or(`${Vi(t)}.dmm`,t.serializeTgm());return}let b=t.buildExportFullPayload({sanitize:d,pruneUnusedKeys:u,dme:n?.dme}),v=await fetch("/api/v1/atelier/dmm/export-full",{method:"POST",cache:"no-store",credentials:"same-origin",signal:e,body:JSON.stringify(b),headers:{"Content-Type":"application/json",Accept:"application/octet-stream",...W.token&&{Authorization:"Bearer "+W.token},...W.bridgeToken&&{"X-DMRun-Token":W.bridgeToken}}});if(v.status===401&&W.onUnauthorized(),v.status===409)throw new Error(f("saveConflict"));if(!v.ok){let I=await v.json().catch(()=>({}));throw new Error(I.error??`HTTP ${v.status}`)}let T=await v.blob();Or(`${Vi(t)}.dmm`,T)}function na(){let b=te("","search");b.placeholder=f("openMapFilter");let v=p("div","wb2-modal-list"),T=p("div","wb2-modal-preview muted",f("loading")),I=ii([["1","Z1"]],"1"),R=p("button","primary",f("openFullMap"));R.type="button",R.disabled=!0;let B="",Z=0,H=[],Y=[],he=p("div","stack");he.hidden=!0,he.style.gap="6px",he.style.padding="8px 10px",he.style.borderRadius="7px",he.style.border="1px solid var(--bd)",he.style.background="var(--s2)";let de=p("div","stack");de.hidden=!0,de.style.gap="6px",de.style.padding="9px 10px",de.style.borderRadius="7px",de.style.border="1px solid color-mix(in srgb, var(--tl) 42%, var(--bd))",de.style.background="var(--s2)";let ge=te("","file");ge.accept=".json";let Ge=Xe(f("browseLocalDmm"),async()=>{if(!W.demo){let oe=await $n({kind:"file",extensions:["dmm"],title:f("browseLocalDmm")},e);if(oe!==null){if(oe.cancelled||!oe.path||t.dirty&&!await Ne(f("discard"),{danger:!0,signal:e})||!Ee.open||e.aborted)return;if(oe.in_workspace&&oe.relative_path){await xt(oe.relative_path,1),Ee.close();return}let ne=await ln(oe.path);if(await qt(!0),ne.relative_path){await xt(ne.relative_path,1),$(f("workspaceSwitched").replace("{path}",ne.workspace_root)),Ee.close();return}}}Kr(()=>Ee.close())},"wb2-open-browse-btn");Ge.prepend(ve("open",15));let He=Xe(f("mergeLocalFiles"),()=>{Kr(()=>Ee.close())});He.prepend(ve("layers",15));let ca=W.demo?null:Xe(f("switchWorkspace"),async()=>{await qn(()=>{B="",Y.length=0,Jt(),ua(),er()})});ca?.prepend(ve("folder",15));let Ee=wi(f("openMap"),ti(Ge,He,ca),he,p("div","wb2-open-grid",p("div","stack",b,v),p("div","stack",T,Ke("Z-Level",I),R,p("hr","wb2-hr"),Ke(f("importDraftJson"),ge))),de);Ee.classList.add("wb-dialog","wb2-open-dialog");let da=async oe=>{B=oe,R.disabled=!0,T.textContent=f("loading");try{let ne=await W.request("atelier/dmm/summary",{query:{path:oe,z:1},wrap:"summary",signal:e});if(!Ee.open||B!==oe)return;I.replaceChildren(...ne.z_levels.map(Ie=>new Option(`Z${Ie}`,String(Ie))));let xe=p("img","wb2-open-minimap");xe.src=`data:image/png;base64,${ne.minimap_png_base64}`,T.replaceChildren(xe,p("div","mono",`${ne.width} × ${ne.height} · ${ne.z_levels.length} Z`)),R.disabled=!1}catch(ne){T.textContent=ne.message||f("error")}},Jt=()=>{if(Y.length===0){de.hidden=!0,de.replaceChildren();return}de.hidden=!1;let oe=p("button","wb-mini-btn",f("mergeClear"));oe.type="button",oe.onclick=()=>{Y.length=0,Jt(),Qt()};let ne=p("button","primary wb-mini-btn",f("mergeOpenBtn").replace("{n}",String(Y.length)));ne.type="button",ne.onclick=async()=>{if(Y.length!==0&&!(t.dirty&&!await Ne(f("discard"),{danger:!0,signal:e}))&&!(!Ee.open||e.aborted)){ne.disabled=!0;try{await Qr([...Y]),Ee.close()}catch(Le){$(Le.message||f("error"),!0),ne.disabled=!1}}};let xe=p("div","",p("strong","",f("mergeQueueTitle")),p("div","row",oe,ne));xe.style.display="flex",xe.style.alignItems="center",xe.style.justifyContent="space-between",xe.style.gap="8px",xe.style.flexWrap="wrap";let Ie=p("div","stack");Ie.style.gap="4px",Ie.style.maxHeight="156px",Ie.style.overflowY="auto",Y.forEach((Le,Te)=>{let Be=p("span","wb2-chip mono",`Z${Te+1}`);Be.style.flex="none";let qe=p("span","mono",Le);qe.title=Le,qe.style.flex="1",qe.style.minWidth="0",qe.style.overflow="hidden",qe.style.textOverflow="ellipsis",qe.style.whiteSpace="nowrap",qe.style.fontSize="11px";let yi=p("button","wb-icon-mini","↑");yi.type="button",yi.title=f("moveUpShort"),yi.disabled=Te===0,yi.onclick=()=>{if(Te<=0)return;let tr=Y[Te-1];Y[Te-1]=Y[Te],Y[Te]=tr,Jt(),Qt()};let xi=p("button","wb-icon-mini","↓");xi.type="button",xi.title=f("moveDownShort"),xi.disabled=Te===Y.length-1,xi.onclick=()=>{if(Te>=Y.length-1)return;let tr=Y[Te+1];Y[Te+1]=Y[Te],Y[Te]=tr,Jt(),Qt()};let un=p("button","wb-icon-mini danger","×");un.type="button",un.title=f("remove"),un.onclick=()=>{Y.splice(Te,1),Jt(),Qt()};let kt=p("div","",Be,qe,yi,xi,un);kt.style.display="flex",kt.style.alignItems="center",kt.style.gap="5px",kt.style.padding="3px 6px",kt.style.borderRadius="5px",kt.style.background="var(--sf)",kt.style.border="1px solid var(--bd)",Ie.append(kt)}),de.replaceChildren(xe,Ie)},Qt=()=>{H.length&&v.replaceChildren(...H.map(oe=>{let ne=p("button","file-choice"+(oe.path===B?" current":""),oe.path);ne.type="button",ne.style.flex="1",ne.style.minWidth="0",ne.onclick=()=>{for(let Te of v.querySelectorAll("button.file-choice"))Te.classList.toggle("current",Te===ne);da(oe.path)},ne.ondblclick=()=>{B||(B=oe.path),R.click()};let xe=Y.indexOf(oe.path),Ie=p("button","wb-mini-btn mono"+(xe>=0?" primary-ghost":""),xe>=0?`Z${xe+1} ✓`:f("mergeAddZ"));Ie.type="button",Ie.title=f("mergeAddZTip"),Ie.setAttribute("aria-pressed",String(xe>=0)),Ie.style.flex="none",Ie.onclick=Te=>{Te.stopPropagation();let Be=Y.indexOf(oe.path);Be>=0?Y.splice(Be,1):Y.length<32&&Y.push(oe.path),Jt(),Qt()};let Le=p("div","",ne,Ie);return Le.style.display="flex",Le.style.alignItems="center",Le.style.gap="4px",Le}))},ua=async()=>{if(W.demo){he.hidden=!0;return}try{let oe=await W.request("atelier/dmm/stations",{signal:e});if(!Ee.open)return;let ne=oe?.stations??[];if(ne.length===0){he.hidden=!0,he.replaceChildren();return}he.hidden=!1;let xe=p("div","");xe.style.display="flex",xe.style.flexWrap="wrap",xe.style.gap="6px",xe.style.maxHeight="112px",xe.style.overflowY="auto";for(let Le of ne){let Te=p("span","wb2-chip mono",Le.files.length>1?`${Le.files.length} files · ${Le.z_levels_hint}Z`:`${Le.z_levels_hint}Z`),Be=p("button","wb-mini-btn",p("strong","",Le.name),Te);Be.type="button",Be.title=`${Le.json_path}
${Le.files.join(`
`)}`,Be.style.display="inline-flex",Be.style.alignItems="center",Be.style.gap="6px",Be.onclick=async()=>{if(!(t.dirty&&!await Ne(f("discard"),{danger:!0,signal:e}))&&!(!Ee.open||e.aborted)){Be.disabled=!0;try{await Qr(Le.files,Le.name,Le.z_names),Ee.close()}catch(qe){$(qe.message||f("error"),!0),Be.disabled=!1}}},xe.append(Be)}let Ie=p("div","wb2-lp-sec-label",f("stationPresetsTitle"));he.replaceChildren(Ie,xe)}catch{he.hidden=!0}},er=async()=>{if(W.demo){H=[],v.replaceChildren(ke(f("noAssets")));return}try{let oe=await W.request("atelier/dmm/list",{query:{q:b.value.trim(),limit:500},wrap:"files",signal:e});if(!Ee.open)return;if(H=oe,!oe.length){v.replaceChildren(ke(f("noMatchingTypes")));return}Qt(),!B&&oe[0]&&(v.querySelector("button.file-choice")?.classList.add("current"),da(oe[0].path))}catch(oe){H=[],v.replaceChildren(ke(oe.message||f("error")))}};b.oninput=()=>{clearTimeout(Z),Z=window.setTimeout(()=>{er()},150)},R.onclick=async()=>{if(B&&!(t.dirty&&!await Ne(f("discard"),{danger:!0,signal:e}))&&!(!Ee.open||e.aborted)){R.disabled=!0;try{await xt(B,Number(I.value)||1),Ee.close()}catch(oe){$(oe.message||f("error"),!0),R.disabled=!1}}},ge.onchange=async()=>{let oe=ge.files?.[0];if(oe)try{let ne=JSON.parse(await oe.text());if(ne.format!=="dmrun-world-doc-v2")throw new Error(f("invalid_draft"));if(t.dirty&&!await Ne(f("discard"),{danger:!0,signal:e})||!Ee.open||e.aborted)return;ne.path&&!W.demo?await xt(ne.path,ne.z||1):wt(Fe.createBlank(ne.width,ne.height,ne.z_levels?.length||1));let xe=t.applyDraftSnapshot(ne);Pe(),$(`${f("resume")} (${xe})`),Ee.close()}catch(ne){$(ne.message||f("invalid_draft"),!0)}},Ee.addEventListener("close",()=>clearTimeout(Z),{once:!0}),ua(),er()}function wo(){let b=hn(64,1,512),v=hn(64,1,512),T=hn(1,1,16),I=te("/turf/open/space"),R=te("/area/space"),B=te("");B.placeholder="maps/custom_station.dmm",I.className=R.className=B.className="mono";let Z=Xe(f("browse"),async()=>{let Y=B.value.trim().split(/[\\/]/).at(-1)||"custom_station.dmm",he=ge=>/\.dmm$/i.test(ge)?ge:`${ge}.dmm`,de=await $n({kind:"save_file",extensions:["dmm"],default_name:he(Y),title:f("newMapTitle")},e);if(de===null){$(f("pickerUnavailable"),!0);return}if(!(de.cancelled||!de.path)){if(de.in_workspace&&de.relative_path)B.value=he(de.relative_path);else if(await Ne(f("switchWorkspaceForSave").replace("{path}",de.path),{signal:e})){if(e.aborted)return;let ge=await ln(he(de.path));await qt(!0),ge.relative_path&&(B.value=he(ge.relative_path)),$(f("workspaceSwitched").replace("{path}",ge.workspace_root))}}}),H=wi(f("newMapTitle"),pa(f("createAndOpen"),[nr(Ke(f("width"),b),Ke(f("height"),v)),Ke(f("zLevelsCount"),T),nr(Ke(f("turfDefault"),I),Ke(f("areaDefault"),R)),!W.demo&&Ke(f("saveToWorkspace"),ti(B,Z))],async()=>{if(t.dirty&&!await Ne(f("discard"),{danger:!0,signal:e})||!H.open||e.aborted)return;let Y=Math.max(1,Math.min(512,Math.floor(b.valueAsNumber||32))),he=Math.max(1,Math.min(512,Math.floor(v.valueAsNumber||32))),de=Math.max(1,Math.min(16,Math.floor(T.valueAsNumber||1))),ge=I.value.trim()||"/turf/open/space",Ge=R.value.trim()||"/area/space",He=ir(B.value);He&&!W.demo?(await W.request("atelier/dmm/create",{method:"POST",body:{path:He,width:Y,height:he,z_levels:de,turf:ge,area:Ge,tgm:!0},signal:e}),await xt(He,1)):(wt(Fe.createBlank(Y,he,de,ge,Ge)),rt()),H.close()}),Xe(f("demoStation"),async()=>{t.dirty&&!await Ne(f("discard"),{danger:!0,signal:e})||!H.open||e.aborted||(wt(Fe.createStarterStation()),rt(),H.close())}));H.classList.add("wb-dialog")}function Kn(b){let v=te("","checkbox");v.checked=d,v.onchange=()=>{d=v.checked};let T=te("","checkbox");T.checked=u,T.onchange=()=>{u=T.checked};let I=null;if(!W.demo&&(!t.path||!t.sha256||t.isMerged)){let B=te(t.suggestedSavePath||`_maps/${Vi(t)}.dmm`);B.className="mono",B.placeholder="_maps/merged_station.dmm";let Z=te("","checkbox"),H=de=>/\.dmm$/i.test(de)?de:`${de}.dmm`,Y=Xe(f("browse"),async()=>{let de=B.value.trim().split(/[\\/]/).at(-1)||`${Vi(t)}.dmm`,ge=await $n({kind:"save_file",extensions:["dmm"],default_name:H(de),title:f("saveMergedWorkspace")},e);if(ge===null){$(f("pickerUnavailable"),!0);return}if(!(ge.cancelled||!ge.path)){if(ge.in_workspace&&ge.relative_path)B.value=H(ge.relative_path);else if(await Ne(f("switchWorkspaceForSave").replace("{path}",ge.path),{signal:e})){if(e.aborted)return;let Ge=await ln(H(ge.path));await qt(!0),Ge.relative_path&&(B.value=H(Ge.relative_path)),$(f("workspaceSwitched").replace("{path}",Ge.workspace_root))}}}),he=Xe(f("saveMergedBtn"),async()=>{let de=ir(B.value);if(!de){$(f("saveMergedPathHint"),!0);return}let ge=H(de);await Jr();let Ge=t.serializeTgm(),He=await W.request("atelier/dmm/save-merged",{method:"POST",body:{path:ge,content:Ge,overwrite:Z.checked},signal:e});if(!e.aborted){t.path=He.path,t.sha256=He.sha256,t.zSources=void 0,t.displayTitle=void 0,t.suggestedSavePath=He.path,t.markSaved(He.sha256);try{sessionStorage.removeItem(Ct)}catch{}pe(),Me.refresh(),N(!0),$(f("saveMergedSuccess").replace("{path}",He.path).replace("{z}",String(He.z_levels.length))),R.close()}},"primary");I=p("div","stack",Ke(f("saveMergedWorkspace"),ti(B,Y)),p("label","check",Z,f("saveMergedOverwrite")),ti(he),p("hr","wb2-hr")),I.style.gap="8px"}let R=wi(f("export"),b?p("div","wb-feedback",b):null,I,p("label","check",v,f("sanitizeOnSave")),p("label","check",T,f("pruneKeysOnSave")),ti(Xe(f("exportDmm"),async()=>{await xo(),R.close()},I?"":"primary"),Xe(f("exportDraft"),()=>{ro(t),R.close()})));R.classList.add("wb-dialog")}function So(){let b=window.__dmrunLiveMapping;if(b?.open){b.open({doc:t,camera:z});return}me.toggleBar()}function rt(){let b=ue.getBoundingClientRect(),v=b.width||640,T=b.height||480;z.x=t.width/2+.5,z.y=t.height/2+.5;let I=Math.min(v*.92/t.width,T*.92/t.height);z.zoom=Math.max(4,Math.min(64,I)),je(),N(!0)}function Jn(b,v,T){let I=ue.getBoundingClientRect(),R=Math.max(4,Math.min(192,z.zoom*b));if(R!==z.zoom){if(v!==void 0&&T!==void 0&&I.width>0&&I.height>0){let B=v-(I.left+I.width/2),Z=T-(I.top+I.height/2),H=z.x+B/z.zoom,Y=z.y-Z/z.zoom;z.zoom=R,z.x=H-B/R,z.y=Y+Z/R}else z.zoom=R;je(),N(!1)}}function _e(b){s=b,Ae.dataset.tool=b,Ui.hidden=b!=="connect",b==="connect"&&Gt(),pe(),N(!1)}function Qn(){if(s==="paste"&&x){x=rs(x,n),N(!1),pe();return}if(w){w=w.map(T=>gr(T,n)),pe(),N(!1);return}let b=Re(m,"dir")??n?.types[m.path]?.dir??2,v={1:4,4:2,2:8,8:1,5:6,6:10,10:9,9:5}[b]??2;m={...ie(m),vars:[...m.vars.filter(T=>T.key!=="dir"),{key:"dir",value:String(v)}]},pe(),N(!1)}function dn(b){if(s==="paste"&&x){x=b==="h"?as(x,n):ss(x,n),N(!1),pe();return}if(w){w=w.map(v=>b==="h"?Mn(v,n):Pn(v,n)),pe(),N(!1);return}m=b==="h"?Mn(m,n):Pn(m,n),pe(),N(!1)}function vi(b,v){return t.contains(b,v)?w?t.setTileStack(b,v,w):t.paintPrefab(b,v,m,o?"replace_same":"add",n,r):!1}function ra(b,v,T){if(t.contains(b,v)){if(T){let I=Oe(t.getStack(b,v));if(!I)return;w=I,$(`${f("stamp")} (${b}, ${v})`)}else{let I=t.pickTopVisible(b,v,r,n);if(!I)return;w=null,m=I,Lt.revealPath(I.path)}s==="erase"||s==="inspect"||s==="pan"||s==="paste"||s==="connect"?_e("brush"):pe(),N(!1)}}function Pe(){cn(),pe(),Me.refresh(),me.notifyDocDirtyChanged(),so(),N(!0)}let j=null,at=new Map,st=null;function aa(b,v){let T=Ze.screenToTile(b,v,z),I=ue.getBoundingClientRect();if(T.x===1&&T.y===1&&I.width>0&&I.height>0&&Math.hypot(z.x-1,z.y-1)>1.5){let R=(b-(I.left+I.width/2))/z.zoom,B=(I.top+I.height/2-v)/z.zoom;return{x:Math.floor(z.x+R+.5),y:Math.floor(z.y+B+.5)}}return T}ue.addEventListener("contextmenu",b=>b.preventDefault(),{signal:e}),ue.addEventListener("wheel",b=>{b.preventDefault();let v=Math.pow(1.0018,-b.deltaY);Jn(v,b.clientX,b.clientY)},{passive:!1,signal:e}),ue.addEventListener("pointerdown",b=>{if(Se(),at.set(b.pointerId,b),at.size===2){j&&((j.kind==="brush"||j.kind==="erase_free")&&t.commitBatch(),j=null);let[I,R]=Array.from(at.values());st={dist:Math.hypot(I.clientX-R.clientX,I.clientY-R.clientY)||1,zoom:z.zoom,midX:(I.clientX+R.clientX)/2,midY:(I.clientY+R.clientY)/2};return}ue.setPointerCapture(b.pointerId);let v=aa(b.clientX,b.clientY);if(y=t.contains(v.x,v.y)?v:null,b.button===1||b.button===2||b.button===0&&(_||s==="pan")){j={pointerId:b.pointerId,kind:"pan",startX:v.x,startY:v.y,lastX:v.x,lastY:v.y,startClientX:b.clientX,startClientY:b.clientY,startCamX:z.x,startCamY:z.y,moved:!1};return}if(b.button!==0)return;if(M||b.altKey){ra(v.x,v.y,b.shiftKey);return}if(P){b.ctrlKey||b.metaKey?j={pointerId:b.pointerId,kind:"erase_rect",startX:v.x,startY:v.y,lastX:v.x,lastY:v.y,startClientX:b.clientX,startClientY:b.clientY,startCamX:z.x,startCamY:z.y,moved:!1}:(t.beginBatch("quick_erase"),t.eraseTopVisible(v.x,v.y,r,n)&&Pe(),j={pointerId:b.pointerId,kind:"erase_free",startX:v.x,startY:v.y,lastX:v.x,lastY:v.y,startClientX:b.clientX,startClientY:b.clientY,startCamX:z.x,startCamY:z.y,moved:!1}),N(!1);return}if(s==="inspect"){t.contains(v.x,v.y)&&(g={x:v.x,y:v.y},C=!0,Me.setTile(g),me.onTileSelected(g),N(!1));return}if(s==="connect"){j={pointerId:b.pointerId,kind:"connect",startX:v.x,startY:v.y,lastX:v.x,lastY:v.y,startClientX:b.clientX,startClientY:b.clientY,startCamX:z.x,startCamY:z.y,moved:!1,connectPoints:t.contains(v.x,v.y)?[{x:v.x,y:v.y}]:[]},N(!1);return}if(s==="paste"){x&&t.contains(v.x,v.y)&&(g={x:v.x,y:v.y},C=!0,Me.setTile(g),me.onTileSelected(g),t.pasteBlock(v.x,v.y,x,h,n)>0&&Pe());return}if(s==="fill"){if(!t.contains(v.x,v.y))return;g={x:v.x,y:v.y},C=!0,Me.setTile(g),me.onTileSelected(g);let I=t.getStack(v.x,v.y);if(!I)return;let R=w?"turf":m.kind,B=R==="area"?I.find(H=>H.kind==="area")?.path:I.find(H=>H.kind==="turf")?.path,Z=os(t,v.x,v.y,H=>H?(R==="area"?H.find(he=>he.kind==="area")?.path:H.find(he=>he.kind==="turf")?.path)===B:!1);if(Z.length>0){t.beginBatch("fill");let H=0;for(let Y of Z)vi(Y.x,Y.y)&&H++;t.commitBatch(),H>0&&Pe()}return}if(s==="select"){j={pointerId:b.pointerId,kind:"select",startX:v.x,startY:v.y,lastX:v.x,lastY:v.y,startClientX:b.clientX,startClientY:b.clientY,startCamX:z.x,startCamY:z.y,moved:!1},k={x:v.x,y:v.y,width:1,height:1},N(!1);return}if(s==="erase"){j={pointerId:b.pointerId,kind:"erase_rect",startX:v.x,startY:v.y,lastX:v.x,lastY:v.y,startClientX:b.clientX,startClientY:b.clientY,startCamX:z.x,startCamY:z.y,moved:!1},N(!1);return}let T=s==="line"||s==="brush"&&b.shiftKey?"line":s==="rect"||s==="brush"&&(b.ctrlKey||b.metaKey)?"rect":s==="rect_outline"?"rect_outline":"brush";T==="brush"&&(t.beginBatch("paint"),t.contains(v.x,v.y)&&(g={x:v.x,y:v.y},C=!0,Me.setTile(g),me.onTileSelected(g)),vi(v.x,v.y)&&Pe()),j={pointerId:b.pointerId,kind:T,startX:v.x,startY:v.y,lastX:v.x,lastY:v.y,startClientX:b.clientX,startClientY:b.clientY,startCamX:z.x,startCamY:z.y,moved:!1},N(!1)},{signal:e}),ue.addEventListener("pointermove",b=>{if(at.has(b.pointerId)&&at.set(b.pointerId,b),st&&at.size===2){let[R,B]=Array.from(at.values()),Z=Math.hypot(R.clientX-B.clientX,R.clientY-B.clientY)||1,H=(R.clientX+B.clientX)/2,Y=(R.clientY+B.clientY)/2,he=Math.max(4,Math.min(192,st.zoom*(Z/st.dist))),de=H-st.midX,ge=Y-st.midY;z.zoom=he,z.x-=de/z.zoom,z.y+=ge/z.zoom,st.midX=H,st.midY=Y,je(),N(!1);return}let v=aa(b.clientX,b.clientY),T=t.contains(v.x,v.y)?v:null,I=y?.x!==T?.x||y?.y!==T?.y;if(y=T,!j||j.pointerId!==b.pointerId){I&&(je(),N(!1));return}if(Math.hypot(b.clientX-j.startClientX,b.clientY-j.startClientY)>4&&(j.moved=!0),j.kind==="pan"){z.x=j.startCamX-(b.clientX-j.startClientX)/z.zoom,z.y=j.startCamY+(b.clientY-j.startClientY)/z.zoom,N(!1);return}if(!(v.x===j.lastX&&v.y===j.lastY)){if(j.kind==="brush"){let R=Ai(j.lastX,j.lastY,v.x,v.y),B=!1;for(let Z of R)vi(Z.x,Z.y)&&(B=!0);j.lastX=v.x,j.lastY=v.y,B?Pe():N(!1);return}if(j.kind==="erase_free"){let R=Ai(j.lastX,j.lastY,v.x,v.y),B=!1;for(let Z of R)t.eraseTopVisible(Z.x,Z.y,r,n)&&(B=!0);j.lastX=v.x,j.lastY=v.y,B?Pe():N(!1);return}if(j.lastX=v.x,j.lastY=v.y,j.kind==="connect"){if(j.connectHorizFirst===void 0&&(v.x!==j.startX||v.y!==j.startY)&&(j.connectHorizFirst=Math.abs(v.x-j.startX)>=Math.abs(v.y-j.startY)),b.shiftKey)j.connectPoints=Ir(j.startX,j.startY,v.x,v.y,j.connectHorizFirst).filter(R=>t.contains(R.x,R.y));else{let R=j.connectPoints?.length?j.connectPoints:[{x:j.startX,y:j.startY}];j.connectPoints=Zs(R,v.x,v.y).filter(B=>t.contains(B.x,B.y))}je(),N(!1);return}if(j.kind==="select"){let R=Math.max(1,Math.min(j.startX,j.lastX)),B=Math.min(t.width,Math.max(j.startX,j.lastX)),Z=Math.max(1,Math.min(j.startY,j.lastY)),H=Math.min(t.height,Math.max(j.startY,j.lastY));k={x:R,y:Z,width:B-R+1,height:H-Z+1}}je(),N(!1)}},{signal:e});let sa=(b,v)=>{if(at.delete(b.pointerId),at.size<2&&(st=null),!j||j.pointerId!==b.pointerId)return;let T=j;if(j=null,v){(T.kind==="brush"||T.kind==="erase_free")&&(t.commitBatch(),pe()),N(!1);return}if(T.kind==="pan"){b.button===2&&!T.moved&&s==="paste"&&_e("brush");return}if(T.kind==="brush"||T.kind==="erase_free"){t.commitBatch(),pe(),N(!0);return}if(T.kind==="line"){let I=Ai(T.startX,T.startY,T.lastX,T.lastY);t.beginBatch("line");let R=0;for(let B of I)vi(B.x,B.y)&&R++;t.commitBatch(),t.contains(T.lastX,T.lastY)&&(g={x:T.lastX,y:T.lastY},C=!0,Me.setTile(g),me.onTileSelected(g)),R>0?Pe():N(!1);return}if(T.kind==="connect"){let I=T.connectPoints?.length?T.connectPoints:[{x:T.startX,y:T.startY}],R=J();Ks(t,I,R,n)>0?(g={x:I[I.length-1].x,y:I[I.length-1].y},C=!0,Me.setTile(g),me.onTileSelected(g),Pe()):N(!1);return}if(T.kind==="rect"||T.kind==="rect_outline"){let I=Tn(T.startX,T.startY,T.lastX,T.lastY,T.kind==="rect");t.beginBatch(T.kind);let R=0;for(let B of I)vi(B.x,B.y)&&R++;t.commitBatch(),t.contains(T.lastX,T.lastY)&&(g={x:T.lastX,y:T.lastY},C=!0,Me.setTile(g),me.onTileSelected(g)),R>0?Pe():N(!1);return}if(T.kind==="erase_rect"){let I=t.eraseRect(T.startX,T.startY,T.lastX,T.lastY,r,n);t.contains(T.lastX,T.lastY)&&(g={x:T.lastX,y:T.lastY},C=!0,Me.setTile(g),me.onTileSelected(g)),I>0?Pe():N(!1);return}if(T.kind==="select"&&k){let I=k.x,R=k.y,B=k.x+k.width-1,Z=k.y+k.height-1;x=t.copyRegion(I,R,B,Z),g={x:I,y:R},C=!0,Me.setTile(g),me.onTileSelected(g),pe(),E==="prefabs"&&Yt(),$(f("clipboardReady").replace("{w}",String(x.width)).replace("{h}",String(x.height))),N(!1)}};ue.addEventListener("pointerup",b=>sa(b,!1),{signal:e}),ue.addEventListener("pointercancel",b=>sa(b,!0),{signal:e}),ue.addEventListener("pointerleave",()=>{j||(y=null,je(),N(!1))},{signal:e}),window.addEventListener("keydown",b=>{let v=b.ctrlKey||b.metaKey;if(v&&b.key.toLowerCase()==="s"){b.preventDefault(),ia();return}if(v&&b.key.toLowerCase()==="f"){b.preventDefault(),_t.open(m.path);return}if(v&&b.key.toLowerCase()==="o"){b.preventDefault(),na();return}if(!ad(b.target)){if(b.key==="Alt"){M||(M=!0,Kt(),N(!1));return}if(b.code==="Space"){b.preventDefault(),_||(_=!0,Ae.classList.add("wb2-panning"));return}if(!v&&b.key.toLowerCase()==="x"&&!b.repeat){P=!0,Kt(),N(!1);return}if(v){let T=b.key.toLowerCase();if(T==="z"&&!b.shiftKey)b.preventDefault(),t.undo()&&Pe();else if(T==="y"||T==="z"&&b.shiftKey)b.preventDefault(),t.redo()&&Pe();else if(T==="c")b.preventDefault(),k?(x=t.copyRegion(k.x,k.y,k.x+k.width-1,k.y+k.height-1),$(f("clipboardReady").replace("{w}",String(x.width)).replace("{h}",String(x.height))),pe()):g&&(x=t.copyRegion(g.x,g.y,g.x,g.y),pe());else if(T==="x"){if(b.preventDefault(),k){let I=k.x,R=k.y,B=I+k.width-1,Z=R+k.height-1;x=t.copyRegion(I,R,B,Z),t.eraseRect(I,R,B,Z,r,n),Pe()}}else T==="v"&&x&&(b.preventDefault(),_e("paste"));return}if(b.key>="1"&&b.key<="9"){b.preventDefault(),mt.selectSlot(Number(b.key)-1);return}if(b.key==="["){b.preventDefault(),mt.stepPage(-1);return}if(b.key==="]"){b.preventDefault(),mt.stepPage(1);return}switch(b.key.toLowerCase()){case"b":_e("brush");break;case"l":_e("line");break;case"c":_e("connect");break;case"r":s==="paste"||b.shiftKey?Qn():_e("rect");break;case"f":_e("fill");break;case"e":_e("erase");break;case"s":_e("select");break;case"v":x&&_e("paste");break;case"i":_e("inspect");break;case"p":{let T=y??g;T&&ra(T.x,T.y,b.shiftKey);break}case"q":Qn();break;case"h":dn("h");break;case"j":dn("v");break;case"g":c=!c,pe(),N(!1);break;case"0":rt();break;case"delete":case"backspace":k&&(b.preventDefault(),t.eraseRect(k.x,k.y,k.x+k.width-1,k.y+k.height-1,r,n)>0&&Pe());break;case"escape":j?((j.kind==="brush"||j.kind==="erase_free")&&t.commitBatch(),j=null):_t.isOpen?_t.close():$e.hidden?s==="paste"?_e("brush"):k?k=null:Ae.classList.contains("wb-focus")&&It.click():($e.hidden=!0,yt.setAttribute("aria-pressed","false")),N(!1);break}}},{signal:e}),window.addEventListener("keyup",b=>{b.key==="Alt"?(M=!1,Kt(),N(!1)):b.code==="Space"?(_=!1,Ae.classList.remove("wb2-panning")):b.key.toLowerCase()==="x"&&(P=!1,Kt(),N(!1))},{signal:e}),window.addEventListener("blur",()=>{M=!1,P=!1,_=!1,Ae.classList.remove("wb2-panning"),Kt(),N(!1)},{signal:e});function ko(){if(!y&&!j)return{hover:null,ghost:null};if(M&&y)return{hover:{x:y.x,y:y.y,color:"pick"},ghost:{points:[y],valid:!0,mode:"pick"}};if(j){if(j.kind==="line"){let b=Ai(j.startX,j.startY,j.lastX,j.lastY);return{hover:y?{x:y.x,y:y.y,color:"hover"}:null,ghost:{points:b,valid:!0,mode:"line",prefabs:w??[m]}}}if(j.kind==="connect"){let b=j.connectPoints?.length?j.connectPoints:[{x:j.startX,y:j.startY}],v=J(),T=zr(b,v,n),I=T.length?[T[Math.floor(T.length/2)]]:void 0;return{hover:y?{x:y.x,y:y.y,color:"hover"}:null,ghost:{points:b,valid:!0,mode:"line",prefabs:I}}}if(j.kind==="rect"||j.kind==="rect_outline"){let b=Tn(j.startX,j.startY,j.lastX,j.lastY,j.kind==="rect");return{hover:y?{x:y.x,y:y.y,color:"hover"}:null,ghost:{points:b,valid:!0,mode:"rect",prefabs:w??[m]}}}if(j.kind==="erase_rect"){let b=Tn(j.startX,j.startY,j.lastX,j.lastY,!0);return{hover:y?{x:y.x,y:y.y,color:"delete"}:null,ghost:{points:b,valid:!0,mode:"erase"}}}if(j.kind==="select")return{hover:y?{x:y.x,y:y.y,color:"select"}:null,ghost:null}}if(!y)return{hover:null,ghost:null};if(P||s==="erase")return{hover:{x:y.x,y:y.y,color:"delete"},ghost:{points:[y],valid:!0,mode:"erase"}};if(s==="paste"&&x)return{hover:{x:y.x,y:y.y,color:"hover"},ghost:{points:[y],valid:!0,mode:"paste",block:{width:x.width,height:x.height,tiles:x.tiles}}};if(s==="connect"){let b=J(),v=zr([y],b,n);return{hover:{x:y.x,y:y.y,color:"hover"},ghost:{points:[y],valid:!0,mode:"place",prefabs:v.length?[v[0]]:void 0}}}return s==="brush"||s==="line"||s==="rect"||s==="rect_outline"?{hover:{x:y.x,y:y.y,color:"hover"},ghost:{points:[y],valid:!0,mode:"place",prefabs:w??[m]}}:{hover:{x:y.x,y:y.y,color:s==="inspect"?"select":"hover"},ghost:null}}function Mo(){let b=document.documentElement.dataset.theme==="light",{hover:v,ghost:T}=ko(),I=k??(g?{x:g.x,y:g.y,width:1,height:1}:null),R=Ze.render(t,{camera:z,filter:r,grid:c,lightTheme:b,multiZPreview:l&&t.zLevels.length>1,selection:I,hover:v,ghost:T});R&&!A&&Ze.renderMinimap(Ue,t,z,R.cssW,R.cssH),je()}function Kt(){M?(it.hidden=!1,it.className="wb2-mod-pill is-pick",it.textContent=`ALT · ${f("eyedropper")}`,Ae.dataset.mod="pick"):P?(it.hidden=!1,it.className="wb2-mod-pill is-erase",it.textContent=`X · ${f("quickErase")}`,Ae.dataset.mod="erase"):(it.hidden=!0,delete Ae.dataset.mod)}function St(b,v){b.textContent!==v&&(b.textContent=v)}function je(){let b=y??g;St(Xr,b?`X ${b.x}  Y ${b.y}  Z ${t.z}`:`${t.width}×${t.height} Z${t.z}`),St(nn,`${Math.round(z.zoom/32*100)}%`),St(fi,Ze.backend.toUpperCase());let v=Ze.backend==="webgl2"?f("backendWebgl2Tip"):f("backendCanvas2dTip");if(fi.title!==v&&(fi.title=v),s==="connect"){let R=J(),B=R.kind==="pipe"?` · L${R.pipingLayer}`:"";St(rn,`CONNECT(${R.kind.toUpperCase()}) · ${R.basePath}${B}`)}else if(w)St(rn,`${f("stamp")} (${w.length} atoms)`);else{let R=Re(m,"dir")??n?.types[m.path]?.dir??2,B=nd[R]??"";St(rn,`${m.path}${B?` ${B}`:""} · ${o?"SMART":"ADD"}`)}let T=t.totalChangedTiles;St(Xn,T>0?`${T} Δ`:f("editedBadge")+": 0"),Xn.classList.toggle("has-edits",T>0);let I=et.getStats();St(Yr,`${I.sheetsLoaded} DMI · ${I.spritesCached} spr${I.pending?` · ${I.pending}…`:""}`)}function pe(){let b=t.dirty;document.documentElement.dataset.worldDirty=Ae.dataset.dirty=String(b);let v=t.displayTitle?t.displayTitle:t.path?t.path.split(/[\\/]/).at(-1):f("untitled");Hn.textContent=v,Hn.title=t.path??t.displayTitle??f("untitled"),Hr.textContent=`${t.width}×${t.height}`;let T=t.zLevels.map(R=>`${R}:${t.zNames?.get(R)??""}`),I=Array.from(tt.options).map(R=>`${R.value}:${R.dataset.zname??""}`);T.join(",")!==I.join(",")&&tt.replaceChildren(...t.zLevels.map(R=>{let B=t.zNames?.get(R),Z=new Option(B?`Z${R} · ${B}`:`Z${R}`,String(R));return B&&(Z.dataset.zname=B),Z})),tt.value=String(t.z),gt.hidden=t.zLevels.length<=1,gt.setAttribute("aria-pressed",String(l)),Ft.disabled=!t.canUndo,Zt.disabled=!t.canRedo;for(let[R,B]of Nr)B.setAttribute("aria-pressed",String(R===s)),R==="paste"&&(B.disabled=!x);di.setAttribute("aria-pressed",String(o)),ui.setAttribute("aria-pressed",String(c)),Wi.setAttribute("aria-pressed",String(r.areaTint)),Ut.hidden=!x,Ut.textContent=h==="replace"?f("pasteModeReplace"):f("pasteModeOverlay"),vt.classList.toggle("is-dirty",b),At.setAttribute("aria-pressed",String(me.isOpen||me.isActive)),At.classList.toggle("is-live-ready",me.isReady),At.classList.toggle("is-live-booting",me.currentPhase==="booting"),Fn.hidden=!me.isReady,Kt(),je()}let oa=new ResizeObserver(()=>N(!0));oa.observe(ue),window.addEventListener("resize",()=>N(!0),{signal:e}),ue.addEventListener("webglcontextrestored",()=>N(!0),{signal:e});let la=new MutationObserver(()=>N(!1));if(la.observe(document.documentElement,{attributes:!0,attributeFilter:["data-theme"]}),e.addEventListener("abort",()=>{clearTimeout(be),cancelAnimationFrame(Q),oa.disconnect(),la.disconnect(),Ze.dispose(),et.dispose()},{once:!0}),Rt(),g={x:Math.ceil(t.width/2),y:Math.ceil(t.height/2)},C=!1,Me.setTile(g),me.onTileSelected(g),pe(),!i&&!t.dirty)try{let b=sessionStorage.getItem(Ct);if(b){let v=JSON.parse(b);v.format==="dmrun-world-doc-v2"&&v.edits?.length>0?rr(async()=>{if(await Ne(f("draftRecovered"),{signal:e})){if(e.aborted)return;if(v.path&&!W.demo){if(await xt(v.path,v.z||1),e.aborted)return;t.applyDraftSnapshot(v),Pe()}else wt(Fe.createBlank(v.width,v.height,v.z_levels?.length||1)),t.applyDraftSnapshot(v),Pe()}else e.aborted||sessionStorage.removeItem(Ct)}):sessionStorage.removeItem(Ct)}}catch{}qt(!1),i&&!W.demo?rr(()=>xt(i.path,i.z,{centerX:i.x+i.width/2,centerY:i.y+i.height/2,zoom:32})):requestAnimationFrame(()=>rt())}function no(a,e,i,t,n,r){let s=0,o=0,c=null,l=!1;a.addEventListener("pointerdown",u=>{if(u.button!==0||(c=a.closest(".wb2"),!c))return;l=!0,s=u.clientX;let h=n===1?a.previousElementSibling:a.nextElementSibling;o=h?h.getBoundingClientRect().width:260,a.setPointerCapture(u.pointerId),a.classList.add("is-dragging")},{signal:r}),a.addEventListener("pointermove",u=>{if(!l||!c)return;let h=(u.clientX-s)*n,m=Math.max(i,Math.min(t,Math.round(o+h)));c.style.setProperty(e,`${m}px`)},{signal:r});let d=()=>{l=!1,a.classList.remove("is-dragging")};a.addEventListener("pointerup",d,{signal:r}),a.addEventListener("pointercancel",d,{signal:r})}ei.mount=ao;typeof window<"u"&&(window.__dmrunWorld={mount:ao});})();
//! Built-in procedural 32x32 pixel-art sprite library for DMRun World Studio 2.0.
//! Provides original, zero-dependency, lazy-initialized SS13-style pixel art
//! whenever no workspace `.dme`/`.dmi` asset is loaded (or a sheet fails to load).
