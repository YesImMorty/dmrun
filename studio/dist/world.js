"use strict";(()=>{var rn=document.currentScript,{action:Xe,api:W,area:Oc,badge:$c,blankState:Hc,btn:Nc,buildAtelierImageUrl:Wc,copy:Fc,demoImage:Zc,el:u,field:Qe,form:Jr,grid:Un,imports:Uc,input:ee,modal:an,mono:et,muted:Se,numeric:sn,panel:Gc,poll:Xc,row:Kt,run:Gn,scoped:qc,segment:Yc,select:Jt,stack:Kc,t:Qr,toast:O,toggle:Jc}=rn.services;var ea=[2,1,4,8],Xn=[2,1,4,8,6,10,5,9];function ta(a,e,i,t){return a+t*e+i}function ia(a,e,i,t){return{x:a%e*i,y:Math.floor(a/e)*t,width:i,height:t}}var so="__builtin__/",Fe="__builtin__/turfs",be="__builtin__/objs",At="__builtin__/pipes",mi="__builtin__/mobs";var na={black:"#1a1e24",white:"#e8eef5",red:"#e05252",crimson:"#dc2646",green:"#3dd67a",lime:"#5ce668",blue:"#4a9eff",cyan:"#4cc9f0",aqua:"#4cc9f0",yellow:"#f2c94c",gold:"#f2c94c",orange:"#f2943c",amber:"#e6a832",purple:"#a66cff",violet:"#a66cff",pink:"#f279b8",magenta:"#e65cd0",teal:"#2ca6a4",gray:"#8a96a6",grey:"#8a96a6",silver:"#b8c4d2",brown:"#9e6d47"},ra={NORTH:1,SOUTH:2,EAST:4,WEST:8,NORTHEAST:5,SOUTHEAST:6,NORTHWEST:9,SOUTHWEST:10},oo=new Set([1,2,4,5,6,8,9,10]),da=["space","floor_iron","floor_dark","floor_white","floor_plating","floor_engine","floor_hazard","floor_catwalk",...Array.from({length:16},(a,e)=>`wall-${e}`),...Array.from({length:16},(a,e)=>`rwall-${e}`)],ua=["grille","window","window_reinforced","window_spawner","lattice","catwalk","airlock","airlock_command","airlock_engineering","airlock_medical","airlock_security","airlock_external","airlock_glass","airlock_command_glass","airlock_engineering_glass","airlock_medical_glass","airlock_security_glass","airlock_external_glass","firedoor","computer","computer_comms","computer_crew","computer_sec","computer_eng","chair","chair_office",...Array.from({length:16},(a,e)=>`table-${e}`),"light","closet","closet_command","closet_engineering","closet_medical","closet_security","crate","apc","airalarm","firealarm","vending","bed","smes","power_terminal","vent_pump","vent_scrubber","disposal_bin","decal_hazard","decal_blue","decal_teal","decal_red","decal_amber","landmark","landmark_start","spawner"],pa=["human","human_command","human_medical","human_eng","human_sec"],lo=new Set(da),co=new Set(ua),uo=new Set(pa),Qt=new Map;function ct(a){return typeof a=="string"&&a.startsWith(so)}function ha(a,e){return ct(a)?a===Fe?lo.has(e)||e.startsWith("space:"):a===be?co.has(e):a===At?e.startsWith("cable:")||e.startsWith("pipe:")||e.startsWith("disposal:"):a===mi?uo.has(e):!1:!1}function fa(a){if(a===Fe)return[...da];if(a===be)return[...ua];if(a===mi)return[...pa];if(a===At)return["cable:4-8:#f2c94c","pipe:supply:smart:4","pipe:scrubbers:smart:2","disposal:segment"]}function ba(a){let e=(a||"").toLowerCase();if(e){if(e==="/turf/closed/wall"||e.startsWith("/turf/closed/wall/")||/^\/turf\/.*\/wall(\/|$)/.test(e)){let t=e.includes("r_wall")||e.includes("reinforced")||e.includes("plastitanium")||e.includes("titanium")||e.includes("vault")?"rwall":"wall";return{kind:"turf",smoothing_flags:1,base_icon_state:t,icon_state:`${t}-0`,smoothing_groups:["builtin_wall"],can_smooth_with:["builtin_wall","builtin_wall_neighbor"]}}if(/^\/obj\/machinery\/door\/(airlock|firedoor)(\/|$)/.test(e)||/^\/obj\/structure\/window\/(reinforced\/)?fulltile(\/|$)/.test(e)||/^\/obj\/effect\/spawner\/structure\/window(\/|$)/.test(e))return{kind:"obj",smoothing_groups:["builtin_wall_neighbor"]};if(/^\/obj\/structure\/table(\/|$)/.test(e))return{kind:"obj",smoothing_flags:1,base_icon_state:"table",icon_state:"table-0",smoothing_groups:["builtin_table"],can_smooth_with:["builtin_table"]}}}function ma(a){if(!a)return null;let e=a.trim();return!e||e==="null"?null:e.length>=2&&(e.startsWith('"')&&e.endsWith('"')||e.startsWith("'")&&e.endsWith("'"))?e.slice(1,-1).replace(/\\(["'\\])/g,"$1"):e}function lt(a){if(!a)return;let e=a.trim();if(!e||e==="null")return;let i=Number(e);return Number.isFinite(i)?i:void 0}function po(a){if(!a)return;let e=a.trim(),i=e.toUpperCase();if(i in ra)return ra[i];let t=Number(e);return Number.isInteger(t)&&oo.has(t)?t:void 0}function ga(a){return a<0?0:a>1?1:a}function ho(a){return a<0?0:a>255?255:Math.round(a)}function gi(a){if(!a)return null;let e=ma(a);if(!e)return null;let i=e.trim().toLowerCase();if(!i||i==="null"||i==="none")return null;if(i in na)return gi(na[i]);if(i.startsWith("#")){let t=i.slice(1);if(t.length===3&&/^[0-9a-f]{3}$/.test(t))return[parseInt(t[0],16)*17,parseInt(t[1],16)*17,parseInt(t[2],16)*17];if((t.length===6||t.length===8)&&/^[0-9a-f]+$/.test(t))return[parseInt(t.slice(0,2),16),parseInt(t.slice(2,4),16),parseInt(t.slice(4,6),16)]}return null}function Yn(a,e,i){let t=n=>ho(n).toString(16).padStart(2,"0");return`#${t(a)}${t(e)}${t(i)}`}function aa(a,e){let i=gi(a);return i?Yn(i[0],i[1],i[2]):e}function va(a,e){let i=gi(a)??[180,180,180];return Yn(i[0]*e,i[1]*e,i[2]*e)}function ya(a,e){let i=gi(a)??[180,180,180];return Yn(i[0]+(255-i[0])*e,i[1]+(255-i[1])*e,i[2]+(255-i[2])*e)}function fo(a,e){let i=e!==void 0&&Number.isFinite(e)?ga(e/255):1,t=gi(a);return t?[t[0]/255,t[1]/255,t[2]/255,i]:[1,1,1,i]}function on(a){if(/\/directional\/north(\/|$)/.test(a))return 1;if(/\/directional\/south(\/|$)/.test(a))return 2;if(/\/directional\/east(\/|$)/.test(a))return 4;if(/\/directional\/west(\/|$)/.test(a))return 8}function qe(a){return a===1||a===2||a===4||a===8?a:a&2?2:a&1?1:a&4?4:a&8?8:2}function wa(a){let e=(a.path||"").trim();if(!e)return;let i=e.toLowerCase();if(a.kind==="area"||i==="/area"||i.startsWith("/area/"))return;let t=null,n,r,s,o,c,l=0,d=0,h=0,p=0,b=0,v;if(a.vars&&a.vars.length>0)for(let y=0;y<a.vars.length;y++){let{key:T,value:k}=a.vars[y];switch(T){case"icon_state":t=ma(k);break;case"dir":{let M=po(k);M!==void 0&&(n=M);break}case"color":r=k.trim()==="null"?null:k;break;case"alpha":{let M=lt(k);M!==void 0&&(s=M);break}case"layer":{let M=lt(k);M!==void 0&&(o=M);break}case"plane":{let M=lt(k);M!==void 0&&(c=M);break}case"pixel_x":{let M=lt(k);M!==void 0&&(l=M);break}case"pixel_y":{let M=lt(k);M!==void 0&&(d=M);break}case"pixel_w":{let M=lt(k);M!==void 0&&(h=M);break}case"pixel_z":{let M=lt(k);M!==void 0&&(p=M);break}case"invisibility":{let M=lt(k);M!==void 0&&(b=M);break}case"piping_layer":{let M=lt(k);M!==void 0&&Number.isInteger(M)&&M>=1&&M<=5&&(v=M);break}default:break}}let w=s!==void 0&&Number.isFinite(s)?ga(s/255):1,x=(y,T,k,M,P=!1)=>({icon:y,state:T,dir:M??n??on(i)??2,color:P?[1,1,1,w]:fo(r,s),layer:o??k,plane:c??0,pixelX:l+h,pixelY:d+p,invisibility:b,gagsConfig:null,gagsColors:null});if(a.kind==="turf"||i==="/turf"||i.startsWith("/turf/")){if(i.includes("space")||i.includes("openspace")||i.includes("open_space")){let y=t&&t.trim()?`space:${t.trim()}`:"space";return x(Fe,y,2,2)}if(i.includes("/closed/")||i.includes("wall")){let y=i.includes("r_wall")||i.includes("reinforced")||i.includes("plastitanium")||i.includes("titanium")||i.includes("vault");return x(Fe,y?"rwall-0":"wall-0",2,2)}return i.includes("plating")?x(Fe,"floor_plating",2,2):i.includes("catwalk")?x(Fe,"floor_catwalk",2,2):i.includes("hazard")?x(Fe,"floor_hazard",2,2):i.includes("engine")?x(Fe,"floor_engine",2,2):i.includes("white")||i.includes("medical")||i.includes("sterile")||i.includes("freezer")?x(Fe,"floor_white",2,2):i.includes("dark")||i.includes("blue")||i.includes("command")||i.includes("bridge")?x(Fe,"floor_dark",2,2):x(Fe,"floor_iron",2,2)}if(a.kind==="mob"||i==="/mob"||i.startsWith("/mob/")){let y="human";return i.includes("captain")||i.includes("command")||i.includes("hop")?y="human_command":i.includes("medical")||i.includes("doctor")||i.includes("cmo")?y="human_medical":i.includes("engineer")||i.includes("atmos")||i.includes("ce")?y="human_eng":(i.includes("security")||i.includes("officer")||i.includes("warden"))&&(y="human_sec"),x(mi,y,4)}if(i.includes("/effect/spawner/structure/window"))return x(be,"window_spawner",3.2,2);if(i.includes("/effect/turf_decal")||i.includes("/effect/decal")){let y="decal_hazard";return i.includes("blue")||i.includes("command")?y="decal_blue":i.includes("green")||i.includes("teal")||i.includes("medical")?y="decal_teal":i.includes("red")||i.includes("sec")?y="decal_red":(i.includes("yellow")||i.includes("amber")||i.includes("delivery"))&&(y="decal_amber"),x(be,y,2.04)}if(i.includes("/effect/landmark")){let y=i.includes("start")||i.includes("latejoin")||i.includes("spawn");return x(be,y?"landmark_start":"landmark",10,2)}if(i.includes("/effect/spawner")||i.includes("/effect/mapping_helpers")||i.includes("/effect/abstract"))return x(be,"spawner",10,2);if(/\/(cable|wire|wiring)(\/|$)/.test(i)){let y=t&&/^[0-9]+(?:-[0-9]+)*$/.test(t.trim())?t.trim():"4-8",T="#f2c94c";i.includes("/red")?T="#e05252":i.includes("/blue")?T="#4a9eff":i.includes("/green")?T="#3dd67a":i.includes("/orange")?T="#f2943c":i.includes("/cyan")?T="#4cc9f0":i.includes("/white")?T="#dce6f2":i.includes("/pink")&&(T="#f279b8");let k=aa(r,T);return x(At,`cable:${y}:${k}`,2.44,2,!0)}if(/\/(disposalpipe|disposal_pipe|disposal_pipes|disposals?\/pipe)/.test(i)){let y="segment";return i.includes("junction")?y="junction":i.includes("trunk")&&(y="trunk"),x(At,`disposal:${y}`,2.35)}if(i.includes("vent_pump"))return x(be,"vent_pump",2.46);if(i.includes("vent_scrubber"))return x(be,"vent_scrubber",2.46);if(/\/(atmospherics\/pipe|atmospherics\/components|pipes?)(\/|$)/.test(i)){let y=/(?:\/layer_?|[_-]l)([1-5])(?=\/|$)/i.exec(i),T=v??(y?Number(y[1]):i.includes("supply")?4:i.includes("scrub")?2:3),k="general";i.includes("supply")?k="supply":i.includes("scrub")?k="scrubbers":i.includes("fuel")||i.includes("orange")?k="orange":i.includes("yellow")?k="yellow":i.includes("cyan")?k="cyan":i.includes("blue")?k="blue":i.includes("red")?k="red":i.includes("green")?k="green":(i.includes("violet")||i.includes("purple"))&&(k="purple"),r&&(k=aa(r,"#74b88a"));let M="smart";return i.includes("/smart/")||(i.includes("manifold4w")?M="manifold4w":i.includes("manifold")?M="manifold":M="simple"),x(At,`pipe:${k}:${M}:${T}`,2.4+T*.004,n??2,!!r)}if(i.includes("firedoor")||i.includes("firelock"))return x(be,"firedoor",3.12);if(i.includes("airlock")||i.includes("/door")){let y=i.includes("glass"),T="airlock";return i.includes("external")||i.includes("highsecurity")||i.includes("vault")?T="airlock_external":i.includes("command")||i.includes("bridge")?T="airlock_command":i.includes("engineering")||i.includes("atmos")?T="airlock_engineering":i.includes("medical")||i.includes("virology")||i.includes("medbay")?T="airlock_medical":(i.includes("security")||i.includes("brig"))&&(T="airlock_security"),y&&(T+="_glass"),x(be,T,3.1)}if(i.includes("grille"))return x(be,"grille",2.9,2);if(i.includes("window")){let y=i.includes("reinforced")||i.includes("plastitanium")||i.includes("fulltile");return x(be,y?"window_reinforced":"window",3.2,2)}if(i.includes("lattice/catwalk"))return x(be,"catwalk",2.2,2);if(i.includes("lattice"))return x(be,"lattice",2.2,2);if(i.includes("computer")||i.includes("console")){let y="computer";return i.includes("communications")||i.includes("comms")?y="computer_comms":i.includes("crew")||i.includes("med_data")||i.includes("medical")?y="computer_crew":i.includes("security")||i.includes("sec_data")||i.includes("brig")?y="computer_sec":(i.includes("power")||i.includes("atmos")||i.includes("engine")||i.includes("solar"))&&(y="computer_eng"),x(be,y,3.05)}if(i.includes("chair")||i.includes("stool")){let y=i.includes("office")||i.includes("comfy")||i.includes("captain");return x(be,y?"chair_office":"chair",3.02)}if(i.includes("/table"))return x(be,"table-0",3,2);if(/\/machinery\/light(\/|$)/.test(i)||i.endsWith("/light"))return x(be,"light",3.3);if(i.includes("/closet/crate")||i.includes("/crate"))return x(be,"crate",3.04,2);if(i.includes("/closet")||i.includes("/locker")){let y="closet";return i.includes("command")||i.includes("captain")?y="closet_command":i.includes("engineering")||i.includes("atmos")?y="closet_engineering":i.includes("medical")||i.includes("medbay")||i.includes("doctor")?y="closet_medical":(i.includes("security")||i.includes("warden")||i.includes("hos"))&&(y="closet_security"),x(be,y,3.06,2)}if(i.includes("/power/apc")||i.endsWith("/apc"))return x(be,"apc",3.3,n??on(i)??1);if(i.includes("/power/smes")||i.endsWith("/smes"))return x(be,"smes",3.06,2);if(i.includes("/power/terminal"))return x(be,"power_terminal",2.45);if(i.includes("airalarm"))return x(be,"airalarm",3.3,n??on(i)??1);if(i.includes("firealarm"))return x(be,"firealarm",3.3,n??on(i)??1);if(i.includes("vending"))return x(be,"vending",3.06,2);if(i.includes("/bed"))return x(be,"bed",3.01,2);if(i.includes("/machinery/disposal"))return x(be,"disposal_bin",3.05,2)}function ue(a,e=1){let i=(o,c,l,d,h)=>{if(l<=0||d<=0)return;a.fillStyle=h;let p=Math.round(o),b=Math.round(c),v=Math.round(l),w=Math.round(d);e===1?a.fillRect(p,b,v,w):e===4?a.fillRect(32-b-w,p,w,v):e===2?a.fillRect(32-p-v,32-b-w,v,w):a.fillRect(b,32-p-v,w,v)},t=(o,c,l)=>i(o,c,1,1,l),n=(o,c,l,d)=>i(o,c,l,1,d),r=(o,c,l,d)=>i(o,c,1,l,d);return{px:t,rect:i,hline:n,vline:r,box:(o,c,l,d,h)=>{n(o,c,l,h),n(o,c+d-1,l,h),r(o,c,d,h),r(o+l-1,c,d,h)}}}function bo(a){let e=2166136261;for(let i=0;i<a.length;i++)e=Math.imul(e^a.charCodeAt(i),16777619);return e>>>0}function mo(a){let e=a>>>0;return()=>{e=e+1831565813>>>0;let i=Math.imul(e^e>>>15,1|e);return i=i+Math.imul(i^i>>>7,61|i)^i,((i^i>>>14)>>>0)/4294967296}}function go(a,e){let i=ue(a);i.rect(0,0,32,32,"#080d18");let t=mo(bo(e||"space")^2654435769);for(let s=0;s<14;s++){let o=Math.floor(t()*32),c=Math.floor(t()*32);i.px(o,c,s%2===0?"#0d1526":"#101b30")}let n=["#e8f2ff","#9fe3ff","#ffd694","#b8ccf2","#6ec5eb"],r=7;for(let s=0;s<r;s++){let o=2+Math.floor(t()*28),c=2+Math.floor(t()*28),l=n[Math.floor(t()*n.length)];if(i.px(o,c,l),s===0){let d="rgba(180, 224, 255, 0.38)";i.px(o-1,c,d),i.px(o+1,c,d),i.px(o,c-1,d),i.px(o,c+1,d),i.px(o,c,"#ffffff")}}}function vo(a){let e=ue(a);e.rect(0,0,32,32,"#5b6470");for(let i=0;i<2;i++)for(let t=0;t<2;t++){let n=t*16,r=i*16,s=(t+i)%2===0?"#616b78":"#5c6673";e.rect(n+1,r+1,15,15,s),e.hline(n+1,r+1,14,"#727e8e"),e.vline(n+1,r+1,14,"#6c7787"),e.hline(n+2,r+15,14,"#4f5865"),e.vline(n+15,r+2,14,"#4f5865"),e.hline(n+4,r+5,6,"#677280"),e.hline(n+7,r+10,5,"#677280"),e.hline(n,r,16,"#3b434f"),e.vline(n,r,16,"#3b434f"),e.px(n+3,r+3,"#464f5c"),e.px(n+13,r+3,"#464f5c"),e.px(n+3,r+13,"#464f5c"),e.px(n+13,r+13,"#464f5c")}}function yo(a){let e=ue(a);e.rect(0,0,32,32,"#3a4556");for(let i=0;i<2;i++)for(let t=0;t<2;t++){let n=t*16,r=i*16;e.rect(n+1,r+1,15,15,(t+i)%2===0?"#3c485a":"#374252"),e.hline(n+1,r+1,14,"#4a586e"),e.vline(n+1,r+1,14,"#455267"),e.hline(n+2,r+15,14,"#2f3847"),e.vline(n+15,r+2,14,"#2f3847"),e.hline(n,r,16,"#232a36"),e.vline(n,r,16,"#232a36")}e.hline(2,15,12,"#4d6d96"),e.hline(18,15,12,"#4d6d96"),e.vline(15,2,12,"#4d6d96"),e.vline(15,18,12,"#4d6d96"),e.rect(15,15,2,2,"#6389b8")}function wo(a){let e=ue(a);e.rect(0,0,32,32,"#cfd8e0");for(let i=0;i<2;i++)for(let t=0;t<2;t++){let n=t*16,r=i*16;e.rect(n+1,r+1,15,15,(t+i)%2===0?"#d5dfe7":"#cdd7e0"),e.hline(n+1,r+1,14,"#e6eef4"),e.vline(n+1,r+1,14,"#e0e9f0"),e.hline(n+2,r+15,14,"#b8c5d1"),e.vline(n+15,r+2,14,"#b8c5d1"),e.hline(n,r,16,"#9aaab8"),e.vline(n,r,16,"#9aaab8")}e.rect(15,15,2,2,"#879dae"),e.px(0,0,"#879dae")}function xo(a){let e=ue(a);e.rect(0,0,32,32,"#3c434d"),e.box(0,0,32,32,"#252a32"),e.hline(1,1,30,"#4c5562"),e.vline(1,1,30,"#48515d"),e.hline(1,30,30,"#2f353e"),e.vline(30,1,30,"#2f353e"),e.hline(2,16,28,"#292f38"),e.hline(2,17,28,"#47505c"),e.vline(16,2,28,"#292f38"),e.vline(17,2,28,"#47505c");for(let t=4;t<28;t++)t>13&&t<19||(e.px(t,t,"#2c323b"),e.px(t+1,t,"#48515e"));let i=[[3,3],[27,3],[3,27],[27,27],[13,3],[19,3],[13,27],[19,27],[3,13],[3,19],[27,13],[27,19]];for(let[t,n]of i)e.px(t,n,"#22272f"),e.px(t+1,n+1,"#596370")}function ko(a){let e=ue(a);e.rect(0,0,32,32,"#3d444f"),e.box(0,0,32,32,"#252a32");for(let i=1;i<7;i++)for(let t=1;t<31;t++){let n=t+i>>2&1;e.px(t,i,n===0?"#d9a226":"#242830"),e.px(t,31-i,n===0?"#d9a226":"#242830")}e.hline(1,7,30,"#232830"),e.hline(1,24,30,"#232830"),e.rect(2,8,28,16,"#49525f"),e.hline(2,8,28,"#5d6878"),e.hline(2,23,28,"#38404b"),e.px(4,10,"#2c323c"),e.px(27,10,"#2c323c"),e.px(4,21,"#2c323c"),e.px(27,21,"#2c323c")}function So(a){let e=ue(a);e.rect(0,0,32,32,"#363d47"),e.box(0,0,32,32,"#22272e");for(let i=4;i<=26;i+=6)for(let t=4;t<=24;t+=8)e.rect(t,i,5,3,"#1f242c"),e.hline(t,i+3,5,"#505a68");e.rect(1,1,5,2,"#d49b28"),e.rect(26,1,5,2,"#d49b28"),e.rect(1,29,5,2,"#d49b28"),e.rect(26,29,5,2,"#d49b28")}function sa(a,e){let i=ue(a);e||i.rect(0,0,32,32,"#19202a"),i.box(0,0,32,32,"#2c3440"),i.box(1,1,30,30,"#647080"),i.hline(1,1,30,"#8391a3"),i.vline(1,1,30,"#7a8799");for(let t=5;t<28;t+=4)i.vline(t,2,28,"#4c5766"),i.vline(t+1,2,28,"#768394");for(let t=5;t<28;t+=4)i.hline(2,t,28,"#4c5766"),i.hline(2,t+1,28,"#768394");i.rect(2,15,28,2,"#5b6778"),i.rect(15,2,2,28,"#5b6778");for(let[t,n]of[[2,2],[28,2],[2,28],[28,28]])i.rect(t,n,2,2,"#98a6b8")}function Mo(a,e,i){let t=ue(a),n=(e&1)!==0,r=(e&2)!==0,s=(e&4)!==0,o=(e&8)!==0;if(!i){t.rect(0,0,32,32,"#7e8b9b");let k=n?0:4,M=r?32:24,P=o?0:4,L=s?32:28;if(t.rect(P,k,L-P,M-k,"#7e8b9b"),L-P>=12&&M-k>=12&&(t.box(P+3,k+3,L-P-6,M-k-6,"#6d7a8a"),t.hline(P+4,k+4,L-P-8,"#8c99aa")),t.hline(P,12,L-P,"#738090"),t.vline(16,k,M-k,"#738090"),o||(t.rect(0,0,2,32,"#242b36"),t.rect(2,n?0:2,2,r?32-(n?0:2):28-(n?0:2),"#98a6b8")),s||(t.rect(30,0,2,32,"#242b36"),t.rect(28,n?0:2,2,r?32-(n?0:2):28-(n?0:2),"#546070")),n||(t.rect(0,0,32,2,"#242b36"),t.rect(o?0:2,2,(s?32:30)-(o?0:2),2,"#a4b3c4"),t.hline(o?0:3,4,(s?32:29)-(o?0:3),"#8b98a8")),!r){let S=o?0:2,_=(s?32:30)-S;t.hline(S,23,_,"#627082"),t.rect(S,24,_,6,"#546070");for(let z=6;z<=26;z+=6)z>S+1&&z<S+_-2&&(t.vline(z,24,6,"#465160"),t.vline(z+1,24,6,"#5e6b7c"));t.rect(0,30,32,2,"#242b36"),o||t.rect(0,24,2,8,"#242b36"),s||t.rect(30,24,2,8,"#242b36")}!n&&!o&&(t.px(5,5,"#4a5564"),t.px(6,6,"#9aa8ba")),!n&&!s&&(t.px(26,5,"#4a5564"),t.px(25,6,"#9aa8ba")),!r&&!o&&(t.px(5,20,"#4a5564"),t.px(6,21,"#9aa8ba")),!r&&!s&&(t.px(26,20,"#4a5564"),t.px(25,21,"#9aa8ba"));return}t.rect(0,0,32,32,"#8e99a8");let c=n?0:4,l=r?32:24,d=o?0:4,h=s?32:28,p=Math.max(4,d+2),b=Math.max(4,c+1),v=Math.min(28,h-2),w=Math.min(24,l-2),x=v-p,y=w-b;if(x>=8&&y>=8){t.rect(p,b,x,y,"#626d7d"),t.box(p,b,x,y,"#333c4a");let k=Math.max(x,y)-2;for(let L=0;L<k;L++){let S=p+1+Math.floor(L*(x-3)/Math.max(1,k-1)),_=b+1+Math.floor(L*(y-3)/Math.max(1,k-1)),z=w-2-Math.floor(L*(y-3)/Math.max(1,k-1));t.rect(S,_,2,2,"#394352"),t.px(S,_,"#9aa6b5"),t.rect(S,z,2,2,"#394352"),t.px(S,z,"#9aa6b5")}let M=Math.floor((p+v)/2)-2,P=Math.floor((b+w)/2)-2;t.rect(M,P,4,4,"#7a8696"),t.box(M,P,4,4,"#2f3745"),t.px(M+1,P+1,"#b4c0cf")}if(n&&(t.rect(13,0,6,b+1,"#6f7b8c"),t.vline(13,0,b+1,"#333c4a"),t.vline(18,0,b+1,"#333c4a"),t.vline(14,0,b,"#a6b3c2")),r&&(t.rect(13,w-1,6,33-w,"#6f7b8c"),t.vline(13,w-1,33-w,"#333c4a"),t.vline(18,w-1,33-w,"#333c4a"),t.vline(14,w,32-w,"#a6b3c2")),o&&(t.rect(0,11,p+1,6,"#6f7b8c"),t.hline(0,11,p+1,"#333c4a"),t.hline(0,16,p+1,"#333c4a"),t.hline(0,12,p,"#a6b3c2")),s&&(t.rect(v-1,11,33-v,6,"#6f7b8c"),t.hline(v-1,11,33-v,"#333c4a"),t.hline(v-1,16,33-v,"#333c4a"),t.hline(v,12,32-v,"#a6b3c2")),o||(t.rect(0,0,2,32,"#1c222b"),t.rect(2,n?0:2,2,r?32-(n?0:2):28-(n?0:2),"#aebacc"),t.vline(4,n?0:4,(r?32:24)-(n?0:4),"#465060")),s||(t.rect(30,0,2,32,"#1c222b"),t.rect(28,n?0:2,2,r?32-(n?0:2):28-(n?0:2),"#586475"),t.vline(27,n?0:4,(r?32:24)-(n?0:4),"#38414f")),n||(t.rect(0,0,32,2,"#1c222b"),t.rect(o?0:2,2,(s?32:30)-(o?0:2),2,"#b8c4d4"),t.hline(o?0:4,4,(s?32:28)-(o?0:4),"#465060")),!r){let k=o?0:2,M=(s?32:30)-k;t.hline(k,23,M,"#333c4a"),t.rect(k,24,M,6,"#495364"),t.hline(k,24,M,"#6b788a");for(let P=8;P<=24;P+=8)P>k+1&&P<k+M-2&&(t.vline(P,24,6,"#28303b"),t.vline(P+1,24,6,"#657285"));t.rect(0,30,32,2,"#1c222b"),o||t.rect(0,24,2,8,"#1c222b"),s||t.rect(30,24,2,8,"#1c222b")}let T=[[3,3],[27,3],[3,21],[27,21]];for(let[k,M]of T)t.rect(k,M,2,2,"#28303d"),t.px(k,M,"#c6d2e0")}function xa(a){let e=ue(a);e.box(1,1,30,30,"#2f3844"),e.box(2,2,28,28,"#7c8896");for(let i=7;i<=25;i+=6)e.vline(i,2,28,"#333d4a"),e.vline(i+1,2,28,"#8a96a6"),e.hline(2,i,28,"#333d4a"),e.hline(2,i+1,28,"#8a96a6");for(let i=7;i<=25;i+=6)for(let t=7;t<=25;t+=6)e.px(t+1,i+1,"#bcc8d6")}function Po(a){let e=ue(a);e.rect(0,14,32,4,"#38424f"),e.hline(0,15,32,"#7e8c9e"),e.hline(0,17,32,"#242a33"),e.rect(14,0,4,32,"#38424f"),e.vline(15,0,32,"#7e8c9e"),e.vline(17,0,32,"#242a33");for(let i=3;i<14;i++)e.px(i,i,"#5c6878"),e.px(31-i,i,"#5c6878"),e.px(i,31-i,"#5c6878"),e.px(31-i,31-i,"#5c6878");e.rect(13,13,6,6,"#4d5866"),e.box(13,13,6,6,"#242a33"),e.px(15,15,"#a4b2c4")}function qn(a,e,i=!1){i&&xa(a);let t=ue(a),n=e?"rgba(110, 210, 245, 0.52)":"rgba(130, 224, 252, 0.44)";t.rect(2,2,28,28,n),t.box(3,3,26,26,"rgba(165, 238, 255, 0.55)");for(let r=0;r<9;r++)t.px(6+r,14-r,"rgba(245, 253, 255, 0.78)"),t.px(7+r,14-r,"rgba(245, 253, 255, 0.42)");for(let r=0;r<6;r++)t.px(16+r,24-r,"rgba(235, 250, 255, 0.62)");for(let r=0;r<4;r++)t.px(11+r,20-r,"rgba(255, 255, 255, 0.48)");if(e){t.box(0,0,32,32,"#242c38"),t.box(1,1,30,30,"#68778a"),t.hline(1,1,30,"#97a6b8"),t.vline(1,1,30,"#8c9bad"),t.box(2,2,28,28,"#364150");for(let[r,s]of[[1,1],[27,1],[1,27],[27,27]])t.rect(r,s,4,4,"#586678"),t.box(r,s,4,4,"#242c38"),t.px(r+1,s+1,"#aebcc9")}else t.box(0,0,32,32,"#354556"),t.box(1,1,30,30,"#8ad6f2")}var oa={airlock:{panel:"#7a8796",panelHi:"#9aa7b8",panelLo:"#566170",stripe:"#495463",led:"#3de678"},airlock_command:{panel:"#2d64b8",panelHi:"#4884de",panelLo:"#1e4582",stripe:"#e0b84c",led:"#3de678"},airlock_engineering:{panel:"#d49b28",panelHi:"#edb947",panelLo:"#966b14",stripe:"#2d333d",led:"#3de678"},airlock_medical:{panel:"#dce6ee",panelHi:"#f2f7fa",panelLo:"#b2c2d0",stripe:"#2ca6a4",led:"#3de678",medicalCross:!0},airlock_security:{panel:"#b83238",panelHi:"#da4d54",panelLo:"#7d1d22",stripe:"#2d333d",led:"#ffaa33"},airlock_external:{panel:"#3f4754",panelHi:"#5c6676",panelLo:"#2a303a",stripe:"#e6b32e",led:"#ff5c5c",hazard:!0}};function To(a,e,i){let t=e.endsWith("_glass"),n=t?e.slice(0,-6):e,r=oa[n]??oa.airlock,o=ue(a,i===4||i===8?4:1);if(o.rect(0,0,32,32,"#222933"),o.rect(1,1,30,30,"#4b5564"),o.rect(1,1,4,30,"#626e7f"),o.vline(1,1,30,"#8391a3"),o.rect(27,1,4,30,"#4d5866"),o.vline(30,1,30,"#2f3742"),o.rect(5,1,22,3,"#363f4c"),o.rect(5,28,22,3,"#363f4c"),o.rect(5,4,10,24,r.panel),o.rect(17,4,10,24,r.panel),o.hline(5,4,10,r.panelHi),o.vline(5,4,24,r.panelHi),o.hline(17,4,10,r.panelHi),o.vline(17,4,24,r.panelHi),o.hline(5,27,10,r.panelLo),o.vline(14,4,24,r.panelLo),o.hline(17,27,10,r.panelLo),o.vline(26,4,24,r.panelLo),r.hazard)for(let c=5;c<=8;c++)for(let l=6;l<=25;l++){if(l===15||l===16)continue;let d=l+c>>2&1;o.px(l,c,d===0?"#e6b32e":"#1e232b"),o.px(l,31-c,d===0?"#e6b32e":"#1e232b")}else o.rect(6,6,8,3,r.stripe),o.rect(18,6,8,3,r.stripe),o.rect(6,23,8,3,r.stripe),o.rect(18,23,8,3,r.stripe);t?(o.rect(7,10,6,12,"rgba(110, 212, 245, 0.72)"),o.rect(19,10,6,12,"rgba(110, 212, 245, 0.72)"),o.box(6,9,8,14,"#2b3542"),o.box(18,9,8,14,"#2b3542"),o.px(8,12,"#e8faff"),o.px(9,11,"#e8faff"),o.px(20,12,"#e8faff"),o.px(21,11,"#e8faff")):r.medicalCross?(o.rect(11,14,10,4,"#2ca6a4"),o.rect(14,11,4,10,"#2ca6a4")):(o.box(7,11,6,10,r.panelLo),o.box(19,11,6,10,r.panelLo)),o.rect(15,3,2,26,"#1a2029"),o.rect(15,13,2,6,r.led),o.px(15,14,"#d6ffe4"),o.rect(2,14,2,4,r.led),o.rect(28,14,2,4,r.led)}function Co(a,e){let t=ue(a,e===4||e===8?4:1);t.box(0,0,32,32,"#24191b"),t.rect(1,1,30,5,"#b83832"),t.rect(1,26,30,5,"#b83832"),t.rect(1,1,4,30,"#992c27"),t.rect(27,1,4,30,"#992c27"),t.rect(5,6,22,4,"#5d6672"),t.rect(5,22,22,4,"#5d6672"),t.hline(5,6,22,"#e6b32e"),t.hline(5,25,22,"#e6b32e"),t.rect(2,14,2,4,"#ff6b35"),t.rect(28,14,2,4,"#ff6b35")}var la={computer:{bg:"#10323c",fg:"#46d8d0",hi:"#a8fff8",led:"#3de678"},computer_comms:{bg:"#0e2f56",fg:"#48c9ff",hi:"#b8f0ff",led:"#48c9ff"},computer_crew:{bg:"#0d3824",fg:"#3df288",hi:"#b5ffd4",led:"#3df288"},computer_sec:{bg:"#42141a",fg:"#ff5c66",hi:"#ffb8bd",led:"#ff5c66"},computer_eng:{bg:"#3b290c",fg:"#ffc845",hi:"#fff0b3",led:"#ffc845"}};function _o(a,e,i){let t=ue(a),n=qe(i),r=la[e]??la.computer;if(t.rect(4,26,24,4,"rgba(8, 12, 20, 0.42)"),n===2){t.rect(4,3,24,25,"#1d232c"),t.rect(5,4,22,5,"#8390a1"),t.hline(5,4,22,"#a3b0c2"),t.rect(5,9,22,12,"#39424f"),t.rect(6,10,20,10,"#19202a"),t.rect(7,11,18,8,r.bg),e==="computer_crew"?(t.hline(8,15,3,r.fg),t.px(11,14,r.hi),t.px(12,12,r.hi),t.px(13,16,r.fg),t.px(14,15,r.fg),t.hline(15,15,4,r.fg),t.px(19,13,r.hi),t.px(20,16,r.fg),t.hline(21,15,3,r.fg),t.hline(8,12,4,"#24a85a"),t.hline(8,17,10,"#24a85a")):e==="computer_comms"?(t.hline(8,12,16,r.hi),t.hline(8,14,11,r.fg),t.hline(8,16,14,r.fg),t.rect(21,14,3,4,r.hi)):(t.hline(8,12,12,r.hi),t.hline(8,14,15,r.fg),t.hline(8,16,9,r.fg),t.hline(8,18,13,r.fg)),t.rect(5,21,22,6,"#677485"),t.hline(5,21,22,"#8794a6");for(let s=7;s<=21;s+=2)t.px(s,23,"#2b333f"),t.px(s,25,"#2b333f");t.px(24,23,r.led),t.px(24,25,"#ff5c5c")}else if(n===1){t.rect(4,3,24,25,"#1d232c"),t.rect(5,4,22,3,r.fg),t.rect(5,7,22,20,"#6c7888"),t.hline(5,7,22,"#92a0b2"),t.rect(7,10,18,13,"#546070");for(let s=12;s<=20;s+=2)t.hline(9,s,14,"#2b333f");t.rect(5,24,22,3,"#495463")}else if(n===4){t.rect(4,4,24,24,"#1d232c"),t.rect(5,5,13,22,"#738091"),t.hline(5,5,13,"#99a7b8"),t.vline(5,5,22,"#8c99ab");for(let s=9;s<=21;s+=3)t.hline(7,s,7,"#4b5666");t.rect(18,7,5,18,"#252d38"),t.rect(19,9,4,14,r.bg),t.vline(20,10,12,r.fg),t.vline(21,11,8,r.hi),t.rect(23,8,4,16,"#667384");for(let s=10;s<=21;s+=2)t.px(25,s,"#2b333f");t.px(25,23,r.led)}else{t.rect(4,4,24,24,"#1d232c"),t.rect(14,5,13,22,"#738091"),t.hline(14,5,13,"#99a7b8");for(let s=9;s<=21;s+=3)t.hline(18,s,7,"#4b5666");t.rect(9,7,5,18,"#252d38"),t.rect(9,9,4,14,r.bg),t.vline(11,10,12,r.fg),t.vline(10,11,8,r.hi),t.rect(5,8,4,16,"#667384");for(let s=10;s<=21;s+=2)t.px(6,s,"#2b333f");t.px(6,23,r.led)}}function Lo(a,e,i){let t=ue(a),n=qe(i),r=e?"#35537a":"#515f70",s=e?"#4b71a3":"#6c7c91",o=e?"#233956":"#3a4554",c=e?"#2a313c":"#8896a8",l="#1a2029";t.rect(8,24,16,4,"rgba(8, 12, 20, 0.38)"),e?(t.rect(8,22,3,3,"#272e38"),t.rect(21,22,3,3,"#272e38"),t.rect(14,24,4,3,"#272e38"),t.rect(10,21,12,2,"#4b5563")):(t.rect(9,21,2,6,"#626e7e"),t.rect(21,21,2,6,"#626e7e"),t.px(9,26,l),t.px(21,26,l)),t.rect(8,11,16,12,l),t.rect(9,12,14,10,r),t.hline(9,12,14,s),t.hline(9,21,14,o),e&&(n===1||n===2?(t.rect(6,12,3,10,l),t.rect(7,13,1,8,"#4b5769"),t.rect(23,12,3,10,l),t.rect(24,13,1,8,"#4b5769")):(t.rect(10,9,12,3,l),t.rect(11,10,10,1,"#4b5769"),t.rect(10,21,12,3,l),t.rect(11,22,10,1,"#4b5769"))),n===1?(t.rect(8,18,16,6,l),t.rect(9,19,14,4,o),t.hline(9,19,14,s),t.hline(10,22,12,c)):n===2?(t.rect(8,5,16,8,l),t.rect(9,6,14,6,r),t.hline(9,6,14,s),t.hline(9,11,14,o),e&&t.rect(12,4,8,3,s)):n===4?(t.rect(6,7,6,16,l),t.rect(7,8,4,14,r),t.vline(7,8,14,s),t.vline(10,8,14,o)):(t.rect(20,7,6,16,l),t.rect(21,8,4,14,r),t.vline(21,8,14,s),t.vline(24,8,14,o))}function Eo(a,e){let i=ue(a),t=(e&1)!==0,n=(e&2)!==0,r=(e&4)!==0,s=(e&8)!==0,o=s?0:2,c=r?32:30,l=t?0:3,d=n?32:25;n||(i.rect(o+1,28,c-o-2,3,"rgba(8, 12, 20, 0.36)"),s||(i.rect(o+1,25,3,5,"#242c36"),i.vline(o+2,25,4,"#6f7d8f")),r||(i.rect(c-4,25,3,5,"#242c36"),i.vline(c-3,25,4,"#6f7d8f"))),i.rect(o,l,c-o,d-l,"#99a7b7"),i.hline(o+3,Math.min(d-4,l+5),Math.max(0,c-o-6),"#a6b4c4"),i.hline(o+4,Math.min(d-3,l+11),Math.max(0,c-o-9),"#8f9dad"),t||(i.hline(o,l,c-o,"#242c36"),i.hline(s?0:o+1,l+1,(r?32:c-1)-(s?0:o+1),"#c4d0de")),s||(i.vline(o,l,d-l,"#242c36"),i.vline(o+1,t?0:l+1,(n?32:d-1)-(t?0:l+1),"#b5c2d1")),r||(i.vline(c-1,l,d-l,"#242c36"),i.vline(c-2,t?0:l+1,(n?32:d-1)-(t?0:l+1),"#758394")),n||(i.hline(o+(s?0:1),d-3,c-o-(s?0:1)-(r?0:1),"#728091"),i.rect(o,d-2,c-o,2,"#596575"),i.hline(o,d,c-o,"#242c36"),s||i.vline(o,d-2,3,"#242c36"),r||i.vline(c-1,d-2,3,"#242c36"))}function Ao(a,e){let i=ue(a,qe(e));i.rect(6,2,20,8,"rgba(255, 244, 184, 0.22)"),i.rect(8,3,16,5,"rgba(255, 248, 204, 0.34)"),i.rect(7,0,18,5,"#252c36"),i.rect(8,0,3,4,"#677586"),i.rect(21,0,3,4,"#677586"),i.rect(10,1,12,3,"#fff4b8"),i.hline(11,2,10,"#ffffff")}function Ro(a,e){let i=ue(a,qe(e));i.rect(7,1,18,14,"#1d232c"),i.rect(8,2,16,12,"#808d9e"),i.hline(8,2,16,"#a6b3c4"),i.hline(8,13,16,"#576373"),i.rect(10,4,12,5,"#1d2733"),i.rect(11,5,2,2,"#3de678"),i.rect(15,5,2,2,"#4ab8ff"),i.rect(19,5,2,2,"#ffd24a"),i.rect(10,10,8,2,"#394452"),i.rect(19,10,3,2,"#3de678")}function Do(a,e){let i=ue(a,qe(e));i.rect(9,1,14,11,"#1d232c"),i.rect(10,2,12,9,"#9aa8b8"),i.rect(11,4,10,4,"#153242"),i.hline(12,5,8,"#4cc9f0"),i.px(12,9,"#3de678"),i.px(15,9,"#4cc9f0")}function Io(a,e){let i=ue(a,qe(e));i.rect(10,1,12,11,"#261518"),i.rect(11,2,10,9,"#c4353c"),i.rect(13,4,6,5,"#e6eef5"),i.hline(14,6,4,"#c4353c"),i.px(18,3,"#ffd24a")}function zo(a,e){let i=ue(a),t="#7b8899",n="#9aa7b8",r="#556170",s="#475261",o="#3de678";e==="closet_medical"?(t="#dce6ee",n="#f2f7fa",r="#adbcc9",s="#2ca6a4"):e==="closet_command"?(t="#2f5da8",n="#487ed1",r="#1f3f75",s="#e0b84c"):e==="closet_engineering"?(t="#c99224",n="#e8b446",r="#8c6211",s="#2f3540"):e==="closet_security"&&(t="#ad3036",n="#d44a50",r="#731c20",s="#2d333d",o="#ffaa33"),i.rect(5,27,22,3,"rgba(8, 12, 20, 0.42)"),i.rect(6,3,20,26,"#1b212a"),i.rect(7,4,18,24,t),i.hline(7,4,18,n),i.vline(7,4,24,n),i.hline(7,27,18,r),i.vline(24,4,24,r),i.hline(10,7,12,r),i.hline(10,9,12,r),i.hline(10,11,12,r),i.rect(7,14,18,3,s),i.vline(21,5,22,r),i.rect(19,18,2,5,"#dce6f2"),i.px(19,18,"#ffffff"),i.rect(10,19,2,2,o)}function Bo(a){let e=ue(a);e.rect(4,26,24,3,"rgba(8, 12, 20, 0.42)"),e.rect(4,6,24,22,"#1c222b"),e.rect(5,7,22,20,"#6d7a8a"),e.hline(5,7,22,"#92a0b2"),e.rect(7,10,18,14,"#546070"),e.hline(7,14,18,"#3e4856"),e.hline(7,19,18,"#3e4856"),e.rect(13,12,6,3,"#d9a226")}function Vo(a){let e=ue(a);e.rect(4,27,24,3,"rgba(8, 12, 20, 0.42)"),e.rect(5,2,22,27,"#1a2029"),e.rect(6,3,20,25,"#3b5678"),e.hline(6,3,20,"#5e82ad"),e.rect(8,5,16,3,"#4cc9f0"),e.hline(9,6,14,"#d4f7ff"),e.rect(7,9,13,12,"#152536"),e.box(7,9,13,12,"#24364a");let i=[["#ff5c66","#ffd24a","#4cc9f0","#3de678"],["#4cc9f0","#ff9442","#e8eef5","#ff5c66"],["#3de678","#ffd24a","#a66cff","#4cc9f0"]];for(let t=0;t<3;t++){let n=10+t*4;e.hline(8,n+2,11,"#4e6278");for(let r=0;r<4;r++)e.rect(8+r*3,n,2,2,i[t][r])}e.rect(21,9,4,12,"#263447"),e.px(22,11,"#3de678"),e.px(22,13,"#ffd24a"),e.rect(22,16,2,3,"#8a99ad"),e.rect(8,23,12,4,"#1c2430"),e.hline(9,24,10,"#4e5d70")}function jo(a){let e=ue(a);e.rect(5,27,22,3,"rgba(8, 12, 20, 0.36)"),e.rect(5,3,22,25,"#1e252e"),e.rect(6,4,20,23,"#8a96a6"),e.hline(6,4,20,"#aebbc9"),e.rect(7,6,18,20,"#e6eef5"),e.rect(9,7,14,5,"#ffffff"),e.hline(9,11,14,"#c0cedb"),e.box(8,6,16,6,"#c8d5e2"),e.rect(7,13,18,13,"#2f7e9c"),e.hline(7,13,18,"#d4e2ec"),e.hline(7,14,18,"#47a3c4"),e.hline(7,24,18,"#215c73"),e.vline(24,14,12,"#215c73"),e.rect(6,25,20,2,"#6c7888")}function Oo(a){let e=ue(a);e.rect(3,27,26,3,"rgba(8, 12, 20, 0.44)"),e.rect(3,3,26,25,"#1a2029"),e.rect(4,4,24,23,"#546070"),e.hline(4,4,24,"#7a8899");for(let i=6;i<=14;i+=3)e.rect(i,7,2,16,"#c97a2b"),e.vline(i,7,16,"#eb9d49");e.rect(18,7,8,16,"#1a222c"),e.rect(20,9,4,3,"#3de678"),e.rect(20,13,4,3,"#ffd24a"),e.rect(20,17,4,3,"#ff9442"),e.rect(6,24,20,2,"#d9a226")}function $o(a,e){let i=ue(a,qe(e));i.rect(9,10,14,14,"#1c222b"),i.rect(10,11,12,12,"#6a7686"),i.rect(12,13,8,8,"#c97a2b"),i.rect(14,15,4,4,"#f2c94c"),i.rect(14,4,4,7,"#8a96a6")}function ca(a,e){let i=ue(a),t=e?"#ef476f":"#4cc9f0",n=e?"#8c1d38":"#1d6e8a";i.rect(7,7,18,18,"#1e252e"),i.rect(8,8,16,16,"#788596"),i.box(8,8,16,16,t),i.rect(10,10,12,12,"#242c38");for(let r=11;r<=20;r+=3)i.hline(11,r,10,"#5e6b7c"),i.hline(11,r+1,10,n);i.px(9,9,"#e8f8ff")}function Ho(a){let e=ue(a);e.rect(5,26,22,3,"rgba(8, 12, 20, 0.4)"),e.rect(6,5,20,22,"#1c222b"),e.rect(7,6,18,20,"#687a8c"),e.hline(7,6,18,"#8da2b8"),e.rect(9,9,14,7,"#1e2630"),e.hline(10,10,12,"#3a4859"),e.rect(10,19,12,4,"#d9a226"),e.hline(11,21,10,"#242930"),e.rect(20,7,2,2,"#3de678")}function No(a,e,i){let t=ue(a),n=e.split("-").map(d=>Number(d.trim())).filter(d=>Number.isInteger(d)&&d>=0&&d<=10),r=n.length>0?n:[4,8],s="#1b2029",o=va(i,.68),c=ya(i,.45),l=(d,h)=>{let p=Math.floor(d/2),b=15-p;t.rect(b,b,d,d,h);for(let v=0;v<r.length;v++){let w=r[v];if(w===0)t.rect(b-1,b-1,d+2,d+2,h);else if(w===1)t.rect(b,0,d,15+p+1,h);else if(w===2)t.rect(b,b,d,32-b,h);else if(w===4)t.rect(b,b,32-b,d,h);else if(w===8)t.rect(0,b,15+p+1,d,h);else{let x=w&4?1:-1,y=w&2?1:-1;for(let T=0;T<=16;T++)t.rect(15+x*T-p,15+y*T-p,d,d,h)}}};l(5,s),l(3,o),l(2,i),l(1,c)}function Wo(a){if(a.startsWith("#"))return a;switch(a){case"supply":return"#4cc9f0";case"scrubbers":return"#ef476f";case"orange":return"#f59e0b";case"yellow":return"#f2c94c";case"cyan":return"#38d9e8";case"blue":return"#4a9eff";case"red":return"#e85454";case"green":return"#4ad982";case"purple":return"#a66cff";default:return"#74b88a"}}function Fo(a,e){return a==="manifold4w"?15:a==="manifold"?15&~qe(e):e===5||e===6||e===9||e===10?e:e===4||e===8?12:3}function Zo(a,e,i,t,n){let r=ue(a),s=Wo(e),o="#18202b",c=va(s,.58),l=ya(s,.48),h=(Math.max(1,Math.min(5,t))-3)*6,p=15+h,b=15+h,v=Fo(i,n),w=(v&1)!==0,x=(v&2)!==0,y=(v&4)!==0,T=(v&8)!==0,k=(M,P,L=0)=>{let S=p-Math.floor(M/2)+L,_=b-Math.floor(M/2)+L;r.rect(S,_,M,M,P),w&&r.rect(S,0,M,_+M,P),x&&r.rect(S,_,M,32-_,P),T&&r.rect(0,_,S+M,M,P),y&&r.rect(S,_,32-S,M,P)};k(6,o),k(4,c),k(3,s),k(1,l,0),w&&b>4&&r.rect(p-3,2,6,2,c),x&&b<27&&r.rect(p-3,28,6,2,c),T&&p>4&&r.rect(2,b-3,2,6,c),y&&p<27&&r.rect(28,b-3,2,6,c)}function Uo(a,e){if(a==="junction")switch(qe(e)){case 1:return 7;case 2:return 11;case 4:return 14;case 8:return 13}return e===5||e===6||e===9||e===10?e:e===4||e===8?12:3}function Go(a,e,i){let t=ue(a),n=Uo(e,i),r=(n&1)!==0,s=(n&2)!==0,o=(n&4)!==0,c=(n&8)!==0,l=(p,b,v=0)=>{let w=16-Math.floor(p/2)+v;t.rect(w,w,p,p,b),r&&t.rect(w,0,p,w+p,b),s&&t.rect(w,w,p,32-w,b),c&&t.rect(0,w,w+p,p,b),o&&t.rect(w,w,32-w,p,b)};l(9,"#22272f"),l(7,"#505863"),l(5,"#6f7885"),l(2,"#929cab",-1);let d=p=>{t.rect(11,p,10,3,"#252a33"),t.rect(12,p+1,8,1,"#9a7254"),t.px(12,p+1,"#c49c7c"),t.px(19,p+1,"#634834")},h=p=>{t.rect(p,11,3,10,"#252a33"),t.rect(p+1,12,1,8,"#9a7254"),t.px(p+1,12,"#c49c7c"),t.px(p+1,19,"#634834")};r&&d(3),s&&d(26),c&&h(3),o&&h(26),e==="trunk"&&(t.rect(10,10,12,12,"#22272f"),t.rect(11,11,10,10,"#8a664b"),t.rect(13,13,6,6,"#363e4a"),t.px(12,12,"#c49c7c"),t.px(19,12,"#c49c7c"),t.px(12,19,"#c49c7c"),t.px(19,19,"#c49c7c"))}function Xo(a,e,i){let t=ue(a),n=qe(i),r="#7e8c9c",s="#9aa8ba",o="#566270";e==="human_command"?(r="#2c5aa0",s="#4478c9",o="#1c3b6b"):e==="human_medical"?(r="#d8e4ed",s="#f0f7fc",o="#a8b8c7"):e==="human_eng"?(r="#d49b28",s="#f0bc4d",o="#8f6514"):e==="human_sec"&&(r="#b33036",s="#d94c52",o="#751b1f");let c="#f0c4a0",l="#d4a17d",d="#4a3222",h="#694934",p="#181d26";t.rect(10,27,12,3,"rgba(8, 12, 20, 0.42)"),t.rect(11,3,10,9,p),t.rect(12,4,8,7,c),t.hline(12,10,8,l),n===2?(t.rect(12,4,8,3,d),t.hline(13,4,5,h),t.px(12,7,d),t.px(19,7,d),t.px(14,8,"#1b2430"),t.px(17,8,"#1b2430")):n===1?(t.rect(12,4,8,6,d),t.hline(13,4,6,h)):n===4?(t.rect(12,4,8,3,d),t.rect(12,6,3,4,d),t.px(18,8,"#1b2430")):(t.rect(12,4,8,3,d),t.rect(17,6,3,4,d),t.px(13,8,"#1b2430")),t.rect(10,11,12,10,p),t.rect(11,12,10,8,r),t.hline(11,12,10,s),t.vline(11,12,8,s),t.vline(20,12,8,o),t.rect(14,12,4,2,"#dbe6f2"),n===2&&t.rect(17,14,2,2,"#ffd24a"),t.rect(8,12,3,8,p),t.rect(9,13,1,5,r),t.px(9,18,c),t.rect(21,12,3,8,p),t.rect(22,13,1,5,o),t.px(22,18,c),t.rect(11,19,10,2,"#2c333f"),t.rect(15,19,2,2,"#e0b84c"),t.rect(11,21,10,5,p),t.rect(12,21,3,4,r),t.rect(17,21,3,4,o),t.vline(15,21,5,p),t.vline(16,21,5,p),t.rect(11,25,5,4,p),t.rect(12,26,3,2,"#2f3745"),t.px(12,26,"#546072"),t.rect(16,25,5,4,p),t.rect(17,26,3,2,"#2f3745"),t.px(17,26,"#546072")}function qo(a,e,i){let t=ue(a,qe(i));if(e==="decal_hazard"){for(let r=1;r<=5;r++)for(let s=0;s<32;s++){let o=s+r>>2&1;t.px(s,r,o===0?"rgba(230, 179, 46, 0.90)":"rgba(28, 32, 40, 0.85)")}t.hline(0,6,32,"rgba(20, 24, 30, 0.72)");return}let n="rgba(230, 179, 46, 0.85)";e==="decal_blue"?n="rgba(64, 140, 232, 0.85)":e==="decal_teal"?n="rgba(44, 178, 176, 0.85)":e==="decal_red"&&(n="rgba(218, 66, 74, 0.85)"),t.rect(0,1,32,4,n),t.hline(0,5,32,"rgba(20, 26, 36, 0.45)")}function Yo(a,e){let i=ue(a),t=e==="landmark_start",n=t?"#3df288":e==="spawner"?"#c078ff":"#4cc9f0";i.rect(4,4,24,24,"rgba(14, 24, 40, 0.74)"),i.box(4,4,24,24,n),i.rect(2,2,4,1,n),i.rect(2,2,1,4,n),i.rect(26,2,4,1,n),i.rect(29,2,1,4,n),i.rect(2,29,4,1,n),i.rect(2,26,1,4,n),i.rect(26,29,4,1,n),i.rect(29,26,1,4,n),t?(i.hline(12,10,8,"#e6fff0"),i.rect(11,11,2,4,"#e6fff0"),i.hline(12,15,8,"#e6fff0"),i.rect(19,16,2,4,"#e6fff0"),i.hline(12,20,8,"#e6fff0")):(i.hline(9,16,4,n),i.hline(19,16,4,n),i.vline(16,9,4,n),i.vline(16,19,4,n),i.rect(14,14,4,4,"#eef6ff"))}function re(a){if(typeof document>"u"||typeof document.createElement!="function")return;let e=document.createElement("canvas");e.width=32,e.height=32;let i=null;try{i=e.getContext("2d")}catch{return}if(i)return i.imageSmoothingEnabled=!1,a(i),{source:e,sx:0,sy:0,sw:32,sh:32,width:32,height:32,u0:0,v0:0,u1:1,v1:1}}function Ko(a,e,i){if(a===Fe){if(e==="space"||e.startsWith("space:"))return re(n=>go(n,e));if(e==="floor_iron")return re(vo);if(e==="floor_dark")return re(yo);if(e==="floor_white")return re(wo);if(e==="floor_plating")return re(xo);if(e==="floor_hazard")return re(ko);if(e==="floor_engine")return re(So);if(e==="floor_catwalk")return re(n=>sa(n,!1));let t=/^(r?wall)-(\d+)$/.exec(e);if(t){let n=t[1]==="rwall",r=Number(t[2])&15;return re(s=>Mo(s,r,n))}return}if(a===be){if(e==="grille")return re(xa);if(e==="lattice")return re(Po);if(e==="catwalk")return re(n=>sa(n,!0));if(e==="window")return re(n=>qn(n,!1,!1));if(e==="window_reinforced")return re(n=>qn(n,!0,!1));if(e==="window_spawner")return re(n=>qn(n,!0,!0));if(e==="firedoor")return re(n=>Co(n,i));if(e.startsWith("airlock"))return re(n=>To(n,e,i));if(e.startsWith("computer"))return re(n=>_o(n,e,i));if(e==="chair"||e==="chair_office")return re(n=>Lo(n,e==="chair_office",i));let t=/^table-(\d+)$/.exec(e);if(t){let n=Number(t[1])&15;return re(r=>Eo(r,n))}return e==="light"?re(n=>Ao(n,i)):e==="apc"?re(n=>Ro(n,i)):e==="airalarm"?re(n=>Do(n,i)):e==="firealarm"?re(n=>Io(n,i)):e==="crate"?re(Bo):e.startsWith("closet")?re(n=>zo(n,e)):e==="vending"?re(Vo):e==="bed"?re(jo):e==="smes"?re(Oo):e==="power_terminal"?re(n=>$o(n,i)):e==="vent_pump"?re(n=>ca(n,!1)):e==="vent_scrubber"?re(n=>ca(n,!0)):e==="disposal_bin"?re(Ho):e.startsWith("decal_")?re(n=>qo(n,e,i)):e==="landmark"||e==="landmark_start"||e==="spawner"?re(n=>Yo(n,e)):void 0}if(a===At){if(e.startsWith("cable:")){let t=e.slice(6),n=t.lastIndexOf(":"),r=n>=0?t.slice(0,n):t,s=n>=0?t.slice(n+1):"#f2c94c";return re(o=>No(o,r,s))}if(e.startsWith("pipe:")){let t=e.split(":"),n=t[1]||"general",r=t[2]||"smart",s=Number(t[3])||2;return re(o=>Zo(o,n,r,s,i))}if(e.startsWith("disposal:")){let t=e.slice(9)||"segment";return re(n=>Go(n,t,i))}return}if(a===mi)return e.startsWith("human")?re(t=>Xo(t,e,i)):void 0}function Jo(a,e){return a===Fe?!1:a===mi?!0:a===At?!e.startsWith("cable:"):a===be?e.startsWith("airlock")||e==="firedoor"||e.startsWith("computer")||e==="chair"||e==="chair_office"||e==="light"||e==="apc"||e==="airalarm"||e==="firealarm"||e==="power_terminal"||e.startsWith("decal_"):!1}function ka(a){if(!ct(a.icon))return;let e=Jo(a.icon,a.state)?a.dir:2,i=`${a.icon}\0${a.state}\0${e}`;if(Qt.has(i))return Qt.get(i)??void 0;let t=Ko(a.icon,a.state,e);if(t){if(Qt.size>=1024){let n=Qt.keys().next().value;n!==void 0&&Qt.delete(n)}Qt.set(i,t)}return t}var Qo=typeof document<"u"?document.currentScript?.services?.api:void 0,el=512,tl=2048,Sa=6,Ma=16384,Pa=1024,Ta=25,il=32,nl={black:[0,0,0],white:[255,255,255],red:[255,0,0],green:[0,128,0],blue:[0,0,255],cyan:[0,255,255],aqua:[0,255,255],yellow:[255,255,0],orange:[255,165,0],purple:[128,0,128],pink:[255,192,203],gray:[128,128,128],grey:[128,128,128],silver:[192,192,192],gold:[255,215,0],teal:[0,128,128],lime:[0,255,0],maroon:[128,0,0],navy:[0,0,128],olive:[128,128,0],fuchsia:[255,0,255],magenta:[255,0,255],brown:[165,42,42],darkred:[139,0,0],darkgreen:[0,100,0],darkblue:[0,0,139],darkgray:[169,169,169],darkgrey:[169,169,169],lightgray:[211,211,211],lightgrey:[211,211,211],lightblue:[173,216,230],lightgreen:[144,238,144],indigo:[75,0,130],violet:[238,130,238],coral:[255,127,80],crimson:[220,20,60],turquoise:[64,224,208],tan:[210,180,140],beige:[245,245,220]},Ca={NORTH:1,SOUTH:2,EAST:4,WEST:8,NORTHEAST:5,SOUTHEAST:6,NORTHWEST:9,SOUTHWEST:10},Ea=new Set(Xn);function dt(a){return a<0?0:a>1?1:a}function vi(a){let e=a.trim();return!e||e==="null"?null:e.length>=2&&(e.startsWith('"')&&e.endsWith('"')||e.startsWith("'")&&e.endsWith("'"))?e.slice(1,-1).replace(/\\(["'\\])/g,"$1"):e}function ln(a){if(!a)return"";let e=vi(a)??"";return e=e.trim().replace(/\\/g,"/").replace(/^\.\//,"").replace(/^\/+/,""),!e||e.length>512||/[\0-\x1f\x7f:%?#]/.test(e)||e.split("/").some(t=>!t||t==="."||t==="..")?"":e}function St(a){let e=a.trim();if(!e||e==="null")return;let i=Number(e);return Number.isFinite(i)?i:void 0}function rl(a){let e=a.trim();if(!e)return;let i=e.toUpperCase();if(i in Ca)return Ca[i];let t=Number(e);if(Number.isInteger(t)&&Ea.has(t))return t}function al(a){let e=a.path||"";return a.kind==="area"||e.startsWith("/area")?1:a.kind==="turf"||e.startsWith("/turf")?2:a.kind==="mob"||e.startsWith("/mob")?4:/\/(effect\/decal|effect\/turf_decal)(\/|$)/i.test(e)?2.04:/\/(disposalpipe|disposal_pipe|disposal_pipes|disposals?\/pipe)/i.test(e)?2.35:/\/(atmospherics\/pipe|atmospherics\/components|pipe|pipes)(\/|$)/i.test(e)?2.4:/\/(cable|wire|wiring)(\/|$)/i.test(e)?2.44:/\/(effect\/mapping_helpers|effect\/spawner|effect\/abstract|effect\/landmark|effect\/trigger|effect\/light_emitter)(\/|$)/i.test(e)?10:3}function sl(a,e){let i=e!==void 0&&Number.isFinite(e)?dt(e/255):1;if(a==null)return[1,1,1,i];let t=vi(String(a));if(!t)return[1,1,1,i];let n=t.trim().toLowerCase();if(!n||n==="null"||n==="none")return[1,1,1,i];if(n.startsWith("#")){let o=n.slice(1);if(o.length===3&&/^[0-9a-f]{3}$/.test(o)){let c=parseInt(o[0],16)/15,l=parseInt(o[1],16)/15,d=parseInt(o[2],16)/15;return[c,l,d,i]}if(o.length===4&&/^[0-9a-f]{4}$/.test(o)){let c=parseInt(o[0],16)/15,l=parseInt(o[1],16)/15,d=parseInt(o[2],16)/15,h=parseInt(o[3],16)/15;return[c,l,d,dt(h*i)]}if(o.length===6&&/^[0-9a-f]{6}$/.test(o)){let c=parseInt(o.slice(0,2),16)/255,l=parseInt(o.slice(2,4),16)/255,d=parseInt(o.slice(4,6),16)/255;return[c,l,d,i]}if(o.length===8&&/^[0-9a-f]{8}$/.test(o)){let c=parseInt(o.slice(0,2),16)/255,l=parseInt(o.slice(2,4),16)/255,d=parseInt(o.slice(4,6),16)/255,h=parseInt(o.slice(6,8),16)/255;return[c,l,d,dt(h*i)]}return[1,1,1,i]}let r=nl[n];if(r)return[r[0]/255,r[1]/255,r[2]/255,i];let s=/^rgba?\(\s*([+-]?\d+(?:\.\d+)?)\s*,\s*([+-]?\d+(?:\.\d+)?)\s*,\s*([+-]?\d+(?:\.\d+)?)(?:\s*,\s*([+-]?\d+(?:\.\d+)?))?\s*\)$/.exec(n);if(s){let o=dt(Number(s[1])/255),c=dt(Number(s[2])/255),l=dt(Number(s[3])/255),d=1;if(s[4]!==void 0){let h=Number(s[4]);d=h>1?dt(h/255):dt(h)}return[o,c,l,dt(d*i)]}return[1,1,1,i]}function ei(a,e){if(!a||!e)return;let i=a.types;if(!i)return;let t=e.trim();if(!t)return;let n=i[t];if(n)return n;for(;;){let r=t.lastIndexOf("/");if(r<=0)break;t=t.slice(0,r);let s=i[t];if(s)return s}}function ol(a){return typeof ImageBitmap<"u"&&a instanceof ImageBitmap}function Mt(a){if(ol(a))try{a.close()}catch{}else typeof HTMLImageElement<"u"&&a instanceof HTMLImageElement&&a.removeAttribute("src")}function Kn(a,e="image/png"){let i=a.includes(",")?a.slice(a.indexOf(",")+1):a,t=atob(i),n=new Uint8Array(t.length);for(let r=0;r<t.length;r++)n[r]=t.charCodeAt(r);return new Blob([n],{type:e})}async function cn(a,e){if(e.throwIfAborted(),typeof createImageBitmap=="function"){let n=await createImageBitmap(a);return e.aborted&&(n.close(),e.throwIfAborted()),n}let i=URL.createObjectURL(a),t=new Image;try{return t.src=i,await t.decode(),e.throwIfAborted(),t}finally{URL.revokeObjectURL(i)}}function dn(a){return typeof HTMLImageElement<"u"&&a instanceof HTMLImageElement?{w:a.naturalWidth||a.width,h:a.naturalHeight||a.height}:{w:a.width,h:a.height}}function ll(a,e){if(a===1)return 0;if(a===4){let i=ea.indexOf(e);return i>=0?i:e&2?0:e&1?1:e&4?2:e&8?3:0}if(a===8){let i=Xn.indexOf(e);return i>=0?i:0}return 0}function _a(a){if(!a||!Array.isArray(a.states))return!1;let{width:e,height:i,cols:t,rows:n,sheet_width:r,sheet_height:s}=a;return!(![e,i,t,n,r,s].every(o=>Number.isSafeInteger(o)&&o>0)||e>Pa||i>Pa||r>Ma||s>Ma||t*e>r||n*i>s)}function La(a){let e=new Map,i=[],t=new Set;for(let n of a){t.has(n.name)||(t.add(n.name),i.push(n.name));let r=e.get(n.name);(!r||r.movement&&!n.movement)&&e.set(n.name,n)}return{map:e,names:i}}var un=class{constructor(e,i){this._onInvalidate=e;this.apiClient=i??Qo}_onInvalidate;index;controller=new AbortController;apiClient;sheets=new Map;failedSheets=new Set;queuedSheets=new Set;sheetQueue=[];activeSheetLoads=0;bundleEndpointUnsupported=!1;gagsCache=new Map;gagsQueued=new Map;gagsInFlight=new Set;gagsFlushTimer;spriteResolveUnsupported=!1;watchers=new Set;evictionListeners=new Set;notifyScheduled=!1;setIndex(e){this.index=e,this.scheduleNotify()}getIndex(){return this.index}resolveVisual(e){let i=ei(this.index,e.path),t=ln(i?.icon),n=i?.icon_state??"",r=i?.icon_state!==void 0&&i?.icon_state!==null,s=i?.dir&&Ea.has(i.dir)?i.dir:2,o=i?.color,c=i?.alpha,l=i?.layer??al(e),d=i?.plane??0,h=i?.pixel_x??0,p=i?.pixel_y??0,b=i?.pixel_w??0,v=i?.pixel_z??0,w=i?.invisibility??0,x=i?.greyscale_config,y=i?.greyscale_colors;if(e.vars&&e.vars.length>0)for(let P of e.vars){let L=P.key,S=P.value;switch(L){case"icon":t=ln(S);break;case"icon_state":{n=vi(S)??"",r=!0;break}case"dir":{let _=rl(S);_!==void 0&&(s=_);break}case"color":o=S.trim()==="null"?null:S;break;case"alpha":{let _=St(S);_!==void 0&&(c=_);break}case"layer":{let _=St(S);_!==void 0&&(l=_);break}case"plane":{let _=St(S);_!==void 0&&(d=_);break}case"pixel_x":{let _=St(S);_!==void 0&&(h=_);break}case"pixel_y":{let _=St(S);_!==void 0&&(p=_);break}case"pixel_w":{let _=St(S);_!==void 0&&(b=_);break}case"pixel_z":{let _=St(S);_!==void 0&&(v=_);break}case"invisibility":{let _=St(S);_!==void 0&&(w=_);break}case"greyscale_config":x=vi(S);break;case"greyscale_colors":y=vi(S);break;default:break}}!r&&i?.base_icon_state&&(n=i.base_icon_state);let T=x&&x.trim()&&x.trim()!=="null"?x.trim():null,k=y&&y.trim()&&y.trim()!=="null"?y.trim():null,M=!!(t&&!ct(t)&&this.failedSheets.has(t));return(!t||M)&&!T?wa(e):{icon:t,state:n,dir:s,color:sl(o,c),layer:l,plane:d,pixelX:h+b,pixelY:p+v,invisibility:w,gagsConfig:T,gagsColors:k}}getSprite(e){if(this.controller.signal.aborted)return;if(ct(e.icon))return ka(e);if(e.gagsConfig){let n=`${e.gagsConfig}\0${e.gagsColors??""}\0${e.state}\0${e.dir}`;if(this.gagsCache.has(n)){let r=this.gagsCache.get(n);if(r)return this.touchGagsLru(n,r),r}else this.enqueueGags({key:n,config:e.gagsConfig,colors:e.gagsColors??"",icon:e.icon,state:e.state,dir:e.dir})}let i=e.icon;if(!i)return;let t=this.sheets.get(i);if(!t){this.enqueueSheet(i);return}return this.sheets.delete(i),this.sheets.set(i,t),this.extractSpriteFromSheet(t,e.state,e.dir)}hasSheetState(e,i){if(ct(e))return ha(e,i);let t=ln(e);if(!t)return!1;let n=this.sheets.get(t);if(!n){this.enqueueSheet(t);return}return n.stateMap.has(i)}getTypeThumbnail(e,i=2){let r={kind:ei(this.index,e)?.kind??(e.startsWith("/turf")?"turf":e.startsWith("/area")?"area":e.startsWith("/mob")?"mob":"obj"),path:e,vars:i!==2?[{key:"dir",value:String(i)}]:[]},s=this.resolveVisual(r);if(s)return this.getSprite(s)}getSheetStates(e){if(ct(e))return fa(e);let i=ln(e);if(!i)return;let t=this.sheets.get(i);if(!t){this.enqueueSheet(i);return}return t.stateNames}getStats(){let e=0;for(let t of this.sheets.values())e+=t.sprites.size;let i=0;for(let t of this.gagsCache.values())t&&i++;return{sheetsLoaded:this.sheets.size,spritesCached:e,gagsCached:i,pending:this.activeSheetLoads+this.sheetQueue.length+this.gagsQueued.size+this.gagsInFlight.size}}watch(e){return this.watchers.add(e),()=>{this.watchers.delete(e)}}onEvict(e){return this.evictionListeners.add(e),()=>{this.evictionListeners.delete(e)}}dispose(){this.controller.abort(),this.gagsFlushTimer!==void 0&&(clearTimeout(this.gagsFlushTimer),this.gagsFlushTimer=void 0),this.sheetQueue.length=0,this.queuedSheets.clear(),this.failedSheets.clear(),this.gagsQueued.clear(),this.gagsInFlight.clear();for(let e of this.sheets.values())this.notifyEvict(e.image),Mt(e.image);this.sheets.clear();for(let e of this.gagsCache.values())e&&(this.notifyEvict(e.source),Mt(e.source));this.gagsCache.clear(),this.watchers.clear(),this.evictionListeners.clear()}notifyEvict(e){for(let i of this.evictionListeners)try{i(e)}catch{}}scheduleNotify(){this.notifyScheduled||this.controller.signal.aborted||(this.notifyScheduled=!0,queueMicrotask(()=>{if(this.notifyScheduled=!1,!this.controller.signal.aborted){this._onInvalidate();for(let e of this.watchers)try{e()}catch{}}}))}extractSpriteFromSheet(e,i,t){let n=`${i}\0${t}`;if(e.sprites.has(n))return e.sprites.get(n)??void 0;let r=e.stateMap.get(i);if(!r&&i&&(r=e.stateMap.get(`${i}-0`)),!r&&i){let v=i.toLowerCase();for(let[w,x]of e.stateMap)if(w.toLowerCase()===v){r=x;break}}if(!r&&i===""&&e.meta.states.length===1&&(r=e.meta.states[0]),!r||r.frames<1){e.sprites.set(n,null);return}let s=r.dirs===8||r.dirs===4?r.dirs:1,o=ll(s,t),c=ta(r.first_slot,s,o,0),l=e.meta.cols*e.meta.rows;if(!Number.isSafeInteger(c)||c<0||c>=l){e.sprites.set(n,null);return}let d=ia(c,e.meta.cols,e.meta.width,e.meta.height),h=e.meta.sheet_width,p=e.meta.sheet_height,b={source:e.image,sx:d.x,sy:d.y,sw:d.width,sh:d.height,width:e.meta.width,height:e.meta.height,u0:d.x/h,v0:d.y/p,u1:(d.x+d.width)/h,v1:(d.y+d.height)/p};return e.sprites.set(n,b),b}enqueueSheet(e){this.controller.signal.aborted||this.sheets.has(e)||this.failedSheets.has(e)||this.queuedSheets.has(e)||(this.queuedSheets.add(e),this.activeSheetLoads<Sa?this.loadSheet(e):this.sheetQueue.push(e))}async loadSheet(e){this.activeSheetLoads++;let{signal:i}=this.controller;try{let t=await this.fetchSheetMetaAndImage(e,i);if(i.throwIfAborted(),!t){this.failedSheets.add(e),this.scheduleNotify();return}this.insertSheetLru(t),this.scheduleNotify()}catch{i.aborted||(this.failedSheets.add(e),this.scheduleNotify())}finally{if(this.queuedSheets.delete(e),this.activeSheetLoads--,!i.aborted&&this.sheetQueue.length>0&&this.activeSheetLoads<Sa){let t=this.sheetQueue.shift();this.loadSheet(t)}}}insertSheetLru(e){let i=this.sheets.get(e.path);for(i&&(this.sheets.delete(e.path),this.notifyEvict(i.image),Mt(i.image));this.sheets.size>=el;){let t=this.sheets.keys().next().value;if(t===void 0)break;let n=this.sheets.get(t);this.sheets.delete(t),n&&(this.notifyEvict(n.image),Mt(n.image))}this.sheets.set(e.path,e)}async fetchSheetMetaAndImage(e,i){if(!this.bundleEndpointUnsupported)try{let l=await this.apiRequest("atelier/dmi/bundle",{query:{path:e},signal:i});i.throwIfAborted();let d=l.meta??(l.states?{path:l.path??e,width:l.width??32,height:l.height??32,sheet_width:l.sheet_width??32,sheet_height:l.sheet_height??32,cols:l.cols??1,rows:l.rows??1,states:l.states}:void 0),h=l.png_base64??l.image_base64??l.data_url;if(_a(d)&&typeof h=="string"&&h.length>0){let p=Kn(h,"image/png"),b=await cn(p,i),v=dn(b);if(v.w===d.sheet_width&&v.h===d.sheet_height){let{map:w,names:x}=La(d.states);return{path:e,meta:d,image:b,stateMap:w,stateNames:x,sprites:new Map}}Mt(b)}}catch(l){if(i.aborted)throw l;let d=l?.status;(d===404||d===405||d===501)&&(this.bundleEndpointUnsupported=!0)}let[t,n]=await Promise.all([this.apiRequest("atelier/dmi/meta",{query:{path:e},signal:i,wrap:"meta"}),this.fetchImageBlob(e,i)]);if(i.throwIfAborted(),!_a(t))return;let r=await cn(n,i),s=dn(r);if(s.w!==t.sheet_width||s.h!==t.sheet_height){Mt(r);return}let{map:o,names:c}=La(t.states);return{path:e,meta:t,image:r,stateMap:o,stateNames:c,sprites:new Map}}async apiRequest(e,i={}){if(this.apiClient)return this.apiClient.request(e,i);let t=new URLSearchParams;if(i.query)for(let[l,d]of Object.entries(i.query))d!==void 0&&t.set(l,String(d));let n=e.startsWith("/api/v1/")?e:`/api/v1/${e.replace(/^\/+/,"")}`,r=t.toString()?`${n}?${t.toString()}`:n,s=await fetch(r,{method:i.method??"GET",signal:i.signal,cache:"no-store",credentials:"same-origin",headers:{Accept:"application/json",...i.body?{"Content-Type":"application/json"}:{}},body:i.body?JSON.stringify(i.body):void 0});if(!s.ok){let l=new Error(`HTTP ${s.status}`);throw l.status=s.status,l}let o=await s.json(),c=o?.data??o;return i.wrap&&c&&typeof c=="object"&&i.wrap in c?c[i.wrap]:c}async fetchImageBlob(e,i){let t=this.apiClient?.token??"",n=this.apiClient?.bridgeToken??"",r=await fetch("/api/v1/atelier/dmi/image?path="+encodeURIComponent(e),{signal:i,cache:"no-store",redirect:"error",credentials:"same-origin",headers:{Accept:"image/png",...t?{Authorization:"Bearer "+t}:{},...n?{"X-DMRun-Token":n}:{}}});if(i.throwIfAborted(),r.status===401&&this.apiClient?.onUnauthorized(),!r.ok){let o=new Error(`HTTP ${r.status}`);throw o.status=r.status,o}let s=r.headers.get("content-type")??"";if(s&&!s.startsWith("image/png"))throw new Error("unexpected content-type for dmi/image");return r.blob()}touchGagsLru(e,i){this.gagsCache.delete(e),this.gagsCache.set(e,i)}insertGagsLru(e,i){let t=this.gagsCache.get(e);for(t&&(this.gagsCache.delete(e),this.notifyEvict(t.source),Mt(t.source));this.gagsCache.size>=tl;){let n=this.gagsCache.keys().next().value;if(n===void 0)break;let r=this.gagsCache.get(n);this.gagsCache.delete(n),r&&(this.notifyEvict(r.source),Mt(r.source))}this.gagsCache.set(e,i)}enqueueGags(e){this.controller.signal.aborted||this.spriteResolveUnsupported||this.gagsCache.has(e.key)||this.gagsQueued.has(e.key)||this.gagsInFlight.has(e.key)||(this.gagsQueued.set(e.key,e),this.gagsFlushTimer===void 0&&(this.gagsFlushTimer=setTimeout(()=>{this.gagsFlushTimer=void 0,this.flushGagsQueue()},Ta)))}async flushGagsQueue(){if(this.controller.signal.aborted||this.gagsQueued.size===0)return;let e=[];for(let[t,n]of this.gagsQueued)if(e.push(n),this.gagsQueued.delete(t),this.gagsInFlight.add(t),e.length>=il)break;this.gagsQueued.size>0&&this.gagsFlushTimer===void 0&&(this.gagsFlushTimer=setTimeout(()=>{this.gagsFlushTimer=void 0,this.flushGagsQueue()},Ta));let{signal:i}=this.controller;try{let t=await this.apiRequest("atelier/sprite/resolve",{method:"POST",body:{items:e.map(o=>({id:o.key,greyscale_config:o.config,greyscale_colors:o.colors||void 0,icon:o.icon||void 0,icon_state:o.state,dir:o.dir}))},signal:i});i.throwIfAborted();let n=Array.isArray(t)?t:t.results??t.items??t.sprites??[],r=new Map;for(let o=0;o<n.length;o++){let c=n[o],l=c.id??c.key??e[o]?.key;l&&r.set(l,c)}let s=!1;await Promise.all(e.map(async o=>{let c=r.get(o.key),l=c?.png_base64??c?.image_base64??c?.data_url;if(!l){this.insertGagsLru(o.key,null);return}try{let d=Kn(l,"image/png"),h=await cn(d,i),p=dn(h),b=c?.width||p.w,v=c?.height||p.h,w={source:h,sx:0,sy:0,sw:p.w,sh:p.h,width:b,height:v,u0:0,v0:0,u1:1,v1:1};this.insertGagsLru(o.key,w),s=!0}catch{this.insertGagsLru(o.key,null)}})),s&&this.scheduleNotify()}catch(t){if(!i.aborted){let n=t?.status;if(n===404||n===405||n===501){this.spriteResolveUnsupported=!0,this.gagsQueued.clear();let r=!1;for(let s of e){if(i.aborted)break;if(!s.config.toLowerCase().endsWith(".json")){this.insertGagsLru(s.key,null);continue}try{let o=s.colors.match(/#[0-9a-fA-F]{3,8}/g)??[],c=await this.apiRequest("atelier/gags/render",{method:"POST",body:{config_path:s.config,icon_state:s.state||void 0,icon_path:s.icon||void 0,colors:o,dir:s.dir,frame:0},signal:i});if(c?.png_base64){let l=Kn(c.png_base64,"image/png"),d=await cn(l,i),h=dn(d);this.insertGagsLru(s.key,{source:d,sx:0,sy:0,sw:h.w,sh:h.h,width:c.width||h.w,height:c.height||h.h,u0:0,v0:0,u1:1,v1:1}),r=!0;continue}}catch{}this.insertGagsLru(s.key,null)}r&&this.scheduleNotify()}else for(let r of e)this.insertGagsLru(r.key,null)}}finally{for(let t of e)this.gagsInFlight.delete(t.key)}}};var Aa=["area","turf","cables","pipes","disposals","decals","objects","mobs","helpers"],cl=/\/(effect\/mapping_helpers|effect\/spawner|effect\/abstract|effect\/landmark|effect\/trigger|effect\/light_emitter)(\/|$)/i,dl=/\/(effect\/decal|effect\/turf_decal)(\/|$)/i,ul=/\/(cable|wire|wiring)(\/|$)/i,pl=/\/(disposalpipe|disposal_pipe|disposal_pipes|disposals?\/pipe)/i,hl=/\/(atmospherics\/pipe|atmospherics\/components|pipe|pipes)(\/|$)/i,fl=/(?:\/layer_?|[_-]l)([1-5])(?=\/|$)/i;function Rt(a={}){return{area:!0,turf:!0,cables:!0,pipes:!0,disposals:!0,decals:!0,objects:!0,mobs:!0,helpers:!1,...a}}function Dt(a={}){return{area:!1,turf:!1,cables:!1,pipes:!1,disposals:!1,decals:!1,objects:!1,mobs:!1,helpers:!1,...a}}function It(){return{1:!0,2:!0,3:!0,4:!0,5:!0}}function Ra(){return{visible:Rt(),locked:Dt(),pipeLayers:It(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]}}var bl={all:{visible:Rt({helpers:!0}),locked:Dt(),pipeLayers:It(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]},structure:{visible:Rt({area:!1,turf:!0,cables:!1,pipes:!1,disposals:!1,decals:!1,objects:!0,mobs:!1,helpers:!1}),locked:Dt(),pipeLayers:It(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]},atmos:{visible:Rt({area:!1,turf:!0,cables:!1,pipes:!0,disposals:!0,decals:!1,objects:!1,mobs:!1,helpers:!1}),locked:Dt(),pipeLayers:It(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]},power:{visible:Rt({area:!1,turf:!0,cables:!0,pipes:!1,disposals:!1,decals:!1,objects:!1,mobs:!1,helpers:!1}),locked:Dt(),pipeLayers:It(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]},areas:{visible:Rt({area:!0,turf:!0,cables:!1,pipes:!1,disposals:!1,decals:!1,objects:!1,mobs:!1,helpers:!1}),locked:Dt(),pipeLayers:It(),areaTint:!0,areaLabels:!0,includePaths:[],excludePaths:[]},playview:{visible:Rt({area:!1,turf:!0,cables:!0,pipes:!0,disposals:!0,decals:!0,objects:!0,mobs:!0,helpers:!1}),locked:Dt(),pipeLayers:It(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]}};function ml(a){return{visible:{...a.visible},locked:{...a.locked},pipeLayers:{...a.pipeLayers},areaTint:a.areaTint,areaLabels:a.areaLabels,includePaths:[...a.includePaths],excludePaths:[...a.excludePaths]}}function Da(a,e){let i=ml(bl[a]);return e&&(i.locked={...e.locked}),i}function Ia(a,e){if(a.vars?.length)for(let i=a.vars.length-1;i>=0;i--){let t=a.vars[i];if(t.key===e){let n=Number(t.value.trim());return Number.isFinite(n)?n:void 0}}}function ut(a,e){let i=a.path||"";return a.kind==="area"||i==="/area"||i.startsWith("/area/")?"area":a.kind==="turf"||i==="/turf"||i.startsWith("/turf/")?"turf":a.kind==="mob"||i==="/mob"||i.startsWith("/mob/")?"mobs":cl.test(i)?"helpers":dl.test(i)?"decals":ul.test(i)?"cables":pl.test(i)?"disposals":hl.test(i)?"pipes":(Ia(a,"invisibility")??e?.invisibility??0)>=100?"helpers":"objects"}function yi(a,e){let i=Ia(a,"piping_layer");if(i!==void 0&&Number.isInteger(i)&&i>=1&&i<=5)return i;let t=e?.piping_layer;if(typeof t=="number"&&Number.isInteger(t)&&t>=1&&t<=5)return t;let n=fl.exec(a.path||"");if(n){let r=Number(n[1]);if(r>=1&&r<=5)return r}}function pt(a,e,i){let t=ut(a,i);if(!e.visible[t])return!1;if(t==="pipes"){let s=yi(a,i);if(s!==void 0&&s>=1&&s<=5&&e.pipeLayers[s]===!1)return!1}let n=e.includePaths&&e.includePaths.length>0,r=e.excludePaths&&e.excludePaths.length>0;if(n||r){let s=(a.path||"").toLowerCase();if(n){let o=!1,c=!1;for(let l of e.includePaths){let d=l.trim().toLowerCase();if(d&&(o=!0,s.includes(d))){c=!0;break}}if(o&&!c)return!1}if(r)for(let o of e.excludePaths){let c=o.trim().toLowerCase();if(c&&s.includes(c))return!1}}return!0}function Pt(a,e,i){let t=ut(a,i);return!!e.locked[t]}function za(a){let e=2166136261;for(let i=0;i<a.length;i++)e=Math.imul(e^a.charCodeAt(i),16777619);return(e>>>0)%360}function wi(a,e=.35){return`hsla(${za(a)}, 78%, 55%, ${e})`}function ti(a,e=.35){let i=za(a)/60,t=.78,n=.55,r=(1-Math.abs(2*n-1))*t,s=r*(1-Math.abs(i%2-1)),o=n-r/2,c=0,l=0,d=0;return i<1?(c=r,l=s):i<2?(c=s,l=r):i<3?(l=r,d=s):i<4?(l=s,d=r):i<5?(c=s,d=r):(c=r,d=s),[c+o,l+o,d+o,e]}function pn(a,e=""){let i=e.toLowerCase();switch(a){case"turf":return i.includes("space")||i.includes("openspace")||i.includes("open_space")?[.05,.08,.14,.35]:i.includes("wall")?[.36,.42,.52,1]:i.includes("plating")?[.28,.32,.38,1]:i.includes("floor")||i.includes("carpet")?[.46,.5,.56,1]:i.includes("lava")?[.85,.32,.12,1]:i.includes("water")||i.includes("chasm")?[.14,.3,.52,1]:[.3,.35,.42,1];case"cables":return[.98,.75,.25,.85];case"pipes":return[.25,.82,.96,.85];case"disposals":return[.68,.52,.38,.85];case"decals":return[.55,.62,.7,.45];case"mobs":return[.42,.92,.58,.92];case"helpers":return[.86,.45,.96,.68];case"area":return ti(e,.28);default:return i.includes("window")||i.includes("grille")?[.42,.76,.94,.78]:i.includes("door")||i.includes("airlock")?[.74,.66,.44,.92]:i.includes("table")||i.includes("rack")||i.includes("chair")?[.56,.64,.72,.88]:i.includes("machinery")||i.includes("computer")?[.34,.68,.88,.9]:[.64,.7,.78,.82]}}function gl(a){return a==="/area"||a.startsWith("/area/")?"area":a==="/turf"||a.startsWith("/turf/")?"turf":a==="/obj"||a.startsWith("/obj/")?"obj":a==="/mob"||a.startsWith("/mob/")?"mob":"unknown"}var vl=9,tr=10,yl=13,wl=32,zt=34,xl=39,Jn=40,Qn=41,xi=42,Ba=44,Tt=47,kl=59,Va=61,Sl=92,ki=123,er=125;function ja(a){return a===wl||a===vl||a===tr||a===yl||a===12||a===11}function ht(a,e){let i=a.length;for(;e<i;){let t=a.charCodeAt(e);if(ja(t)){e++;continue}if(t===Tt&&e+1<i){let n=a.charCodeAt(e+1);if(n===Tt){for(e+=2;e<i&&a.charCodeAt(e)!==tr;)e++;continue}if(n===xi){for(e+=2;e+1<i&&!(a.charCodeAt(e)===xi&&a.charCodeAt(e+1)===Tt);)e++;e=Math.min(i,e+2);continue}}break}return e}function Oa(a,e,i){let t=a.length,n=e+1;for(;n<t;){let r=a.charCodeAt(n);if(r===Sl){n+=2;continue}if(r===i)return n+1;n++}return t}function Ml(a,e){let i=a.length,t=[],n=e,r=n,s=0,o=0;for(;n<i;){let l=a.charCodeAt(n);if(l===ki&&n+1<i&&a.charCodeAt(n+1)===zt){for(n+=2;n+1<i&&!(a.charCodeAt(n)===zt&&a.charCodeAt(n+1)===er);)n++;n=Math.min(i,n+2);continue}if(l===zt||l===xl){n=Oa(a,n,l);continue}if(l===Tt&&n+1<i){let d=a.charCodeAt(n+1);if(d===Tt){for(n+=2;n<i&&a.charCodeAt(n)!==tr;)n++;continue}if(d===xi){for(n+=2;n+1<i&&!(a.charCodeAt(n)===xi&&a.charCodeAt(n+1)===Tt);)n++;n=Math.min(i,n+2);continue}}if(l===Jn){s++,n++;continue}if(l===Qn){s>0&&s--,n++;continue}if(l===ki){o++,n++;continue}if(l===er){if(o===0&&s===0){t.push(a.slice(r,n)),n++;break}o>0&&o--,n++;continue}if(l===kl&&s===0&&o===0){t.push(a.slice(r,n)),n++,r=n;continue}n++}let c=[];for(let l of t){let d=l.trim();if(!d)continue;let h=d.indexOf("=");if(h<0)continue;let p=d.slice(0,h).trim(),b=d.slice(h+1).trim();p&&c.push({key:p,value:b})}return{vars:c,end:n}}function Pl(a,e){let i=a.length,t=[],n=e;for(;n<i;){for(n=ht(a,n);n<i&&a.charCodeAt(n)===Ba;)n++,n=ht(a,n);if(n>=i)break;if(a.charCodeAt(n)===Qn){n++;break}let r=n;for(;n<i;){let c=a.charCodeAt(n);if(ja(c)||c===ki||c===Ba||c===Qn)break;if(c===Tt&&n+1<i){let l=a.charCodeAt(n+1);if(l===Tt||l===xi)break}n++}let s=a.slice(r,n).trim(),o=[];if(n=ht(a,n),n<i&&a.charCodeAt(n)===ki){let c=Ml(a,n+1);o=c.vars,n=c.end}s?t.push({kind:gl(s),path:s,vars:o}):n===r&&n++}return{stack:t,end:n}}function Tl(a){let e=a.length,i=a.charCodeAt(0)===65279?1:0,t=new Map,n=[],r=new Set,s=0,o=!1;for(;i<e&&(i=ht(a,i),!(i>=e));){let l=a.charCodeAt(i);if(l===zt){let d=Oa(a,i,zt),h=a.slice(i+1,Math.max(i+1,d-1));if(h.length>0&&s===0&&(s=h.length),i=ht(a,d),i<e&&a.charCodeAt(i)===Va&&(i=ht(a,i+1)),i<e&&a.charCodeAt(i)===Jn){let p=i,b=Pl(a,i+1);i=b.end,!o&&a.slice(p,i).includes(`
`)&&(o=!0),h.length>0&&t.set(h,b.stack)}continue}if(l===Jn){let d=i+1,h=a.indexOf(")",d);if(h<0)break;let p=a.slice(d,h).split(","),b=Number.parseInt(p[0]?.trim()??"",10),v=Number.parseInt(p[1]?.trim()??"",10),w=Number.parseInt(p[2]?.trim()??"",10);if(i=ht(a,h+1),i<e&&a.charCodeAt(i)===Va&&(i=ht(a,i+1)),i<e&&a.charCodeAt(i)===ki&&(i=ht(a,i+1)),i>=e||a.charCodeAt(i)!==zt){i++;continue}let x=i+1,y=x;for(;y<e&&!(a.charCodeAt(y)===zt&&(y+1>=e||a.charCodeAt(y+1)===er));)y++;let T=a.slice(x,y);if(i=Math.min(e,y+2),Number.isFinite(b)&&Number.isFinite(v)&&Number.isFinite(w)&&b>=1&&v>=1&&w>=1){let k=[];for(let M of T.split(/\r?\n/)){let P=M.trim();P.length>0&&k.push(P)}k.length>0&&(n.push({x0:b,y0:v,z0:w,rows:k}),r.add(w))}continue}i++}if(t.size===0||n.length===0||s===0)throw new Error("Invalid or empty .dmm file");let c=Array.from(r).sort((l,d)=>l-d);return{dict:t,blocks:n,zLevels:c,keyLen:s,tgm:o}}function Cl(a,e,i){let{dict:t,blocks:n,zLevels:r,keyLen:s,tgm:o}=a,c=1,l=1;for(let p of n)if(p.z0===i){l=Math.max(l,p.y0+p.rows.length-1);for(let b of p.rows){let v=Math.floor(b.length/s);v>0&&(c=Math.max(c,p.x0+v-1))}}if(c>4096||l>4096)throw new Error(`DMM dimensions ${c}x${l} exceed browser limit (4096)`);let d=new Array(c*l).fill(null),h=Object.create(null);for(let p of n){if(p.z0!==i)continue;let b=p.rows.length;for(let v=0;v<b;v++){let w=p.rows[v],x=p.y0+(b-1-v);if(x<1||x>l)continue;let y=Math.floor(w.length/s),T=(x-1)*c;for(let k=0;k<y;k++){let M=p.x0+k;if(M<1||M>c)continue;let P=w.slice(k*s,(k+1)*s),L=t.get(P);L&&(d[T+(M-1)]=P,P in h||(h[P]=L))}}}return{path:e,sha256:"",tgm:o,width:c,height:l,z:i,z_levels:r,x:1,y:1,keys:d,dictionary:h}}function hn(a,e){let i=Tl(a);return i.zLevels.map(t=>Cl(i,e,t))}var _l=200,Ll={1:4,4:2,2:8,8:1,5:6,6:10,10:9,9:5};var El={1:1,2:2,4:8,8:4,5:9,9:5,6:10,10:6},Al={1:2,2:1,4:4,8:8,5:6,6:5,9:10,10:9};function Ae(a){return a==="/area"||a.startsWith("/area/")?"area":a==="/turf"||a.startsWith("/turf/")?"turf":a==="/obj"||a.startsWith("/obj/")?"obj":a==="/mob"||a.startsWith("/mob/")?"mob":"unknown"}function R(a,e=[]){return{kind:Ae(a),path:a,vars:e.map(i=>({key:i.key,value:i.value}))}}function te(a){return{kind:a.kind||Ae(a.path),path:a.path,vars:a.vars.length?a.vars.map(e=>({key:e.key,value:e.value})):[]}}function je(a){return a===null?null:a.map(te)}function bn(a,e){for(let i=0;i<a.vars.length;i++)if(a.vars[i].key===e)return a.vars[i].value}function Be(a,e,i){let t=te(a),n=t.vars.findIndex(r=>r.key===e);return i===null?n>=0&&t.vars.splice(n,1):n>=0?t.vars[n].value=i:t.vars.push({key:e,value:i}),t}function ze(a,e){let i=bn(a,e);if(i===void 0)return;let t=i.trim();if(!/^-?\d+(?:\.\d+)?$/.test(t))return;let n=Number(t);return Number.isFinite(n)?n:void 0}function fn(a){let e=Object.is(a,-0)?0:a;return Number.isInteger(e),String(e)}function ft(a,e){return a?.types[e]}function nr(a,e,i,t){let n=te(a),r=ze(n,"dir");if(r!==void 0&&e[r]!==void 0)n=Be(n,"dir",String(e[r]));else if(r===void 0&&t&&(n.kind==="obj"||n.kind==="mob")){let d=ft(t,n.path)?.dir;if(d!==void 0&&e[d]!==void 0){let h=e[d];h!==d&&(n=Be(n,"dir",String(h)))}}let s=ze(n,"pixel_x"),o=ze(n,"pixel_y");if(s!==void 0||o!==void 0){let[d,h]=i(s??0,o??0);n=Be(n,"pixel_x",d===0?null:fn(d)),n=Be(n,"pixel_y",h===0?null:fn(h))}let c=ze(n,"pixel_w"),l=ze(n,"pixel_z");if(c!==void 0||l!==void 0){let[d,h]=i(c??0,l??0);n=Be(n,"pixel_w",d===0?null:fn(d)),n=Be(n,"pixel_z",h===0?null:fn(h))}return n}function rr(a,e){return nr(a,Ll,(i,t)=>[t,-i],e)}function mn(a,e){return nr(a,El,(i,t)=>[-i,t],e)}function gn(a,e){return nr(a,Al,(i,t)=>[i,-t],e)}function Wa(a,e){let i=a.height,t=a.width,n=new Array(i*t).fill(null);for(let r=0;r<a.height;r++)for(let s=0;s<a.width;s++){let o=a.tiles[r*a.width+s],c=r,l=a.width-1-s;n[l*i+c]=o?o.map(d=>rr(d,e)):null}return{width:i,height:t,tiles:n,label:a.label}}function Fa(a,e){let i=new Array(a.width*a.height).fill(null);for(let t=0;t<a.height;t++)for(let n=0;n<a.width;n++){let r=a.tiles[t*a.width+n],s=a.width-1-n;i[t*a.width+s]=r?r.map(o=>mn(o,e)):null}return{width:a.width,height:a.height,tiles:i,label:a.label}}function Za(a,e){let i=new Array(a.width*a.height).fill(null);for(let t=0;t<a.height;t++)for(let n=0;n<a.width;n++){let r=a.tiles[t*a.width+n],s=a.height-1-t;i[s*a.width+n]=r?r.map(o=>gn(o,e)):null}return{width:a.width,height:a.height,tiles:i,label:a.label}}function Bt(a){if(a===null)return"NULL";let e="";for(let i=0;i<a.length;i++){let t=a[i];if(i>0&&(e+=""),e+=t.kind+""+t.path,t.vars.length)for(let n=0;n<t.vars.length;n++)e+=""+t.vars[n].key+"="+t.vars[n].value}return e}function ir(a,e){if(a===e)return!0;if(a===null||e===null||a.length!==e.length)return!1;for(let i=0;i<a.length;i++){let t=a[i],n=e[i];if(t.path!==n.path||t.kind!==n.kind||t.vars.length!==n.vars.length)return!1;for(let r=0;r<t.vars.length;r++)if(t.vars[r].key!==n.vars[r].key||t.vars[r].value!==n.vars[r].value)return!1}return!0}function $a(a,e){let i=a.path,t=ft(e,i),n=ze(a,"dir")??t?.dir??2;return a.kind==="turf"?"turf":a.kind==="area"?"area":/^\/obj\/structure\/cable(?:\/|$)/.test(i)?"cable":/^\/obj\/machinery\/atmospherics\/(?:pipe|components|unary|binary|trinary)(?:\/|$)/.test(i)?`pipe:${yi(a,t)??ze(a,"piping_layer")??t?.piping_layer??2}`:/^\/obj\/structure\/disposalpipe(?:\/|$)/.test(i)?"disposalpipe":/^\/obj\/machinery\/door\/firedoor(?:\/|$)/.test(i)?"firedoor":/^\/obj\/machinery\/door(?:\/|$)/.test(i)?"door":/^\/obj\/(?:structure\/window|effect\/spawner\/structure\/window)(?:\/|$)/.test(i)?/fulltile|reinforced\/full|spawner\/structure\/window/.test(i)?"window:full":`window:${n}`:/^\/obj\/structure\/grille(?:\/|$)/.test(i)?"grille":/^\/obj\/structure\/lattice(?:\/|$)/.test(i)?"lattice":/^\/obj\/machinery\/light(?:\/|$)/.test(i)?`light:${n}`:/^\/obj\/machinery\/power\/apc(?:\/|$)/.test(i)?"apc":/^\/obj\/structure\/table(?:\/|$)/.test(i)?"table":/^\/obj\/structure\/chair(?:\/|$)/.test(i)?"chair":/^\/obj\/machinery\/computer(?:\/|$)/.test(i)?"computer":/^\/obj\/structure\/closet(?:\/|$)/.test(i)?"closet":/^\/obj\/effect\/turf_decal(?:\/|$)/.test(i)?`decal:${i}:${n}`:`exact:${i}:${n}`}function Si(a,e,i,t){let n=[],r=a,s=e,o=Math.abs(i-a),c=Math.abs(t-e),l=a<i?1:-1,d=e<t?1:-1,h=o-c;for(;n.push({x:r,y:s}),!(r===i&&s===t);){let p=2*h;p>-c&&(h-=c,r+=l),p<o&&(h+=o,s+=d)}return n}function vn(a,e,i,t,n){let r=Math.min(a,i),s=Math.max(a,i),o=Math.min(e,t),c=Math.max(e,t),l=[];for(let d=o;d<=c;d++)for(let h=r;h<=s;h++)(n||h===r||h===s||d===o||d===c)&&l.push({x:h,y:d});return l}function Ua(a,e,i,t,n=65536){if(!a.contains(e,i))return[];if(!t(a.getStack(e,i)))return[];let r=a.width*a.height,s=new Uint8Array(r),o=new Int32Array(Math.min(r,n+1)),c=new Int32Array(Math.min(r,n+1)),l=[],d=0,h=0,p=a.tileIndex(e,i);for(s[p]=1,o[h]=e,c[h]=i,h++;d<h&&l.length<n;){let b=o[d],v=c[d];d++,l.push({x:b,y:v});let w=[[b+1,v],[b-1,v],[b,v+1],[b,v-1]];for(let x=0;x<4;x++){let y=w[x][0],T=w[x][1];if(!a.contains(y,T))continue;let k=a.tileIndex(y,T);s[k]||t(a.getStack(y,T))&&(s[k]=1,h<o.length&&(o[h]=y,c[h]=T,h++))}}return l}function Ga(a){return a.replace(/(?:[._-]?z\d+|_level\d+)$/i,"")||a}function Ha(a){let i=(a[0]??"merged").split(/[\\/]/).at(-1)?.replace(/\.dmm$/i,"")??"merged",t=Ga(i);return a.length>1?`${t} (${a.length} files)`:i}function Na(a,e){let i=(a[0]??"").replace(/\\/g,"/"),t=i.lastIndexOf("/"),n=t>=0?i.slice(0,t):"_maps",s=(e?e.trim().replace(/[^\w.-]+/g,"_").replace(/^_+|_+$/g,""):Ga((t>=0?i.slice(t+1):i).replace(/\.dmm$/i,"")||"station"))||"station",o=s.endsWith("_merged")?"":"_merged";return`${n}/${s}${o}.dmm`}var Ze=class a{path=null;sha256=null;tgm=!0;width;height;z;zLevels;zSources;zNames;displayTitle;suggestedSavePath;revision=1;savedRevision=1;diffTiles;lintHighlights=new Map;searchHighlights=new Set;player;layers=new Map;originals=new Map;diffByZ=new Map;dirtyIndices=new Set;dirtyAll=!0;undoStack=[];redoStack=[];activeBatch=null;constructor(e,i,t=1,n=[t]){this.width=Math.max(1,Math.floor(e)),this.height=Math.max(1,Math.floor(i)),this.z=t,this.zLevels=n.length?[...n]:[t],this.diffTiles=new Set,this.diffByZ.set(t,this.diffTiles)}static createBlank(e=32,i=32,t=1,n="/turf/open/floor/iron",r="/area/space"){let s=Array.from({length:Math.max(1,Math.min(32,t))},(d,h)=>h+1),o=new a(e,i,1,s),c=[R(n),R(r)],l=o.width*o.height;for(let d of s){let h=new Array(l),p=new Array(l);for(let b=0;b<l;b++)h[b]=c,p[b]=c;o.layers.set(d,h),o.originals.set(d,p),o.diffByZ.set(d,new Set)}return o.diffTiles=o.diffByZ.get(1),o.dirtyAll=!0,o}static createStarterStation(){let t=new a(32,24,1,[1]),n=768,r=[R("/turf/open/space"),R("/area/space")],s=[R("/turf/open/floor/iron"),R("/area/station/hallway/primary")],o=[R("/turf/closed/wall"),R("/area/station/hallway/primary")],c=[R("/turf/open/floor/iron/white"),R("/area/station/medical/medbay")],l=[R("/turf/closed/wall"),R("/area/station/medical/medbay")],d=[R("/turf/open/floor/plating"),R("/area/station/engineering")],h=[R("/turf/open/floor/hazard"),R("/area/station/engineering")],p=[R("/turf/closed/wall"),R("/area/station/engineering")],b=[R("/turf/closed/wall/r_wall"),R("/area/station/command/bridge")],v=[R("/turf/open/floor/iron/dark"),R("/area/station/command/bridge")],w=S=>[R("/obj/structure/grille"),R("/obj/structure/window/reinforced/fulltile"),R("/turf/open/floor/plating"),R(S)],x=w("/area/station/hallway/primary"),y=w("/area/station/medical/medbay"),T=w("/area/station/command/bridge"),k=new Array(n).fill(r),M=(S,_,z)=>{k[(_-1)*32+(S-1)]=z},P=(S,_,...z)=>{let H=(_-1)*32+(S-1),D=k[H]??r;k[H]=[...z,...D]};for(let S=4;S<=21;S++)for(let _=4;_<=29;_++){if(_>=21){_===21||_===29||S===4||S===21?(S===4||S===21)&&_>=24&&_<=26||_===29&&S>=10&&S<=14?M(_,S,T):M(_,S,b):M(_,S,v);continue}if(_<=11&&S>=15){_===4||_===11||S===15||S===21?S===21&&(_===6||_===7)?M(_,S,y):M(_,S,l):M(_,S,c);continue}if(_<=11&&S<=10){M(_,S,_===4||_===11||S===4||S===10?p:d);continue}_===4||S===4||S===21?(S===4||S===21)&&_>=14&&_<=17?M(_,S,x):M(_,S,o):M(_,S,s)}M(8,9,h),M(6,7,h),M(4,12,[R("/obj/machinery/door/airlock/external",[{key:"dir",value:"4"}]),R("/turf/open/floor/plating"),R("/area/station/hallway/primary")]),M(8,15,[R("/obj/machinery/door/airlock/medical",[{key:"dir",value:"2"}]),...c]),M(8,10,[R("/obj/machinery/door/airlock/engineering",[{key:"dir",value:"2"}]),...d]),M(21,12,[R("/obj/machinery/door/airlock/command",[{key:"dir",value:"4"}]),...v]);let L=(S,_,z,H,D="segment")=>{P(S,_,R("/obj/structure/cable",[{key:"icon_state",value:z}]),R("/obj/machinery/atmospherics/pipe/smart/manifold4w/supply/hidden/layer4",[{key:"piping_layer",value:"4"},{key:"dir",value:String(H)}]),R("/obj/machinery/atmospherics/pipe/smart/manifold4w/scrubbers/hidden/layer2",[{key:"piping_layer",value:"2"},{key:"dir",value:String(H)}]),R(`/obj/structure/disposalpipe/${D}`,[{key:"dir",value:String(H)}]))};P(6,6,R("/obj/machinery/power/terminal",[{key:"dir",value:"8"}]),R("/obj/structure/cable",[{key:"icon_state",value:"0-4"}])),L(7,6,"4-8",4),L(8,6,"1-8",9);for(let S=7;S<=11;S++)L(8,S,"1-2",2);L(8,12,"2-4",6);for(let S=9;S<=25;S++)L(S,12,"4-8",4);return L(26,12,"0-8",4,"trunk"),P(5,19,R("/obj/structure/bed")),P(5,17,R("/obj/structure/bed")),P(9,20,R("/obj/machinery/computer/med_data",[{key:"dir",value:"2"}])),P(9,19,R("/obj/structure/chair/office",[{key:"dir",value:"1"}])),P(10,20,R("/obj/structure/closet/medical")),P(7,20,R("/obj/machinery/light",[{key:"dir",value:"1"}])),P(6,16,R("/obj/machinery/atmospherics/components/unary/vent_pump/on/layer4",[{key:"dir",value:"2"}])),P(5,9,R("/obj/machinery/power/apc",[{key:"dir",value:"1"}])),P(6,9,R("/obj/structure/closet/engineering")),P(9,9,R("/obj/machinery/light",[{key:"dir",value:"1"}])),P(5,8,R("/obj/machinery/computer/power",[{key:"dir",value:"4"}])),P(6,8,R("/obj/structure/chair",[{key:"dir",value:"8"}])),P(5,6,R("/obj/machinery/power/smes/engineering")),P(10,6,R("/obj/structure/closet/crate")),P(5,12,R("/obj/effect/turf_decal",[{key:"dir",value:"8"}])),P(20,12,R("/obj/effect/turf_decal/tile/blue",[{key:"dir",value:"4"}])),P(15,12,R("/obj/effect/landmark/start")),P(6,14,R("/obj/machinery/light",[{key:"dir",value:"1"}])),P(12,20,R("/obj/machinery/vending")),P(13,20,R("/obj/machinery/disposal/bin")),P(15,20,R("/obj/machinery/light",[{key:"dir",value:"1"}])),P(18,20,R("/obj/machinery/power/apc",[{key:"dir",value:"1"}])),P(19,20,R("/obj/machinery/light",[{key:"dir",value:"1"}])),P(14,16,R("/obj/structure/table")),P(15,16,R("/obj/structure/table")),P(16,16,R("/obj/structure/table")),P(14,15,R("/obj/structure/chair",[{key:"dir",value:"1"}])),P(16,15,R("/obj/structure/chair",[{key:"dir",value:"1"}])),P(15,17,R("/obj/structure/chair",[{key:"dir",value:"2"}])),P(15,7,R("/obj/structure/table")),P(16,7,R("/obj/structure/table")),P(15,6,R("/obj/structure/chair",[{key:"dir",value:"1"}])),P(12,5,R("/obj/structure/closet")),P(13,5,R("/obj/structure/closet")),P(15,5,R("/obj/machinery/light",[{key:"dir",value:"2"}])),P(19,5,R("/obj/machinery/light",[{key:"dir",value:"2"}])),P(24,16,R("/obj/machinery/computer/communications",[{key:"dir",value:"2"}])),P(25,16,R("/obj/machinery/computer/crew",[{key:"dir",value:"2"}])),P(26,16,R("/obj/machinery/computer/security",[{key:"dir",value:"2"}])),P(24,15,R("/obj/structure/chair/office",[{key:"dir",value:"1"}])),P(25,15,R("/obj/structure/chair/office",[{key:"dir",value:"1"}])),P(26,15,R("/obj/structure/chair/office",[{key:"dir",value:"1"}])),P(25,13,R("/mob/living/carbon/human",[{key:"dir",value:"2"}])),P(24,8,R("/obj/structure/table")),P(25,8,R("/obj/structure/table")),P(26,8,R("/obj/structure/table")),P(25,9,R("/obj/structure/chair/office",[{key:"dir",value:"2"}])),P(22,19,R("/obj/structure/closet/command")),P(22,18,R("/obj/structure/closet")),P(22,6,R("/obj/structure/closet/security")),P(23,20,R("/obj/machinery/power/apc",[{key:"dir",value:"1"}])),P(25,20,R("/obj/machinery/light",[{key:"dir",value:"1"}])),P(25,5,R("/obj/machinery/light",[{key:"dir",value:"2"}])),P(26,10,R("/obj/machinery/atmospherics/components/unary/vent_scrubber/on/layer2",[{key:"dir",value:"1"}])),t.layers.set(1,k),t.originals.set(1,k.slice()),t.diffByZ.set(1,new Set),t.diffTiles=t.diffByZ.get(1),t.savedRevision=t.revision,t.dirtyAll=!0,t}static fromFullMap(e){let i=e.z_levels?.length?[...e.z_levels]:[e.z||1],t=new a(e.width,e.height,e.z||i[0],i);return t.path=e.path,t.sha256=e.sha256,t.tgm=e.tgm,t.loadZLevel(e),t.savedRevision=t.revision,t}static fromMergedMap(e,i,t){let n=e.z_levels?.length?[...e.z_levels]:[1],r=new a(e.width,e.height,1,n);if(r.tgm=!0,r.loadZLevelPadded(e.first_layer,1,!0),t&&t.length>0&&(r.zNames=new Map,t.forEach((s,o)=>{s&&s.trim()&&r.zNames.set(o+1,s.trim())})),e.saved_path&&e.sha256)r.path=e.saved_path,r.sha256=e.sha256,r.zSources=void 0,r.displayTitle=void 0,r.suggestedSavePath=e.saved_path;else{r.path=null,r.sha256=null,r.zSources=new Map;for(let o of e.sources)r.zSources.set(o.z,{path:o.path,sourceZ:o.source_z});let s=Array.from(new Set(e.sources.map(o=>o.path)));r.displayTitle=i?.trim()||Ha(s),r.suggestedSavePath=Na(s,i)}return r.savedRevision=r.revision,r.dirtyAll=!0,r}static mergeParsedMaps(e){if(!e.length)throw new Error("mergeParsedMaps requires at least one .dmm map");let i=[],t=1,n=1;for(let o of e){let c=hn(o.text,o.name);for(let l of c)t=Math.max(t,l.width),n=Math.max(n,l.height),i.push(l)}let r=i.map((o,c)=>c+1),s=new a(t,n,1,r);s.path=null,s.sha256=null,s.tgm=!0,s.displayTitle=Ha(e.map(o=>o.name)),s.suggestedSavePath=Na(e.map(o=>o.name));for(let o=0;o<i.length;o++)s.loadZLevelPadded(i[o],o+1,o===0);return s.switchZ(1),s.savedRevision=s.revision,s.dirtyAll=!0,s}get isMerged(){return!!(this.zSources&&this.zSources.size>0)}loadZLevel(e,i){let t=i?.switchTo??!0,n=i?.targetZ??(e.z||1);this.layers.size===0?(this.path=e.path,this.sha256=e.sha256,this.tgm=e.tgm,this.width=e.width,this.height=e.height,e.z_levels?.length&&(this.zLevels=[...e.z_levels])):e.z_levels?.length&&!this.zSources&&(this.zLevels=[...e.z_levels]);let s=new Map;for(let[p,b]of Object.entries(e.dictionary)){let v=b.map(w=>({kind:w.kind||Ae(w.path),path:w.path,vars:w.vars?w.vars.map(x=>({key:x.key,value:x.value})):[]}));s.set(p,v)}let o=this.width*this.height,c=new Array(o).fill(null),l=new Array(o).fill(null),d=e.keys;if(e.width===this.width&&e.height===this.height)for(let p=0;p<o;p++){let b=d[p],v=b!=null?s.get(b)??null:null;c[p]=v,l[p]=v}else{let p=Math.min(e.width,this.width),b=Math.min(e.height,this.height);for(let v=1;v<=b;v++){let w=(v-1)*e.width,x=(v-1)*this.width;for(let y=1;y<=p;y++){let T=d[w+(y-1)],k=T!=null?s.get(T)??null:null;c[x+(y-1)]=k,l[x+(y-1)]=k}}}this.layers.set(n,c),this.originals.set(n,l),this.zLevels.includes(n)||(this.zLevels=[...this.zLevels,n].sort((p,b)=>p-b));let h=new Set;this.diffByZ.set(n,h),t&&(this.z=n,this.diffTiles=h),this.dirtyAll=!0,this.dirtyIndices.clear(),this.revision++}loadZLevelPadded(e,i,t=!0){let n=new Map;for(let[b,v]of Object.entries(e.dictionary)){let w=v.map(x=>({kind:x.kind||Ae(x.path),path:x.path,vars:x.vars?x.vars.map(y=>({key:y.key,value:y.value})):[]}));n.set(b,w)}let r=[R("/turf/open/space"),R("/area/space")],s=this.width*this.height,o=new Array(s).fill(r),c=new Array(s).fill(r),l=Math.min(e.width,this.width),d=Math.min(e.height,this.height),h=e.keys;for(let b=1;b<=d;b++){let v=(b-1)*e.width,w=(b-1)*this.width;for(let x=1;x<=l;x++){let y=h[v+(x-1)],T=y!=null?n.get(y)??r:r;o[w+(x-1)]=T,c[w+(x-1)]=T}}this.layers.set(i,o),this.originals.set(i,c),this.zLevels.includes(i)||(this.zLevels=[...this.zLevels,i].sort((b,v)=>b-v));let p=new Set;this.diffByZ.set(i,p),t&&(this.z=i,this.diffTiles=p),this.dirtyAll=!0,this.dirtyIndices.clear(),this.revision++}hasZLoaded(e){return this.layers.has(e)}hasOpenspaceTurf(e=this.z){let i=this.layers.get(e);if(!i)return!1;let t=new Set;for(let n=0;n<i.length;n++){let r=i[n];if(!(!r||t.has(r))){t.add(r);for(let s=0;s<r.length;s++){let o=r[s];if((o.kind==="turf"||o.path.startsWith("/turf"))&&(o.path==="/turf/open/openspace"||o.path.startsWith("/turf/open/openspace/")))return!0}}}return!1}switchZ(e){if(!this.layers.has(e))return!1;if(this.z===e)return!0;this.z=e;let i=this.diffByZ.get(e);return i||(i=new Set,this.diffByZ.set(e,i)),this.diffTiles=i,this.dirtyAll=!0,this.dirtyIndices.clear(),this.revision++,!0}contains(e,i){return e>=1&&e<=this.width&&i>=1&&i<=this.height}tileIndex(e,i){return(i-1)*this.width+(e-1)}tileCoords(e){return{x:e%this.width+1,y:Math.floor(e/this.width)+1}}getStack(e,i,t=this.z){if(!this.contains(e,i))return null;let n=this.layers.get(t);return n?n[(i-1)*this.width+(e-1)]??null:null}getOriginalStack(e,i,t=this.z){if(!this.contains(e,i))return null;let n=this.originals.get(t);return n?n[(i-1)*this.width+(e-1)]??null:null}consumeDirty(){if(this.dirtyAll)return this.dirtyAll=!1,this.dirtyIndices.clear(),"all";if(this.dirtyIndices.size===0)return this.dirtyIndices;let e=new Set(this.dirtyIndices);return this.dirtyIndices.clear(),e}markAllDirty(){this.dirtyAll=!0,this.dirtyIndices.clear()}get totalChangedTiles(){let e=0;for(let i of this.diffByZ.values())e+=i.size;return e}get dirty(){return this.totalChangedTiles>0}get canUndo(){return this.undoStack.length>0}get canRedo(){return this.redoStack.length>0}beginBatch(e){if(this.activeBatch){this.activeBatch.depth++;return}this.activeBatch={label:e,depth:1,byKey:new Map}}commitBatch(){if(!this.activeBatch||(this.activeBatch.depth--,this.activeBatch.depth>0))return;let e=this.activeBatch;this.activeBatch=null;let i=[];for(let t of e.byKey.values())ir(t.before,t.after)||i.push(t);i.length&&(this.undoStack.push({label:e.label,entries:i}),this.undoStack.length>_l&&this.undoStack.shift(),this.redoStack.length=0)}abortBatch(){if(!this.activeBatch)return;let e=this.activeBatch;this.activeBatch=null;for(let i of e.byKey.values())this.applyDirect(i.z,i.idx,i.before)}applyDirect(e,i,t){let n=this.layers.get(e);if(!n)return;n[i]=t;let r=this.originals.get(e)?.[i]??null,s=this.diffByZ.get(e);s||(s=new Set,this.diffByZ.set(e,s)),ir(t,r)?s.delete(i):s.add(i),e===this.z&&(this.diffTiles=s,this.dirtyAll||this.dirtyIndices.add(i)),this.revision++}setTileStack(e,i,t,n=this.z){if(!this.contains(e,i))return!1;let r=this.layers.get(n);if(!r)return!1;let s=this.tileIndex(e,i),o=r[s]??null,c=je(t);if(ir(o,c))return!1;let l=!this.activeBatch;l&&this.beginBatch("edit");let d=`${n}:${s}`,h=this.activeBatch.byKey.get(d);return h?h.after=c:this.activeBatch.byKey.set(d,{z:n,idx:s,before:je(o),after:c}),this.applyDirect(n,s,c),l&&this.commitBatch(),!0}paintPrefab(e,i,t,n="replace_same",r,s){if(!this.contains(e,i))return!1;let o=this.getStack(e,i);if(o===null)return!1;let c=te(t);c.kind=c.kind||Ae(c.path);let l=ft(r,c.path);if(s&&Pt(c,s,l))return!1;let d=o.map(te);if(c.kind==="area"){let p=d.findIndex(b=>b.kind==="area");return p>=0?d[p]=c:d.push(c),this.setTileStack(e,i,d)}if(c.kind==="turf"){let p=d.findIndex(b=>b.kind==="turf");if(p>=0)d[p]=c;else{let b=d.findIndex(v=>v.kind==="area");b>=0?d.splice(b,0,c):d.push(c)}return this.setTileStack(e,i,d)}if(n==="replace_layer"){let p=ut(c,l);for(let b=d.length-1;b>=0;b--){if(d[b].kind==="turf"||d[b].kind==="area")continue;let v=ft(r,d[b].path);ut(d[b],v)===p&&(!s||!Pt(d[b],s,v))&&d.splice(b,1)}}else if(n==="replace_same"){let p=$a(c,r),b=!1;for(let v=d.length-1;v>=0;v--){if(d[v].kind==="turf"||d[v].kind==="area")continue;let w=ft(r,d[v].path);if(!(s&&Pt(d[v],s,w))&&$a(d[v],r)===p){d[v]=c,b=!0;break}}if(b)return this.setTileStack(e,i,d)}let h=d.findIndex(p=>p.kind==="turf"||p.kind==="area");return h>=0?d.splice(h,0,c):d.push(c),this.setTileStack(e,i,d)}eraseTopVisible(e,i,t,n,r="/turf/open/space"){let s=this.getStack(e,i);if(!s||s.length===0)return!1;let o=s.map(te);for(let l=o.length-1;l>=0;l--){let d=o[l];if(d.kind==="turf"||d.kind==="area")continue;let h=ft(n,d.path);if(pt(d,t,h)&&!Pt(d,t,h))return o.splice(l,1),this.setTileStack(e,i,o)}let c=o.findIndex(l=>l.kind==="turf");if(c>=0){let l=o[c],d=ft(n,l.path);if(pt(l,t,d)&&!Pt(l,t,d)&&l.path!==r)return o[c]=R(r),this.setTileStack(e,i,o)}return!1}eraseCategory(e,i,t,n,r="/turf/open/space"){let s=this.getStack(e,i);if(!s)return!1;let o=s.map(te),c=!1;if(t==="turf"){let l=o.findIndex(d=>d.kind==="turf");l>=0&&o[l].path!==r&&(o[l]=R(r),c=!0)}else if(t==="area"){let l=o.findIndex(d=>d.kind==="area");l>=0&&o[l].path!=="/area/space"&&(o[l]=R("/area/space"),c=!0)}else for(let l=o.length-1;l>=0;l--){let d=o[l];d.kind==="turf"||d.kind==="area"||ut(d,ft(n,d.path))===t&&(o.splice(l,1),c=!0)}return c?this.setTileStack(e,i,o):!1}eraseRect(e,i,t,n,r,s){let o=Math.max(1,Math.min(e,t)),c=Math.min(this.width,Math.max(e,t)),l=Math.max(1,Math.min(i,n)),d=Math.min(this.height,Math.max(i,n)),h=0;this.beginBatch("erase_rect");for(let p=l;p<=d;p++)for(let b=o;b<=c;b++)this.eraseTopVisible(b,p,r,s)&&h++;return this.commitBatch(),h}mutateVar(e,i,t,n,r){let s=this.getStack(e,i);if(!s||t<0||t>=s.length)return!1;let o=s.map(te);return o[t]=Be(o[t],n,r),this.setTileStack(e,i,o)}replaceStackItemPath(e,i,t,n){let r=this.getStack(e,i);if(!r||t<0||t>=r.length)return!1;let s=r.map(te);return s[t]={...s[t],kind:Ae(n),path:n},this.setTileStack(e,i,s)}reorderStack(e,i,t,n){let r=this.getStack(e,i);if(!r||t<0||t>=r.length||n<0||n>=r.length||t===n)return!1;let s=r.map(te),[o]=s.splice(t,1);return s.splice(n,0,o),this.setTileStack(e,i,s)}deleteStackItem(e,i,t){let n=this.getStack(e,i);if(!n||t<0||t>=n.length)return!1;let r=n[t];if(r.kind==="turf"&&n.filter(o=>o.kind==="turf").length<=1||r.kind==="area"&&n.filter(o=>o.kind==="area").length<=1)return!1;let s=n.map(te);return s.splice(t,1),this.setTileStack(e,i,s)}duplicateStackItem(e,i,t){let n=this.getStack(e,i);if(!n||t<0||t>=n.length)return!1;let r=n[t];if(r.kind==="turf"||r.kind==="area")return!1;let s=n.map(te);return s.splice(t+1,0,te(r)),this.setTileStack(e,i,s)}addStackItem(e,i,t){return this.paintPrefab(e,i,t,"add")}sanitizePrefab(e,i,t,n){let r=this.getStack(e,i);if(!r||t<0||t>=r.length)return 0;let s=r[t],o=s.vars.filter(d=>{let h=n[d.key];return h===void 0?!0:d.value.trim()!==h.trim()}),c=s.vars.length-o.length;if(c<=0)return 0;let l=r.map(te);return l[t].vars=o.map(d=>({key:d.key,value:d.value})),this.setTileStack(e,i,l),c}sanitizeTile(e,i,t){let n=this.getStack(e,i);if(!n)return 0;let r=0,s=n.map(o=>{let c=t(o.path);if(!c||!o.vars.length)return te(o);let l=o.vars.filter(d=>{let h=c[d.key];return h===void 0||d.value.trim()!==h.trim()});return r+=o.vars.length-l.length,{kind:o.kind,path:o.path,vars:l.map(d=>({key:d.key,value:d.value}))}});return r>0&&this.setTileStack(e,i,s),r}undo(){this.activeBatch&&this.commitBatch();let e=this.undoStack.pop();if(!e)return!1;for(let i=e.entries.length-1;i>=0;i--){let t=e.entries[i];this.applyDirect(t.z,t.idx,je(t.before))}return this.redoStack.push(e),!0}redo(){this.activeBatch&&this.commitBatch();let e=this.redoStack.pop();if(!e)return!1;for(let i=0;i<e.entries.length;i++){let t=e.entries[i];this.applyDirect(t.z,t.idx,je(t.after))}return this.undoStack.push(e),!0}copyRegion(e,i,t,n){let r=Math.max(1,Math.min(e,t)),s=Math.min(this.width,Math.max(e,t)),o=Math.max(1,Math.min(i,n)),c=Math.min(this.height,Math.max(i,n)),l=Math.max(1,s-r+1),d=Math.max(1,c-o+1),h=new Array(l*d).fill(null);for(let p=0;p<d;p++)for(let b=0;b<l;b++)h[p*l+b]=je(this.getStack(r+b,o+p));return{width:l,height:d,tiles:h,label:`${l}×${d} (${r},${o})`}}pasteBlock(e,i,t,n="replace",r){let s=0;this.beginBatch("paste");for(let o=0;o<t.height;o++)for(let c=0;c<t.width;c++){let l=e+c,d=i+o;if(!this.contains(l,d))continue;let h=t.tiles[o*t.width+c];if(h)if(n==="replace")this.setTileStack(l,d,h)&&s++;else{let p=!1;for(let b of h)b.kind!=="area"&&(b.kind==="turf"&&b.path.includes("/space")||this.paintPrefab(l,d,b,"replace_same",r)&&(p=!0));p&&s++}}return this.commitBatch(),s}pickTopVisible(e,i,t,n){let r=this.getStack(e,i);if(!r)return null;for(let o=r.length-1;o>=0;o--){let c=r[o];if(c.kind!=="area"&&pt(c,t,ft(n,c.path)))return te(c)}let s=r.find(o=>o.kind==="turf");return s?te(s):r[0]?te(r[0]):null}buildDiffEdits(e=!0){let i=new Map,t=[];for(let[n,r]of this.diffByZ.entries()){let s=this.layers.get(n);if(!(!s||r.size===0))for(let o of r){let c=s[o];if(!c)continue;let{x:l,y:d}=this.tileCoords(o);if(!e){t.push({x:l,y:d,z:n,stack:c.map(te)});continue}let h=Bt(c),p=i.get(h);p?(p.repeat??=[],p.repeat.push([l,d,n])):i.set(h,{x:l,y:d,z:n,stack:c.map(te)})}}return e?Array.from(i.values()):t}buildAllEdits(){let e=new Map;for(let[i,t]of this.layers.entries())for(let n=0;n<t.length;n++){let r=t[n];if(!r)continue;let{x:s,y:o}=this.tileCoords(n),c=Bt(r),l=e.get(c);l?(l.repeat??=[],l.repeat.push([s,o,i])):e.set(c,{x:s,y:o,z:i,stack:r.map(te)})}return Array.from(e.values())}buildSavePayload(e){if(!this.path||!this.sha256)throw new Error("Cannot save in-place: map has no workspace path or sha256");return{path:this.path,sha256:this.sha256,edits:this.buildDiffEdits(e?.groupRepeats??!0),...e?.sanitize!==void 0&&{sanitize:e.sanitize},...e?.pruneUnusedKeys!==void 0&&{prune_unused_keys:e.pruneUnusedKeys},...e?.dme&&{dme:e.dme}}}buildExportFullPayload(e){return this.path&&this.sha256?this.buildSavePayload(e):{width:this.width,height:this.height,edits:this.buildAllEdits(),...e?.sanitize!==void 0&&{sanitize:e.sanitize},...e?.pruneUnusedKeys!==void 0&&{prune_unused_keys:e.pruneUnusedKeys},...e?.dme&&{dme:e.dme}}}serializeTgm(){return this.exportToTgmString()}exportToTgmString(){let e="abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ",i=e.length,t=T=>{if(!T.vars||T.vars.length===0)return T.path;let k=T.vars.map(M=>`	${M.key} = ${M.value}`).join(`;
`);return`${T.path}{
${k}
	}`},n=[R("/turf/open/space"),R("/area/space")],r=new Map,s=[],o=this.getLoadedZLevels(),c=[],l=new Set,d=!1;for(let T of o){let k=this.layers.get(T);if(k)for(let M=0;M<k.length;M++){let P=k[M];if(!P){d=!0;continue}let L=Bt(P);l.has(L)||(l.add(L),c.push({canonical:L,stack:P}))}}if(d||c.length===0){let T=Bt(n);l.has(T)||(l.add(T),c.push({canonical:T,stack:n}))}let h=1,p=i;for(;p<Math.max(1,c.length);)h++,p*=i;let b=T=>{let k=T,M="";for(let P=0;P<h;P++)M=e[k%i]+M,k=Math.floor(k/i);return M};c.forEach(({canonical:T,stack:k},M)=>{let P=b(M);r.set(T,P),s.push({key:P,stack:k})});let v=["//MAP CONVERTED BY dmm2tgm.py THIS HEADER COMMENT PREVENTS RECONVERSION, DO NOT REMOVE"];for(let T of s)v.push(`"${T.key}" = (`),T.stack.forEach((k,M)=>{let P=M<T.stack.length-1?",":")";v.push(`${t(k)}${P}`)});v.push("");let w=r.get(Bt(n))??s[0]?.key??b(0),y=this.width*this.height*o.length<=2e6;for(let T of o){let k=this.layers.get(T);if(k)if(y)for(let M=1;M<=this.width;M++){v.push(`(${M},1,${T}) = {"`);for(let P=this.height;P>=1;P--){let L=k[this.tileIndex(M,P)],S=L?r.get(Bt(L))??w:w;v.push(S)}v.push('"}')}else{v.push(`(1,1,${T}) = {"`);for(let M=this.height;M>=1;M--){let P="";for(let L=1;L<=this.width;L++){let S=k[this.tileIndex(L,M)];P+=S?r.get(Bt(S))??w:w}v.push(P)}v.push('"}')}}return v.join(`
`)+`
`}markSaved(e){e&&(this.sha256=e);for(let[i,t]of this.diffByZ.entries()){let n=this.layers.get(i),r=this.originals.get(i);if(n&&r)for(let s of t)r[s]=je(n[s]);t.clear()}this.savedRevision=this.revision,this.dirtyAll=!0}collectAllPaths(){let e=new Set,i=new Set;for(let t of this.layers.values())for(let n=0;n<t.length;n++){let r=t[n];if(!(!r||e.has(r))){e.add(r);for(let s=0;s<r.length;s++)i.add(r[s].path)}}return i}getLoadedZLevels(){return Array.from(this.layers.keys()).sort((e,i)=>e-i)}toDraftSnapshot(){return{format:"dmrun-world-doc-v2",path:this.path,sha256:this.sha256,width:this.width,height:this.height,z:this.z,z_levels:[...this.zLevels],edits:this.path&&this.sha256&&!this.zSources?this.buildDiffEdits(!0):this.buildAllEdits(),updated_at:Date.now()}}applyDraftSnapshot(e){if(e.format!=="dmrun-world-doc-v2")throw new Error("Unsupported draft format");let i=0;this.beginBatch("restore_draft");for(let t of e.edits)if(this.hasZLoaded(t.z)&&this.setTileStack(t.x,t.y,t.stack,t.z)&&i++,t.repeat)for(let[n,r,s]of t.repeat)this.hasZLoaded(s)&&this.setTileStack(n,r,t.stack,s)&&i++;return this.commitBatch(),i}};var yn=1,Rl=2,qa=4,Dl=8,Il=16,Ya=1,Ka=2,Ja=4,Qa=8,es=16,ts=32,is=64,ns=128,zl=/\/(wall|r_wall|table|window|grille|carpet|catwalk|shuttle|mineral|sandstone|cult|wood|titanium|plastitanium|abductor|clockwork|lattice|railing)(\/|$)/i,Bl=/^(.+)-(\d+)$/,Vl=/^\/turf\/closed\/wall(\/|$)/i,jl=/^\/obj\/(machinery\/door\/airlock|structure\/window\/(reinforced\/)?fulltile|effect\/spawner\/structure\/window)(\/|$)/i;function rs(a,e){let i=ei(a,e);if(i)return i;if(!a||a.type_count===0)return ba(e)}function ar(a,e){if(a.vars?.length)for(let i=a.vars.length-1;i>=0;i--){let t=a.vars[i];if(t.key===e){let n=t.value.trim();return!n||n==="null"?"":n.length>=2&&(n.startsWith('"')&&n.endsWith('"')||n.startsWith("'")&&n.endsWith("'"))?n.slice(1,-1):n}}}function Xa(a,e){if(a.vars?.length)for(let i=a.vars.length-1;i>=0;i--){let t=a.vars[i];if(t.key===e){let n=Number(t.value.trim());return Number.isFinite(n)?n:void 0}}}function Ol(a,e){let i=Xa(a,"smoothing_flags");if(i!==void 0)return i|0;if(e?.smoothing_flags)return e.smoothing_flags|0;let t=Xa(a,"smooth");if(t&&t>0){let r=yn;return t&4&&(r|=Rl),t&8&&(r|=qa),r}let n=ar(a,"icon_state")??e?.icon_state??"";return e?.base_icon_state&&n===`${e.base_icon_state}-0`||n.endsWith("-0")&&zl.test(a.path||"")?yn:0}function $l(a,e){let i=ar(a,"base_icon_state");if(i)return i;if(e?.base_icon_state)return e.base_icon_state;let t=ar(a,"icon_state")??e?.icon_state??"";if(!t)return"";let n=Bl.exec(t);return n?n[1]:t}function sr(a){let i=(a.startsWith("/")?a.slice(1):a).split("/");return i.length>=4&&i[0]==="turf"&&i[1]==="open"&&i[2]==="floor"?"/"+i.slice(0,4).join("/"):"/"+i.slice(0,Math.min(3,i.length)).join("/")}function Hl(a,e,i){let t=i?.smoothing_groups,n=e.path||"";for(let r=0;r<a.length;r++){let s=a[r];if(s&&(t&&t.length>0&&t.includes(s)||s.charCodeAt(0)===47&&(n===s||n.startsWith(s+"/"))))return!0}return!1}function Nl(a,e,i,t,n,r,s){if(r.kind==="area"||r.path.startsWith("/area"))return!1;let o=e?.can_smooth_with,c=e?.smoothing_groups;if(o&&o.length>0)return!!(Hl(o,r,s)||!s&&r.path===a.path);if(c&&c.length>0){let l=s?.smoothing_groups;if(l&&l.length>0){for(let d=0;d<c.length;d++)if(l.includes(c[d]))return!0;return!1}if(s)return!1}return!!(r.path===a.path||r.kind===a.kind&&sr(r.path)===i||(n&Dl)!==0&&sr(r.path)===i||t&&jl.test(r.path))}function Wl(a,e,i,t,n,r,s){let o=(r&qa)!==0,c=sr(t.path||""),l=Vl.test(t.path||""),d=(x,y)=>{if(x<1||x>a.width||y<1||y>a.height)return o;let T=a.getStack(x,y);if(!T||T.length===0)return!1;for(let k=0;k<T.length;k++){let M=T[k];if(M.kind==="area")continue;let P=rs(s,M.path);if(Nl(t,n,c,l,r,M,P))return!0}return!1},h=d(e,i+1),p=d(e,i-1),b=d(e+1,i),v=d(e-1,i),w=(h?Ya:0)|(p?Ka:0)|(b?Ja:0)|(v?Qa:0);return h&&b&&d(e+1,i+1)&&(w|=es),h&&v&&d(e-1,i+1)&&(w|=ts),p&&b&&d(e+1,i-1)&&(w|=is),p&&v&&d(e-1,i-1)&&(w|=ns),w}function Fl(a){let e=(a&Ya)!==0,i=(a&Ka)!==0,t=(a&Ja)!==0,n=(a&Qa)!==0,r=(a&es)!==0,s=(a&ts)!==0,o=(a&is)!==0,c=(a&ns)!==0;return[{state:e&&n?s?"1-f":"1-nw":e?"1-n":n?"1-w":"1-i",dir:2},{state:e&&t?r?"2-f":"2-ne":e?"2-n":t?"2-e":"2-i",dir:2},{state:i&&n?c?"3-f":"3-sw":i?"3-s":n?"3-w":"3-i",dir:2},{state:i&&t?o?"4-f":"4-se":i?"4-s":t?"4-e":"4-i",dir:2}]}function as(a,e,i,t,n){if(t.kind==="area"||t.kind==="mob")return;let r=rs(n,t.path),s=Ol(t,r);if(s===0)return;let o=Wl(a,e,i,t,r,s,n);if((s&Il)!==0&&(s&yn)===0)return Fl(o);let c=$l(t,r);if(c)return[{state:`${c}-${o}`,dir:2}]}var Pi=8,Mi=16,or=8192,Zl=/^(.+)-(\d+)$/,Ul=`#version 300 es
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
`,Gl=`#version 300 es
precision highp float;
precision highp int;
precision highp sampler2D;

in vec2 v_uv;
in vec4 v_color;
flat in int v_texSlot;

uniform sampler2D u_tex[${Pi}];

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
`;function lr(a){let e=Math.round(Math.max(0,Math.min(1,a[0]))*255),i=Math.round(Math.max(0,Math.min(1,a[1]))*255),t=Math.round(Math.max(0,Math.min(1,a[2]))*255),n=Math.max(0,Math.min(1,a[3]));return`rgba(${e},${i},${t},${n})`}function Xl(a){return typeof HTMLImageElement<"u"&&a instanceof HTMLImageElement?{w:a.naturalWidth||a.width||1,h:a.naturalHeight||a.height||1}:{w:a.width||1,h:a.height||1}}function ql(a){let e=a.replace(/^\/area\/?/,"");if(!e)return"area";let i=e.split("/");return i.length<=2?i.join("/"):i.slice(-2).join("/")}function ur(a){return a==="/area/space"||a.startsWith("/area/space/")||a==="/area/template_noop"}function cs(a){return a==="/turf/open/openspace"||a.startsWith("/turf/open/openspace/")}function ss(a){if(!a)return!1;for(let e=0;e<a.length;e++){let i=a[e];if((i.kind==="turf"||i.path.startsWith("/turf"))&&cs(i.path))return!0}return!1}function cr(a,e){return[a[0]*e[0],a[1]*e[1],a[2]*e[2],a[3]]}var Yl=[.68,.72,.8],Kl=[.48,.52,.62];function os(a){switch(a){case"area":return 1;case"turf":return 2;case"decals":return 2.04;case"disposals":return 2.35;case"pipes":return 2.4;case"cables":return 2.44;case"objects":return 3;case"mobs":return 4;case"helpers":return 10}}function dr(a){switch(a){case"turf":return{w:32,h:32,ox:0,oy:0};case"decals":return{w:28,h:28,ox:2,oy:2};case"cables":return{w:12,h:12,ox:4,oy:10};case"pipes":return{w:12,h:12,ox:16,oy:10};case"disposals":return{w:14,h:14,ox:9,oy:9};case"helpers":return{w:12,h:12,ox:18,oy:18};case"mobs":return{w:20,h:24,ox:6,oy:4};default:return{w:22,h:22,ox:5,oy:5}}}function Jl(a){switch(a){case"pick":return[.24,.96,.52,.96];case"delete":return[1,.3,.36,.96];case"select":return[1,.78,.26,.96];default:return[1,1,1,.62]}}function Ql(a){switch(a){case"error":return[.96,.24,.3,.95];case"warning":return[.98,.72,.16,.95];case"info":return[.24,.84,.98,.92]}}function ls(a){if(!a||a.length===0)return[8,15,28,255];let e="",i="",t=!1,n=!1,r=!1,s=!1,o=!1,c=!1,l=!1,d=!1,h=!1,p=!1;for(let x=0;x<a.length;x++){let y=a[x],T=y.path||"",k=T.toLowerCase();if(y.kind==="area"||k.startsWith("/area")){e=T;continue}if(y.kind==="turf"||k.startsWith("/turf")){i=k,k.includes("space")||k.includes("openspace")||k.includes("open_space")?l=!0:k.includes("r_wall")||k.includes("reinforced")?(n=!0,t=!0):k.includes("wall")||k.includes("/closed/")?t=!0:k.includes("lava")?d=!0:k.includes("water")||k.includes("chasm")?h=!0:k.includes("plating")&&(p=!0);continue}if(y.kind==="mob"){c=!0;continue}k.includes("window")||k.includes("grille")?r=!0:k.includes("door")||k.includes("airlock")?s=!0:!k.includes("effect/")&&!k.includes("cable")&&!k.includes("pipe")&&(o=!0)}let b=52,v=66,w=86;if(n?(b=182,v=198,w=216):t?(b=142,v=162,w=186):s?(b=222,v=172,w=74):r?(b=88,v=192,w=236):d?(b=228,v=78,w=34):h?(b=34,v=82,w=138):l||!i?(b=10,v=18,w=34):p?(b=44,v=52,w=64):c?(b=96,v=220,w=140):o&&(b=84,v=108,w=134),e&&!l&&!t&&!s&&!r&&!ur(e)){let x=ti(e,1),y=.24;b=Math.round(b*(1-y)+x[0]*255*y),v=Math.round(v*(1-y)+x[1]*255*y),w=Math.round(w*(1-y)+x[2]*255*y)}return[b,v,w,255]}var wn=class{constructor(e,i){this._canvas=e;this._atlas=i;this.initWebGL2()?this.backend="webgl2":(this.backend="canvas2d",this.ctx2d=this._canvas.getContext("2d")),typeof i?.onEvict=="function"&&(this.unsubscribeEvict=i.onEvict(t=>this.deleteTextureForSource(t))),this.backend==="webgl2"&&typeof e.addEventListener=="function"&&(this.onContextLostBound=t=>{t.preventDefault(),this.contextLost=!0},this.onContextRestoredBound=()=>{this.contextLost=!1,this.textures.clear(),this.initWebGL2()},e.addEventListener("webglcontextlost",this.onContextLostBound),e.addEventListener("webglcontextrestored",this.onContextRestoredBound))}_canvas;_atlas;backend;gl=null;ctx2d=null;program=null;vao=null;quadVbo=null;instanceVbo=null;uCamera=null;uViewport=null;uTex=null;whiteTex=null;textures=new Map;instanceData=new Float32Array(or*Mi);instanceCount=0;batchTextures=[];currentLinearFilter=!1;contextLost=!1;drawList=[];areaLabels=new Map;tintCanvas=null;minimapCache=null;disposed=!1;unsubscribeEvict;onContextLostBound;onContextRestoredBound;initWebGL2(){let e=null;try{e=this._canvas.getContext("webgl2",{alpha:!1,antialias:!1,depth:!1,stencil:!1,powerPreference:"high-performance",preserveDrawingBuffer:!1})}catch{e=null}if(!e)return!1;let i=(p,b)=>{let v=e.createShader(p);return v?(e.shaderSource(v,b),e.compileShader(v),e.getShaderParameter(v,e.COMPILE_STATUS)?v:(e.deleteShader(v),null)):null},t=i(e.VERTEX_SHADER,Ul),n=i(e.FRAGMENT_SHADER,Gl);if(!t||!n)return t&&e.deleteShader(t),n&&e.deleteShader(n),!1;let r=e.createProgram();if(!r)return e.deleteShader(t),e.deleteShader(n),!1;if(e.attachShader(r,t),e.attachShader(r,n),e.linkProgram(r),e.deleteShader(t),e.deleteShader(n),!e.getProgramParameter(r,e.LINK_STATUS))return e.deleteProgram(r),!1;let s=e.createVertexArray(),o=e.createBuffer(),c=e.createBuffer();if(!s||!o||!c)return s&&e.deleteVertexArray(s),o&&e.deleteBuffer(o),c&&e.deleteBuffer(c),e.deleteProgram(r),!1;e.bindVertexArray(s),e.bindBuffer(e.ARRAY_BUFFER,o),e.bufferData(e.ARRAY_BUFFER,new Float32Array([0,0,1,0,0,1,1,1]),e.STATIC_DRAW),e.enableVertexAttribArray(0),e.vertexAttribPointer(0,2,e.FLOAT,!1,0,0),e.vertexAttribDivisor(0,0),e.bindBuffer(e.ARRAY_BUFFER,c),e.bufferData(e.ARRAY_BUFFER,this.instanceData.byteLength,e.STREAM_DRAW);let l=Mi*4;for(let p=1;p<=4;p++)e.enableVertexAttribArray(p),e.vertexAttribPointer(p,4,e.FLOAT,!1,l,(p-1)*16),e.vertexAttribDivisor(p,1);e.bindVertexArray(null),e.bindBuffer(e.ARRAY_BUFFER,null),e.useProgram(r),this.uCamera=e.getUniformLocation(r,"u_camera"),this.uViewport=e.getUniformLocation(r,"u_viewport"),this.uTex=e.getUniformLocation(r,"u_tex[0]");let d=new Int32Array(Pi);for(let p=0;p<Pi;p++)d[p]=p;e.uniform1iv(this.uTex,d);let h=e.createTexture();return h&&(e.activeTexture(e.TEXTURE0),e.bindTexture(e.TEXTURE_2D,h),e.texParameteri(e.TEXTURE_2D,e.TEXTURE_MIN_FILTER,e.NEAREST),e.texParameteri(e.TEXTURE_2D,e.TEXTURE_MAG_FILTER,e.NEAREST),e.texParameteri(e.TEXTURE_2D,e.TEXTURE_WRAP_S,e.CLAMP_TO_EDGE),e.texParameteri(e.TEXTURE_2D,e.TEXTURE_WRAP_T,e.CLAMP_TO_EDGE),e.texImage2D(e.TEXTURE_2D,0,e.RGBA,1,1,0,e.RGBA,e.UNSIGNED_BYTE,new Uint8Array([255,255,255,255]))),this.whiteTex=h,e.disable(e.DEPTH_TEST),e.disable(e.CULL_FACE),e.enable(e.BLEND),e.blendEquation(e.FUNC_ADD),e.blendFuncSeparate(e.SRC_ALPHA,e.ONE_MINUS_SRC_ALPHA,e.ONE,e.ONE_MINUS_SRC_ALPHA),this.gl=e,this.program=r,this.vao=s,this.quadVbo=o,this.instanceVbo=c,!0}cssSize(){if(typeof this._canvas.getBoundingClientRect=="function"){let t=this._canvas.getBoundingClientRect();if(t&&t.width>0&&t.height>0)return{left:t.left,top:t.top,width:t.width,height:t.height}}let e=this._canvas.clientWidth||this._canvas.width||1,i=this._canvas.clientHeight||this._canvas.height||1;return{left:0,top:0,width:e,height:i}}sizeCanvas(){let e=this.cssSize(),i=(typeof window<"u"?window.devicePixelRatio:0)||this._canvas.ownerDocument?.defaultView?.devicePixelRatio||1,t=Math.min(Math.max(1,i),8192/Math.max(1,e.width,e.height),Math.sqrt(16e6/Math.max(1,e.width*e.height))),n=Math.max(1,Math.round(e.width*t)),r=Math.max(1,Math.round(e.height*t));return this._canvas.width!==n&&(this._canvas.width=n),this._canvas.height!==r&&(this._canvas.height=r),{cssW:e.width,cssH:e.height,backingW:n,backingH:r,dpr:n/Math.max(1,e.width)}}screenToTile(e,i,t){let{left:n,top:r,width:s,height:o}=this.cssSize(),c=Math.max(1,t.zoom),l=e-n,d=i-r,h=t.x+(l-s*.5)/c,p=t.y-(d-o*.5)/c;return{x:Math.floor(h+.5)||0,y:Math.ceil(p-.5)||0}}tileToScreen(e,i,t){let{width:n,height:r}=this.cssSize(),s=Math.max(1,t.zoom),o=n*.5+(e-t.x-.5)*s,c=r*.5+(t.y-i-.5)*s;return{left:o,top:c,size:s}}invalidateAll(){this.minimapCache=null}deleteTextureForSource(e){let i=this.textures.get(e);i&&(this.textures.delete(e),this.gl&&!this.gl.isContextLost()&&this.gl.deleteTexture(i.tex))}getOrUploadTexture(e,i){let t=this.gl;if(!t||this.contextLost)return null;let n=this.textures.get(e);if(n){if(n.filterLinear!==i){t.activeTexture(t.TEXTURE0),t.bindTexture(t.TEXTURE_2D,n.tex);let r=i?t.LINEAR:t.NEAREST;t.texParameteri(t.TEXTURE_2D,t.TEXTURE_MIN_FILTER,r),t.texParameteri(t.TEXTURE_2D,t.TEXTURE_MAG_FILTER,r),n.filterLinear=i}}else{let r=t.createTexture();if(!r)return null;let s=Xl(e);t.activeTexture(t.TEXTURE0),t.bindTexture(t.TEXTURE_2D,r),t.pixelStorei(t.UNPACK_FLIP_Y_WEBGL,!1),t.pixelStorei(t.UNPACK_PREMULTIPLY_ALPHA_WEBGL,!1);let o=i?t.LINEAR:t.NEAREST;t.texParameteri(t.TEXTURE_2D,t.TEXTURE_MIN_FILTER,o),t.texParameteri(t.TEXTURE_2D,t.TEXTURE_MAG_FILTER,o),t.texParameteri(t.TEXTURE_2D,t.TEXTURE_WRAP_S,t.CLAMP_TO_EDGE),t.texParameteri(t.TEXTURE_2D,t.TEXTURE_WRAP_T,t.CLAMP_TO_EDGE),t.texImage2D(t.TEXTURE_2D,0,t.RGBA,t.RGBA,t.UNSIGNED_BYTE,e),n={tex:r,width:s.w,height:s.h,filterLinear:i},this.textures.set(e,n)}return n}flushGLBatch(){let e=this.gl;if(!(!e||this.instanceCount===0)){for(let i=0;i<Pi;i++)e.activeTexture(e.TEXTURE0+i),e.bindTexture(e.TEXTURE_2D,i<this.batchTextures.length?this.batchTextures[i]:this.whiteTex);e.bindBuffer(e.ARRAY_BUFFER,this.instanceVbo),e.bufferData(e.ARRAY_BUFFER,this.instanceData.byteLength,e.STREAM_DRAW),e.bufferSubData(e.ARRAY_BUFFER,0,this.instanceData.subarray(0,this.instanceCount*Mi)),e.drawArraysInstanced(e.TRIANGLE_STRIP,0,4,this.instanceCount),this.instanceCount=0,this.batchTextures.length=0}}pushGLSolid(e,i,t,n,r,s,o){this.instanceCount>=or&&this.flushGLBatch();let c=this.instanceCount*Mi,l=this.instanceData;l[c]=e,l[c+1]=i,l[c+2]=t,l[c+3]=n,l[c+4]=r,l[c+5]=s,l[c+6]=-1,l[c+7]=0,l[c+8]=0,l[c+9]=0,l[c+10]=1,l[c+11]=1,l[c+12]=o[0],l[c+13]=o[1],l[c+14]=o[2],l[c+15]=o[3],this.instanceCount++}pushGLSprite(e,i,t,n,r,s,o,c){let l=this.getOrUploadTexture(o.source,this.currentLinearFilter);if(!l)return;let d=this.batchTextures.indexOf(l.tex);d<0&&(this.batchTextures.length>=Pi&&this.flushGLBatch(),d=this.batchTextures.length,this.batchTextures.push(l.tex)),this.instanceCount>=or&&(this.flushGLBatch(),d=0,this.batchTextures.push(l.tex));let h=o.u0??o.sx/l.width,p=o.v0??o.sy/l.height,b=o.u1??(o.sx+o.sw)/l.width,v=o.v1??(o.sy+o.sh)/l.height;if(this.currentLinearFilter&&(o.sw<l.width||o.sh<l.height)){let y=Math.min(.5/l.width,(b-h)*.25),T=Math.min(.5/l.height,(v-p)*.25);h+=y,b-=y,p+=T,v-=T}let w=this.instanceCount*Mi,x=this.instanceData;x[w]=e,x[w+1]=i,x[w+2]=t,x[w+3]=n,x[w+4]=r,x[w+5]=s,x[w+6]=d,x[w+7]=0,x[w+8]=h,x[w+9]=p,x[w+10]=b,x[w+11]=v,x[w+12]=c[0],x[w+13]=c[1],x[w+14]=c[2],x[w+15]=c[3],this.instanceCount++}resolveSmoothedSprites(e,i,t,n,r){let s=ct(r.icon)?void 0:this._atlas.getIndex();if(!r.gagsConfig&&r.icon){let o=as(e,i,t,n,s);if(o&&o.length>0){if(o.length===1){let c=o[0],l=this._atlas.hasSheetState(r.icon,c.state);if(l===!0)return[{sprite:this._atlas.getSprite({...r,state:c.state,dir:c.dir}),dx:c.dx??0,dy:c.dy??0}];if(l===!1){let d=Zl.exec(c.state);if(d){let h=Number(d[2]),p=h&15;if(p!==h){let b=`${d[1]}-${p}`;if(this._atlas.hasSheetState(r.icon,b)===!0)return[{sprite:this._atlas.getSprite({...r,state:b,dir:c.dir}),dx:c.dx??0,dy:c.dy??0}]}}}}else if(this._atlas.hasSheetState(r.icon,o[0].state)===!0)return o.map(l=>({sprite:this._atlas.getSprite({...r,state:l.state,dir:l.dir}),dx:l.dx??0,dy:l.dy??0}))}}return[{sprite:this._atlas.getSprite(r),dx:0,dy:0}]}getAreaLabelTexture(e){let i=this.areaLabels.get(e);if(i)return i;let t=this._canvas.ownerDocument;if(!t||typeof t.createElement!="function")return null;let n=t.createElement("canvas"),r=n.getContext("2d");if(!r)return null;let s=ql(e);r.font="600 11px ui-monospace, SFMono-Regular, Menlo, monospace";let o=Math.ceil(r.measureText(s).width),c=Math.min(220,Math.max(36,o+14)),l=18;n.width=c,n.height=l,r.fillStyle="rgba(8, 16, 28, 0.78)",r.fillRect(0,0,c,l),r.strokeStyle=lr(ti(e,.85)),r.lineWidth=1,r.strokeRect(.5,.5,c-1,l-1),r.font="600 11px ui-monospace, SFMono-Regular, Menlo, monospace",r.fillStyle="#eef6ff",r.textBaseline="middle",r.textAlign="center",r.fillText(s,c*.5,l*.5+.5,c-8);let d={canvas:n,width:c,height:l};return this.areaLabels.set(e,d),d}render(e,i){if(this.disposed||this.contextLost)return;e.consumeDirty&&e.consumeDirty();let{camera:t,filter:n}=i;if(!(t.zoom>0))return;let{cssW:r,cssH:s,backingW:o,backingH:c,dpr:l}=this.sizeCanvas(),d=Math.max(1,t.zoom),h=d*l,p=h/32,b=r/d*.5,v=s/d*.5,w=Math.max(1,Math.floor(t.x-b)-2),x=Math.min(e.width,Math.ceil(t.x+b)+2),y=Math.max(1,Math.floor(t.y-v)-2),T=Math.min(e.height,Math.ceil(t.y+v)+2),k=this._atlas.getIndex(),M=this.drawList;M.length=0;let P=(n.areaTint||n.areaLabels)&&n.visible.area,L=P?new Map:null,S=n.areaLabels&&n.visible.area&&t.zoom>=10?new Map:null,_=(Q,ce,ye,B,X,J,oe,xe)=>{for(let $=0;$<B.length;$++){let me=B[$],Re=ei(k,me.path),tt=ut(me,Re);if(tt==="area"){if(xe&&P&&pt(me,n,Re)){let we=(ye-1)*e.width+(ce-1);if(L.set(we,me.path),S&&!ur(me.path)){let Ee=S.get(me.path);Ee||(Ee={sx:0,sy:0,count:0},S.set(me.path,Ee)),Ee.sx+=ce,Ee.sy+=ye,Ee.count++}}continue}if(oe&&tt==="turf"&&cs(me.path)||!pt(me,n,Re))continue;let _e=this._atlas.resolveVisual(me);if(_e){if(_e.color[3]<=.002)continue;let we=this.resolveSmoothedSprites(Q,ce,ye,me,_e),Ee=J?cr(_e.color,J):_e.color,Ye=!1;for(let Ke=0;Ke<we.length;Ke++){let he=we[Ke];he.sprite&&(Ye=!0,M.push({zOffset:X,plane:_e.plane,layer:_e.layer,y:ye,stackIndex:$,x:ce,widthPx:he.sprite.width,heightPx:he.sprite.height,pixelOffX:_e.pixelX+he.dx,pixelOffY:_e.pixelY+he.dy,sprite:he.sprite,color:Ee}))}if(!Ye){let Ke=dr(tt),he=pn(tt,me.path);M.push({zOffset:X,plane:_e.plane,layer:_e.layer,y:ye,stackIndex:$,x:ce,widthPx:Ke.w,heightPx:Ke.h,pixelOffX:Ke.ox,pixelOffY:Ke.oy,color:J?cr(he,J):he})}}else{let we=dr(tt),Ee=pn(tt,me.path);M.push({zOffset:X,plane:Re?.plane??0,layer:Re?.layer??os(tt),y:ye,stackIndex:$,x:ce,widthPx:we.w,heightPx:we.h,pixelOffX:we.ox,pixelOffY:we.oy,color:J?cr(Ee,J):Ee})}}},z=!!(i.multiZPreview&&e.z>1&&typeof e.hasZLoaded=="function"),H=e.z-1,D=e.z-2,F=z&&e.hasZLoaded(H),q=z&&D>=1&&e.hasZLoaded(D),U=F?{width:e.width,height:e.height,z:H,revision:e.revision,getStack:(Q,ce)=>e.getStack(Q,ce,H)}:null,K=q?{width:e.width,height:e.height,z:D,revision:e.revision,getStack:(Q,ce)=>e.getStack(Q,ce,D)}:null;for(let Q=y;Q<=T;Q++)for(let ce=w;ce<=x;ce++){let ye=e.getStack(ce,Q);if(!ye||ye.length===0)continue;let B=!1;if(F&&ss(ye)){let X=e.getStack(ce,Q,H);if(X&&X.length>0){B=!0;let J=!1;if(q&&ss(X)){let oe=e.getStack(ce,Q,D);oe&&oe.length>0&&(J=!0,_(K,ce,Q,oe,-2,Kl,!1,!1))}_(U,ce,Q,X,-1,Yl,J,!1)}}_(e,ce,Q,ye,0,null,B,!0)}M.sort((Q,ce)=>Q.zOffset-ce.zOffset||Q.plane-ce.plane||Q.layer-ce.layer||ce.y-Q.y||Q.stackIndex-ce.stackIndex);let ie={source:e,opts:i,minX:w,maxX:x,minY:y,maxY:T,tilePx:h,iconScale:p,dpr:l,backingW:o,backingH:c,areaGrid:L,areaCentroids:S};this.backend==="webgl2"&&this.gl&&this.program&&this.vao?this.renderWebGL2(M,ie):this.ctx2d&&this.renderCanvas2D(M,ie)}renderWebGL2(e,i){let t=this.gl,{opts:n,tilePx:r,iconScale:s,backingW:o,backingH:c}=i,{camera:l}=n;t.viewport(0,0,o,c),n.lightTheme?t.clearColor(.84,.88,.93,1):t.clearColor(.03,.06,.11,1),t.clear(t.COLOR_BUFFER_BIT),t.useProgram(this.program),t.bindVertexArray(this.vao),t.uniform4f(this.uCamera,l.x,l.y,r,s),t.uniform2f(this.uViewport,o,c),this.currentLinearFilter=l.zoom<12,this.instanceCount=0,this.batchTextures.length=0;for(let d=0;d<e.length;d++){let h=e[d];h.sprite?this.pushGLSprite(h.x,h.y,h.widthPx,h.heightPx,h.pixelOffX,h.pixelOffY,h.sprite,h.color):this.pushGLSolid(h.x,h.y,h.widthPx,h.heightPx,h.pixelOffX,h.pixelOffY,h.color)}this.emitOverlays(i,{solid:(d,h,p,b,v,w,x)=>this.pushGLSolid(d,h,p,b,v,w,x),sprite:(d,h,p,b,v,w,x,y)=>this.pushGLSprite(d,h,p,b,v,w,x,y)}),this.flushGLBatch(),t.bindVertexArray(null)}drawTintedCanvas2D(e,i,t,n,r,s,o){let[c,l,d,h]=t;if(h<=.002)return;let p=e.globalAlpha;if(e.globalAlpha=h,c>=.996&&l>=.996&&d>=.996){e.drawImage(i.source,i.sx,i.sy,i.sw,i.sh,n,r,s,o),e.globalAlpha=p;return}if(!this.tintCanvas){let y=this._canvas.ownerDocument;y&&typeof y.createElement=="function"&&(this.tintCanvas=y.createElement("canvas"))}let b=this.tintCanvas,v=b?.getContext("2d");if(!b||!v){e.drawImage(i.source,i.sx,i.sy,i.sw,i.sh,n,r,s,o),e.globalAlpha=p;return}let w=Math.max(1,Math.round(i.sw)),x=Math.max(1,Math.round(i.sh));b.width!==w&&(b.width=w),b.height!==x&&(b.height=x),v.globalCompositeOperation="source-over",v.clearRect(0,0,w,x),v.drawImage(i.source,i.sx,i.sy,i.sw,i.sh,0,0,w,x),v.globalCompositeOperation="multiply",v.fillStyle=lr([c,l,d,1]),v.fillRect(0,0,w,x),v.globalCompositeOperation="destination-in",v.drawImage(i.source,i.sx,i.sy,i.sw,i.sh,0,0,w,x),v.globalCompositeOperation="source-over",e.drawImage(b,0,0,w,x,n,r,s,o),e.globalAlpha=p}renderCanvas2D(e,i){let t=this.ctx2d,{opts:n,tilePx:r,iconScale:s,backingW:o,backingH:c}=i,{camera:l}=n;t.save(),t.imageSmoothingEnabled=l.zoom<12,t.fillStyle=n.lightTheme?"#d6e0ed":"#08101c",t.fillRect(0,0,o,c);let d=(p,b,v,w,x,y,T)=>{if(T[3]<=.002)return;let k=o*.5+(p-l.x-.5)*r,M=c*.5+(l.y-b+.5)*r,P=v*s,L=w*s,S=k+x*s,_=M-y*s-L;t.fillStyle=lr(T),t.fillRect(S,_,P,L)},h=(p,b,v,w,x,y,T,k)=>{let M=o*.5+(p-l.x-.5)*r,P=c*.5+(l.y-b+.5)*r,L=v*s,S=w*s,_=M+x*s,z=P-y*s-S;this.drawTintedCanvas2D(t,T,k,_,z,L,S)};for(let p=0;p<e.length;p++){let b=e[p];b.sprite?h(b.x,b.y,b.widthPx,b.heightPx,b.pixelOffX,b.pixelOffY,b.sprite,b.color):d(b.x,b.y,b.widthPx,b.heightPx,b.pixelOffX,b.pixelOffY,b.color)}this.emitOverlays(i,{solid:d,sprite:h}),t.restore()}emitOverlays(e,i){let{source:t,opts:n,minX:r,maxX:s,minY:o,maxY:c,iconScale:l,dpr:d,areaGrid:h,areaCentroids:p}=e,{camera:b,filter:v}=n,w=d/Math.max(.01,l),x=1/Math.max(.01,l),y=(k,M,P,L,S,_)=>{let z=P*32,H=L*32,D=S;i.solid(k,M,z,D,0,0,_),i.solid(k,M,z,D,0,H-D,_),i.solid(k,M,D,H,0,0,_),i.solid(k,M,D,H,z-D,0,_)},T=(k,M,P,L,S,_,z)=>{let H=P*32,D=L*32,F=S,q=_*2;for(let U=0;U<H;U+=q){let K=Math.min(_,H-U);i.solid(k,M,K,F,U,0,z),i.solid(k,M,K,F,U,D-F,z)}for(let U=0;U<D;U+=q){let K=Math.min(_,D-U);i.solid(k,M,F,K,0,U,z),i.solid(k,M,F,K,H-F,U,z)}};if(v.areaTint&&h&&h.size>0){let k=Math.max(1.5*w,1.5);for(let[M,P]of h){let L=M%t.width+1,S=Math.floor(M/t.width)+1,_=ur(P);if(i.solid(L,S,32,32,0,0,ti(P,_?.08:.26)),!_){let z=ti(P,.85),H=S<t.height&&h.get(M+t.width)===P,D=S>1&&h.get(M-t.width)===P,F=L<t.width&&h.get(M+1)===P,q=L>1&&h.get(M-1)===P;H||i.solid(L,S,32,k,0,32-k,z),D||i.solid(L,S,32,k,0,0,z),F||i.solid(L,S,k,32,32-k,0,z),q||i.solid(L,S,k,32,0,0,z)}}}if(n.grid&&b.zoom>=8&&r<=s&&o<=c){let k=n.lightTheme?[.12,.18,.28,.18]:[.62,.9,1,.16],M=x,P=(s-r+1)*32,L=(c-o+1)*32;for(let S=r;S<=s+1;S++)i.solid(S,o,M,L,0,0,k);for(let S=o;S<=c+1;S++)i.solid(r,S,P,M,0,0,k)}if(t.width>0&&t.height>0&&y(1,1,t.width,t.height,Math.max(1.5*w,1),[.36,.74,.94,.56]),t.diffTiles&&t.diffTiles.size>0){let k=Math.max(1.5*w,1.5);for(let M of t.diffTiles){let P=M%t.width+1,L=Math.floor(M/t.width)+1;P<r||P>s||L<o||L>c||(i.solid(P,L,32,32,0,0,[.14,.88,.78,.26]),y(P,L,1,1,k,[.32,.98,.88,.88]))}}if(t.searchHighlights&&t.searchHighlights.size>0){let k=Math.max(2*w,2);for(let M of t.searchHighlights){let P=M%t.width+1,L=Math.floor(M/t.width)+1;P<r||P>s||L<o||L>c||(i.solid(P,L,32,32,0,0,[.96,.28,.86,.28]),y(P,L,1,1,k,[1,.84,.24,.96]))}}if(t.lintHighlights&&t.lintHighlights.size>0){let k=Math.max(1.5*w,1.5);for(let[M,P]of t.lintHighlights){let L=M%t.width+1,S=Math.floor(M/t.width)+1;if(L<r||L>s||S<o||S>c)continue;let _=Ql(P);i.solid(L,S,32,32,0,0,[_[0],_[1],_[2],.2]),y(L,S,1,1,k,_),i.solid(L,S,9,9,22,22,[.04,.07,.12,.9]),i.solid(L,S,7,7,23,23,_)}}if(p&&p.size>0)for(let[k,M]of p){if(M.count===0)continue;let P=this.getAreaLabelTexture(k);if(!P)continue;let L=M.sx/M.count,S=M.sy/M.count,_=P.width*w,z=P.height*w,H={source:P.canvas,sx:0,sy:0,sw:P.width,sh:P.height,width:P.width,height:P.height,u0:0,v0:0,u1:1,v1:1};i.sprite(L,S,_,z,16-_*.5,16-z*.5,H,[1,1,1,.96])}if(n.ghost&&n.ghost.points.length>0&&this.emitGhostPreview(n.ghost,e,i,y),n.selection&&n.selection.width>0&&n.selection.height>0){let k=n.selection;i.solid(k.x,k.y,k.width*32,k.height*32,0,0,[.34,.8,1,.14]);let M=Math.max(3*w,2.5),P=Math.max(1.5*w,1.5);y(k.x,k.y,k.width,k.height,M,[.03,.08,.14,.85]),T(k.x,k.y,k.width,k.height,P,Math.max(6*w,4),[.46,.94,1,.98])}if(n.hover){let k=n.hover;if(k.x>=r&&k.x<=s&&k.y>=o&&k.y<=c){let M=Jl(k.color),P=Math.max(3*w,2.5),L=Math.max(1.5*w,1.5);y(k.x,k.y,1,1,P,[.03,.08,.14,.85]),y(k.x,k.y,1,1,L,M);let S=Math.max(4*w,4);i.solid(k.x,k.y,S,S,-S*.25,-S*.25,M),i.solid(k.x,k.y,S,S,32-S*.75,-S*.25,M),i.solid(k.x,k.y,S,S,-S*.25,32-S*.75,M),i.solid(k.x,k.y,S,S,32-S*.75,32-S*.75,M)}}t.player&&this.emitPlayerMarker(t.player,i)}emitGhostPreview(e,i,t,n){let{minX:r,maxX:s,minY:o,maxY:c,iconScale:l,dpr:d}=i,h=d/Math.max(.01,l),p=Math.max(1.5*h,1.5),b=e.valid?[.58,1,.72,.72]:[1,.44,.46,.72],v=e.valid?[.24,.94,.56,.2]:[.96,.24,.3,.26],w=e.valid?[.4,1,.66,.94]:[1,.44,.48,.96],x=(y,T,k)=>{if(y<r||y>s||T<o||T>c)return;let M=[];for(let P=0;P<k.length;P++){let L=k[P];if(L.kind==="area")continue;let S=this._atlas.resolveVisual(L);if(S){let D=this._atlas.getSprite(S);if(D){M.push({zOffset:0,plane:S.plane,layer:S.layer,y:T,stackIndex:P,x:y,widthPx:D.width,heightPx:D.height,pixelOffX:S.pixelX,pixelOffY:S.pixelY,sprite:D,color:[S.color[0]*b[0],S.color[1]*b[1],S.color[2]*b[2],S.color[3]*b[3]]});continue}}let _=ut(L),z=dr(_),H=pn(_,L.path);M.push({zOffset:0,plane:0,layer:os(_),y:T,stackIndex:P,x:y,widthPx:z.w,heightPx:z.h,pixelOffX:z.ox,pixelOffY:z.oy,color:[H[0]*b[0],H[1]*b[1],H[2]*b[2],.65]})}M.sort((P,L)=>P.plane-L.plane||P.layer-L.layer||P.stackIndex-L.stackIndex);for(let P=0;P<M.length;P++){let L=M[P];L.sprite?t.sprite(L.x,L.y,L.widthPx,L.heightPx,L.pixelOffX,L.pixelOffY,L.sprite,L.color):t.solid(L.x,L.y,L.widthPx,L.heightPx,L.pixelOffX,L.pixelOffY,L.color)}};if(e.block&&e.block.width>0&&e.block.height>0){let{width:y,height:T,tiles:k}=e.block;for(let M of e.points){for(let P=0;P<T;P++)for(let L=0;L<y;L++){let S=k[P*y+L],_=M.x+L,z=M.y+P;_<r||_>s||z<o||z>c||(S&&S.length>0&&x(_,z,S),t.solid(_,z,32,32,0,0,v))}n(M.x,M.y,y,T,p*1.4,w)}return}for(let y of e.points)if(!(y.x<r||y.x>s||y.y<o||y.y>c)){if(e.mode==="erase"){t.solid(y.x,y.y,32,32,0,0,[.95,.24,.34,.34]);for(let T=0;T<6;T++){let k=6+T*3.2;t.solid(y.x,y.y,4,4,k,k,[1,.78,.74,.92]),t.solid(y.x,y.y,4,4,28-k,k,[1,.78,.74,.92])}n(y.x,y.y,1,1,p,[1,.45,.52,.95]);continue}e.prefabs&&e.prefabs.length>0&&x(y.x,y.y,e.prefabs),t.solid(y.x,y.y,32,32,0,0,v),n(y.x,y.y,1,1,p,w)}}emitPlayerMarker(e,i){let{x:t,y:n,dir:r}=e;i.solid(t,n,18,18,7,7,[.03,.09,.16,.92]),i.solid(t,n,12,12,10,10,[.24,.95,.88,.98]),i.solid(t,n,6,6,13,13,[1,.9,.42,1]);let s=0,o=0;r&1&&(o+=1),r&2&&(o-=1),r&4&&(s+=1),r&8&&(s-=1),s===0&&o===0&&(o=-1),i.solid(t,n,8,8,12+s*10,12+o*10,[.03,.09,.16,.95]),i.solid(t,n,6,6,13+s*10,13+o*10,[1,.86,.3,1])}renderMinimap(e,i,t,n,r){if(this.disposed||i.width<=0||i.height<=0)return;let s=e.getContext("2d");if(!s)return;let o=e.width||e.clientWidth||180,c=e.height||e.clientHeight||180;if(e.width!==o&&(e.width=o),e.height!==c&&(e.height=c),!this.minimapCache||this.minimapCache.width!==i.width||this.minimapCache.height!==i.height||this.minimapCache.z!==i.z||this.minimapCache.revision!==i.revision){let L=e.ownerDocument??this._canvas.ownerDocument,S=this.minimapCache?.canvas;if(!S&&L&&typeof L.createElement=="function"&&(S=L.createElement("canvas")),S){S.width=i.width,S.height=i.height;let _=S.getContext("2d");if(_&&typeof _.createImageData=="function"){let z=_.createImageData(i.width,i.height),H=z.data;for(let D=1;D<=i.height;D++){let q=(i.height-D)*i.width;for(let U=1;U<=i.width;U++){let K=ls(i.getStack(U,D)),ie=(q+(U-1))*4;H[ie]=K[0],H[ie+1]=K[1],H[ie+2]=K[2],H[ie+3]=K[3]}}_.putImageData(z,0,0),this.minimapCache={canvas:S,width:i.width,height:i.height,z:i.z,revision:i.revision}}}}s.save(),s.fillStyle="#050b14",s.fillRect(0,0,o,c);let d=Math.min(o/i.width,c/i.height),h=i.width*d,p=i.height*d,b=(o-h)*.5,v=(c-p)*.5;if(s.imageSmoothingEnabled=!1,this.minimapCache)s.drawImage(this.minimapCache.canvas,b,v,h,p);else for(let L=1;L<=i.height;L++){let S=i.height-L;for(let _=1;_<=i.width;_++){let z=ls(i.getStack(_,L));s.fillStyle=`rgb(${z[0]},${z[1]},${z[2]})`,s.fillRect(b+(_-1)*d,v+S*d,Math.ceil(d),Math.ceil(d))}}if(s.strokeStyle="rgba(110, 199, 232, 0.35)",s.lineWidth=1,s.strokeRect(b+.5,v+.5,h-1,p-1),i.player){let L=b+(i.player.x-.5)*d,S=v+(i.height-i.player.y+.5)*d;s.fillStyle="#ffe066",s.fillRect(L-2,S-2,4,4)}let w=Math.max(1,t.zoom),x=Math.max(1,n/w),y=Math.max(1,r/w),T=b+(t.x-.5-x*.5)*d,k=v+(i.height-t.y+.5-y*.5)*d,M=x*d,P=y*d;s.fillStyle="rgba(92, 242, 255, 0.14)",s.fillRect(T,k,M,P),s.strokeStyle="#5cf2ff",s.lineWidth=1.5,s.strokeRect(T,k,M,P),s.restore()}dispose(){if(this.disposed)return;this.disposed=!0,this.unsubscribeEvict&&(this.unsubscribeEvict(),this.unsubscribeEvict=void 0),this.onContextLostBound&&typeof this._canvas.removeEventListener=="function"&&this._canvas.removeEventListener("webglcontextlost",this.onContextLostBound),this.onContextRestoredBound&&typeof this._canvas.removeEventListener=="function"&&this._canvas.removeEventListener("webglcontextrestored",this.onContextRestoredBound);let e=this.gl;if(e&&!e.isContextLost()){for(let i of this.textures.values())e.deleteTexture(i.tex);this.whiteTex&&e.deleteTexture(this.whiteTex),this.quadVbo&&e.deleteBuffer(this.quadVbo),this.instanceVbo&&e.deleteBuffer(this.instanceVbo),this.vao&&e.deleteVertexArray(this.vao),this.program&&e.deleteProgram(this.program)}this.textures.clear(),this.batchTextures.length=0,this.drawList.length=0,this.areaLabels.clear(),this.minimapCache=null,this.tintCanvas=null,this.gl=null,this.ctx2d=null,this.program=null,this.vao=null,this.quadVbo=null,this.instanceVbo=null,this.whiteTex=null}};var ec=`station|曙光站|Dawn Station|曙光站|暁ステーション|새벽 기지|Станция «Заря»|Estación Aurora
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
moveDownShort|下移|Move down|下移|下へ|아래로|Вниз|Bajar`,tc=new Map(ec.split(`
`).map(a=>{let[e,...i]=a.split("|");return[e,i]}));function f(a){let e=["zh-Hans","en","zh-Hant","ja","ko","ru","es"].indexOf(document.documentElement.lang),i=tc.get(a);return i?.[e]||i?.[e===2?0:1]||i?.[0]||Qr(a)}var Vt=30,ds=8,us="dmrun.world2.favorites",ps="dmrun.world2.recent",hs=60,xn=["/turf","/obj","/mob","/area"];function jt(a,e,i,t){let n=a.width||24,r=a.getContext("2d");if(!r)return;if(r.clearRect(0,0,n,n),r.imageSmoothingEnabled=!1,e&&e.sw>0&&e.sh>0){let l=Math.min(n/e.sw,n/e.sh),d=Math.max(1,Math.round(e.sw*l)),h=Math.max(1,Math.round(e.sh*l)),p=Math.floor((n-d)/2),b=Math.floor((n-h)/2);try{r.drawImage(e.source,e.sx,e.sy,e.sw,e.sh,p,b,d,h);return}catch{}}let s=t?.kind??Ae(i),o=s==="area"?wi(i,.55):s==="turf"?i.includes("wall")||i.includes("closed")?"#4a5c72":i.includes("space")?"#0b1424":"#2f4a5c":s==="mob"?"#7b4e8d":i.includes("cable")?"#d9822b":i.includes("pipe")||i.includes("atmospherics")?"#3694c9":i.includes("door")||i.includes("airlock")?"#4ca89b":"#3d5e7a";r.fillStyle=o,r.fillRect(2,2,n-4,n-4),r.strokeStyle="rgba(255,255,255,0.22)",r.lineWidth=1,r.strokeRect(2.5,2.5,n-5,n-5);let c=s==="turf"?"T":s==="obj"?"O":s==="mob"?"M":s==="area"?"A":"?";r.fillStyle="rgba(255,255,255,0.85)",r.font=`600 ${Math.max(9,Math.round(n*.45))}px ui-monospace, monospace`,r.textAlign="center",r.textBaseline="middle",r.fillText(c,n/2,n/2+.5)}function fs(a){try{let e=localStorage.getItem(a);if(!e)return[];let i=JSON.parse(e);return Array.isArray(i)?i.filter(t=>typeof t=="string"):[]}catch{return[]}}function bs(a,e){try{localStorage.setItem(a,JSON.stringify(Array.from(e)))}catch{}}var kn=class{constructor(e,i,t){this.atlas=e;this.callbacks=i;this.searchInput=ee("","search"),this.searchInput.className="wb-tree-search",this.searchInput.placeholder=f("treeSearchPlaceholder"),this.searchInput.setAttribute("aria-label",f("treeSearchPlaceholder")),this.searchInput.spellcheck=!1,this.countLabel=u("span","wb-tree-count mono","0"),this.pillsRow=u("div","wb-tree-pills"),this.buildPills(),this.spacer=u("div","wb-tree-spacer"),this.content=u("div","wb-tree-items"),this.spacer.append(this.content),this.viewport=u("div","wb-tree-viewport",this.spacer),this.viewport.setAttribute("role","tree");let n=u("div","wb-tree-search-wrap",this.searchInput,this.countLabel);this.root=u("div","wb-tree-panel",n,this.pillsRow,this.viewport),this.searchInput.addEventListener("input",()=>{clearTimeout(this.searchTimer),this.searchTimer=window.setTimeout(()=>{this.query=this.searchInput.value.trim().toLowerCase(),this.recomputeVisible(),this.viewport.scrollTop=0,this.renderVisible()},90)},{signal:t}),this.viewport.addEventListener("scroll",()=>{this.scrollRaf||(this.scrollRaf=requestAnimationFrame(()=>{this.scrollRaf=0,this.renderVisible()}))},{passive:!0,signal:t});let r=new ResizeObserver(()=>this.renderVisible());r.observe(this.viewport),this.unwatchAtlas=this.atlas.watch(()=>{this.thumbRaf||(this.thumbRaf=requestAnimationFrame(()=>{this.thumbRaf=0,this.refreshVisibleThumbs()}))}),t.addEventListener("abort",()=>{clearTimeout(this.searchTimer),cancelAnimationFrame(this.scrollRaf),cancelAnimationFrame(this.thumbRaf),r.disconnect(),this.unwatchAtlas()},{once:!0})}atlas;callbacks;root;searchInput;countLabel;pillsRow;viewport;spacer;content;index;fallbackPaths=new Set;nodeMap=new Map;rootNodes=[];expanded=new Set(xn);favorites=new Set(fs(us));recent=fs(ps);category="all";query="";activePath="";rows=[];scrollRaf=0;thumbRaf=0;searchTimer=0;unwatchAtlas;buildPills(){let e=[["all",f("catAll")],["turf","Turf"],["obj","Obj"],["mob","Mob"],["area","Area"],["favorites",f("catFavorites")],["recent",f("catRecent")]];this.pillsRow.replaceChildren(...e.map(([i,t])=>{let n=u("button","wb-pill",t);return n.type="button",n.dataset.cat=i,n.setAttribute("aria-pressed",String(this.category===i)),n.onclick=()=>{this.category=i;for(let r of this.pillsRow.querySelectorAll("button"))r.setAttribute("aria-pressed",String(r.dataset.cat===i));this.recomputeVisible(),this.viewport.scrollTop=0,this.renderVisible()},n}))}setData(e,i){this.index=e,this.fallbackPaths=new Set(i),this.rebuildTree(),this.recomputeVisible(),this.renderVisible()}setActivePath(e,i=!1){if(this.activePath=e,i&&e){let t=this.recent.indexOf(e);t>=0&&this.recent.splice(t,1),this.recent.unshift(e),this.recent.length>hs&&(this.recent.length=hs),bs(ps,this.recent),this.category==="recent"&&this.recomputeVisible()}this.renderVisible()}revealPath(e){this.activePath=e;let i=this.nodeMap.get(e);if(!i)return;let t=i.parentPath;for(;t;)this.expanded.add(t),t=this.nodeMap.get(t)?.parentPath??null;let n=()=>this.rows.findIndex(s=>s.node.path===e),r=n();if(r<0){this.query="",this.searchInput.value="",this.category="all";for(let s of this.pillsRow.querySelectorAll("button"))s.setAttribute("aria-pressed",String(s.dataset.cat==="all"));this.recomputeVisible(),r=n()}else this.recomputeVisible(),r=n();if(r>=0){let s=Math.max(0,r*Vt-this.viewport.clientHeight/2+Vt/2);this.viewport.scrollTop=s}this.renderVisible()}rebuildTree(){this.nodeMap.clear();let e=new Set(xn);if(this.index?.types)for(let t of Object.keys(this.index.types))t.startsWith("/")&&e.add(t);for(let t of this.fallbackPaths)t.startsWith("/")&&e.add(t);let i=t=>{let n=this.nodeMap.get(t);if(n)return n;let r=this.index?.types[t],s=r?.kind??Ae(t),o=t.lastIndexOf("/"),c=o>=0?t.slice(o+1):t,l=null;xn.includes(t)||(r?.parent&&r.parent.startsWith("/")&&r.parent!==t?l=r.parent:o>0&&(l=t.slice(0,o)));let d=(t+(r?.name?" "+r.name:"")+(r?.desc?" "+r.desc:"")).toLowerCase(),h={path:t,segment:c||t,kind:s,parentPath:l,meta:r,children:[],searchHaystack:d};return this.nodeMap.set(t,h),l&&i(l).children.push(h),h};for(let t of e)(t==="/turf"||t.startsWith("/turf/")||t==="/obj"||t.startsWith("/obj/")||t==="/mob"||t.startsWith("/mob/")||t==="/area"||t.startsWith("/area/"))&&i(t);for(let t of this.nodeMap.values())t.children.length>1&&t.children.sort((n,r)=>n.segment.localeCompare(r.segment));if(this.rootNodes=xn.map(t=>this.nodeMap.get(t)).filter(t=>!!t),this.nodeMap.size<120)for(let t of this.rootNodes){this.expanded.add(t.path);for(let n of t.children)this.expanded.add(n.path)}}recomputeVisible(){let e=[],i=this.query;if(this.category==="favorites"){let t=Array.from(this.favorites).map(n=>this.nodeMap.get(n)).filter(n=>!!n&&(!i||n.searchHaystack.includes(i))).sort((n,r)=>n.path.localeCompare(r.path));for(let n of t)e.push({node:n,depth:0,hasChildren:!1,expanded:!1,flatMode:!0})}else if(this.category==="recent")for(let t of this.recent){let n=this.nodeMap.get(t);n&&(i&&!n.searchHaystack.includes(i)||e.push({node:n,depth:0,hasChildren:!1,expanded:!1,flatMode:!0}))}else if(i){let t=i.split(/\s+/).filter(Boolean),n=[];for(let r of this.nodeMap.values()){if(this.category!=="all"&&r.kind!==this.category)continue;let s=!0;for(let l=0;l<t.length;l++)if(!r.searchHaystack.includes(t[l])){s=!1;break}if(!s)continue;let o=0,c=r.segment.toLowerCase();c===i?o+=100:c.startsWith(i)?o+=60:c.includes(i)&&(o+=30),r.meta?.name?.toLowerCase().includes(i)&&(o+=20),this.favorites.has(r.path)&&(o+=15),n.push({node:r,score:o})}n.sort((r,s)=>s.score-r.score||r.node.path.length-s.node.path.length||r.node.path.localeCompare(s.node.path));for(let r=0;r<n.length;r++)e.push({node:n[r].node,depth:0,hasChildren:!1,expanded:!1,flatMode:!0})}else{let t=this.category==="all"?this.rootNodes:this.rootNodes.filter(r=>r.kind===this.category),n=(r,s)=>{let o=r.children.length>0,c=this.expanded.has(r.path);if(e.push({node:r,depth:s,hasChildren:o,expanded:c,flatMode:!1}),o&&c)for(let l=0;l<r.children.length;l++)n(r.children[l],s+1)};for(let r of t)n(r,0)}this.rows=e,this.countLabel.textContent=String(e.length),this.spacer.style.height=`${e.length*Vt}px`}renderVisible(){let e=this.rows.length;if(e===0){this.content.style.transform="translateY(0px)",this.content.replaceChildren(u("div","wb-tree-empty muted",f("noMatchingTypes")));return}let i=this.viewport.clientHeight||420,t=this.viewport.scrollTop,n=Math.max(0,Math.floor(t/Vt)-ds),r=Math.min(e,Math.ceil((t+i)/Vt)+ds);this.content.style.transform=`translateY(${n*Vt}px)`;let s=document.createDocumentFragment();for(let o=n;o<r;o++){let c=this.rows[o],{node:l}=c,d=u("div","wb-tree-row");if(d.setAttribute("role","treeitem"),d.dataset.path=l.path,d.dataset.kind=l.kind,l.path===this.activePath&&d.classList.add("is-selected"),d.style.height=`${Vt}px`,d.style.paddingInlineStart=`${c.flatMode?6:c.depth*13+4}px`,d.title=l.meta?.name?`${l.meta.name}
${l.path}${l.meta.desc?`
`+l.meta.desc:""}`:l.path,d.draggable=!0,d.addEventListener("dragstart",y=>{y.dataTransfer?.setData("application/x-dmrun-prefab",JSON.stringify({path:l.path})),y.dataTransfer?.setData("text/plain",l.path)}),!c.flatMode){let y=u("button","wb-tree-twisty",c.hasChildren?c.expanded?"▾":"▸":"");y.type="button",y.tabIndex=-1,c.hasChildren||(y.style.visibility="hidden"),y.onclick=T=>{T.stopPropagation(),this.expanded.has(l.path)?this.expanded.delete(l.path):this.expanded.add(l.path),this.recomputeVisible(),this.renderVisible()},d.append(y)}let h=u("canvas","wb-tree-thumb");h.width=24,h.height=24,h.dataset.thumbPath=l.path,jt(h,this.atlas.getTypeThumbnail(l.path),l.path,l.meta);let p=u("div","wb-tree-label"),b=u("span","wb-tree-name",(c.flatMode,l.segment));if(p.append(b),c.flatMode){let y=u("span","wb-tree-sub mono",l.path);p.append(y)}else if(l.meta?.name&&l.meta.name.toLowerCase()!==l.segment.toLowerCase()){let y=u("span","wb-tree-sub",l.meta.name);p.append(y)}let v=this.favorites.has(l.path),w=u("button","wb-tree-act"+(v?" is-fav":""),v?"★":"☆");w.type="button",w.tabIndex=-1,w.title=f("toggleFavorite"),w.onclick=y=>{y.stopPropagation(),this.favorites.has(l.path)?this.favorites.delete(l.path):this.favorites.add(l.path),bs(us,this.favorites),this.category==="favorites"&&this.recomputeVisible(),this.renderVisible()};let x=u("button","wb-tree-act","+");x.type="button",x.tabIndex=-1,x.title=f("pinHotbar"),x.onclick=y=>{y.stopPropagation(),this.callbacks.onPinToHotbar(l.path)},d.onclick=()=>{this.setActivePath(l.path,!0),this.callbacks.onSelect(l.path)},d.ondblclick=()=>{!c.flatMode&&c.hasChildren&&(this.expanded.has(l.path)?this.expanded.delete(l.path):this.expanded.add(l.path),this.recomputeVisible(),this.renderVisible())},d.append(h,p,w,x),s.append(d)}this.content.replaceChildren(s)}refreshVisibleThumbs(){let e=this.content.querySelectorAll("canvas[data-thumb-path]");for(let i of e){let t=i.dataset.thumbPath;t&&jt(i,this.atlas.getTypeThumbnail(t),t,this.index?.types[t])}}};var ic=[[9,"↖","NW (9)"],[1,"↑","N (1)"],[5,"↗","NE (5)"],[8,"←","W (8)"],null,[4,"→","E (4)"],[10,"↙","SW (10)"],[2,"↓","S (2)"],[6,"↘","SE (6)"]];function gs(a){let e=a.trim();return e.length>=2&&e.startsWith('"')&&e.endsWith('"')?e.slice(1,-1):e}function Ti(a){let e=a.trim();return e==="null"?"null":e.startsWith('"')&&e.endsWith('"')?e:`"${e.replace(/\\/g,"\\\\").replace(/"/g,'\\"')}"`}function nc(a){if(!a)return"#ffffff";let e=gs(a).trim();return/^#[0-9a-fA-F]{6}$/.test(e)?e.toLowerCase():/^#[0-9a-fA-F]{3}$/.test(e)?("#"+e[1]+e[1]+e[2]+e[2]+e[3]+e[3]).toLowerCase():/^#[0-9a-fA-F]{8}$/.test(e)?e.slice(0,7).toLowerCase():"#ffffff"}function ms(a,e){let i=[{name:"name",default:e?.name?Ti(e.name):'""',declared_on:"/atom",val_type:"text"},{name:"desc",default:e?.desc?Ti(e.desc):"null",declared_on:"/atom",val_type:"text"},{name:"icon",default:e?.icon?`'${e.icon}'`:"null",declared_on:"/atom",val_type:"resource"},{name:"icon_state",default:e?.icon_state?Ti(e.icon_state):'""',declared_on:"/atom",val_type:"text"},{name:"dir",default:String(e?.dir??2),declared_on:"/atom",val_type:"dir"},{name:"color",default:e?.color?Ti(e.color):"null",declared_on:"/atom",val_type:"color"},{name:"alpha",default:String(e?.alpha??255),declared_on:"/atom",val_type:"number"},{name:"layer",default:String(e?.layer??2),declared_on:"/atom",val_type:"number"},{name:"plane",default:String(e?.plane??0),declared_on:"/atom",val_type:"number"},{name:"pixel_x",default:String(e?.pixel_x??0),declared_on:"/atom",val_type:"number"},{name:"pixel_y",default:String(e?.pixel_y??0),declared_on:"/atom",val_type:"number"},{name:"density",default:e?.density?"1":"0",declared_on:"/atom",val_type:"bool"},{name:"opacity",default:e?.opacity?"1":"0",declared_on:"/atom",val_type:"bool"},{name:"invisibility",default:String(e?.invisibility??0),declared_on:"/atom",val_type:"number"}];return(a.includes("atmospherics")||e?.piping_layer!=null)&&i.push({name:"piping_layer",default:String(e?.piping_layer??2),declared_on:"/obj/machinery/atmospherics",val_type:"number"}),i}var Sn=class{constructor(e,i,t){this.atlas=e;this.cb=i;this.signal=t;this.headerEl=u("div","wb-insp-head"),this.stackSection=u("div","wb-insp-stack"),this.varSection=u("div","wb-insp-vars"),this.root=u("div","wb-insp-panel",this.headerEl,this.stackSection,this.varSection),this.unwatchAtlas=this.atlas.watch(()=>{this.thumbRaf||(this.thumbRaf=requestAnimationFrame(()=>{this.thumbRaf=0,this.refreshThumbs()}))}),t.addEventListener("abort",()=>{cancelAnimationFrame(this.thumbRaf),this.unwatchAtlas()},{once:!0})}atlas;cb;signal;root;headerEl;stackSection;varSection;tile=null;selectedStackIdx=0;varFilter="";typeVarsCache=new Map;inflightVars=new Map;unwatchAtlas;thumbRaf=0;datalistSeq=0;clearTypeVarsCache(){this.typeVarsCache.clear(),this.inflightVars.clear()}setTile(e){let i=!this.tile||!e||this.tile.x!==e.x||this.tile.y!==e.y;this.tile=e?{x:e.x,y:e.y}:null,i&&(this.selectedStackIdx=0),this.render()}refresh(){this.render()}async ensureTypeVars(e){let i=this.typeVarsCache.get(e);if(i)return i;let t=this.inflightVars.get(e);if(t)return t;let n=this.cb.getIndex(),r=n?.types[e],s=(async()=>{if(!W.demo)try{let c=await W.request("atelier/project/types-vars",{method:"POST",body:{paths:[e],...n?.dme?{dme:n.dme}:{}},signal:this.signal}),l;if(c&&"vars"in c&&Array.isArray(c.vars)?l=c.vars:c&&"types"in c&&c.types&&c.types[e]?.vars&&(l=c.types[e].vars),l&&l.length>0)return this.typeVarsCache.set(e,l),l}catch{}let o=ms(e,r);return this.typeVarsCache.set(e,o),o})();this.inflightVars.set(e,s);try{return await s}finally{this.inflightVars.delete(e)}}getDefaultsMap(e){let i=this.typeVarsCache.get(e);if(!i)return;let t={};for(let n of i)t[n.name]=n.default;return t}render(){let e=this.cb.getDoc();if(!this.tile||!e.contains(this.tile.x,this.tile.y)){this.headerEl.replaceChildren(u("div","wb-insp-title",u("strong","",f("tileInspector"))),Se(f("selectTileHint"))),this.stackSection.replaceChildren(),this.varSection.replaceChildren();return}let{x:i,y:t}=this.tile,n=e.getStack(i,t),r=n?.find(d=>d.kind==="area"),s=e.diffTiles.has(e.tileIndex(i,t)),o=r?u("span","wb-area-badge mono",r.path.split("/").slice(-2).join("/")):null;o&&r&&(o.title=r.path,o.style.borderColor=wi(r.path,.8),o.style.background=wi(r.path,.2));let c=u("button","wb-mini-btn",f("stamp"));c.type="button",c.title=f("stamp")+" (Shift+Alt+Click)",c.onclick=()=>this.cb.onCopyTileStamp(i,t);let l=u("button","wb-mini-btn",f("sanitizeTile"));if(l.type="button",l.title=f("sanitizeTileTip"),l.onclick=async()=>{if(!n)return;await Promise.all(n.map(h=>this.ensureTypeVars(h.path)));let d=e.sanitizeTile(i,t,h=>this.getDefaultsMap(h));d>0?(this.cb.onMutated(),O(f("sanitizedCount").replace("{n}",String(d)))):O(f("sanitizeNone"))},this.headerEl.replaceChildren(u("div","wb-insp-head-top",u("strong","",f("tileInspector")),et(`(${i}, ${t}, Z${e.z})`),s?u("span","wb-dirty-pill",f("editedBadge")):null),u("div","wb-insp-head-meta",o,c,l)),!n||n.length===0){this.stackSection.replaceChildren(Se(f("hole"))),this.varSection.replaceChildren();return}this.selectedStackIdx>=n.length&&(this.selectedStackIdx=Math.max(0,n.length-1)),this.renderStackList(i,t,n),this.renderVarEditor(i,t,n,this.selectedStackIdx)}renderStackList(e,i,t){let n=this.cb.getDoc(),r=this.cb.getFilter(),s=this.cb.getIndex(),o=u("button","wb-mini-btn primary-ghost","+ "+f("addAtom"));o.type="button",o.title=f("addAtomTip"),o.onclick=()=>{let h=this.cb.getActiveBrush();if(n.addStackItem(e,i,h)){let p=n.getStack(e,i);if(p){let b=p.findIndex(v=>v.path===h.path);b>=0&&(this.selectedStackIdx=b)}this.cb.onMutated()}};let c=ee("","text");c.className="wb-insp-add-input mono",c.placeholder="/obj/...",c.spellcheck=!1,c.onkeydown=h=>{if(h.key==="Enter"){let p=c.value.trim();p.startsWith("/")&&n.addStackItem(e,i,R(p))&&(c.value="",this.cb.onMutated())}};let l=u("div","wb-stack-list"),d=[];for(let h=t.length-1;h>=0;h--)t[h].kind!=="turf"&&t[h].kind!=="area"&&d.push(h);for(let h=0;h<t.length;h++)t[h].kind==="turf"&&d.push(h);for(let h=0;h<t.length;h++)t[h].kind==="area"&&d.push(h);for(let h of d){let p=t[h],b=s?.types[p.path],v=pt(p,r,b),w=Pt(p,r,b),x=h===this.selectedStackIdx,y=u("div","wb-stack-item"+(x?" is-selected":"")+(v?"":" is-hidden"));y.dataset.kind=p.kind;let T=u("canvas","wb-stack-thumb");T.width=24,T.height=24,T.dataset.stackIdx=String(h);let k=this.atlas.resolveVisual(p),M=k?this.atlas.getSprite(k):this.atlas.getTypeThumbnail(p.path);jt(T,M,p.path,b);let P=p.path.slice(p.path.lastIndexOf("/")+1)||p.path,L=p.vars.length,S=u("div","wb-stack-info",u("div","wb-stack-name",u("span","wb-kind-tag",p.kind.slice(0,1).toUpperCase()),u("span","",b?.name||P),L>0?u("span","wb-var-count mono",`${L}v`):null,v?null:u("span","wb-vis-tag",f("hiddenTag")),w?u("span","wb-vis-tag","🔒"):null),u("div","wb-stack-path mono",p.path));S.title=p.path;let _=u("div","wb-stack-acts"),z=u("button","wb-icon-mini","◎");z.type="button",z.title=f("pickAsBrush"),z.onclick=U=>{U.stopPropagation(),this.cb.onPickPrefab(p)};let H=u("button","wb-icon-mini","↑");H.type="button",H.title=f("moveUp"),H.disabled=h>=t.length-1||p.kind==="turf"||p.kind==="area",H.onclick=U=>{U.stopPropagation(),n.reorderStack(e,i,h,h+1)&&(this.selectedStackIdx=h+1,this.cb.onMutated())};let D=u("button","wb-icon-mini","↓");D.type="button",D.title=f("moveDown"),D.disabled=h<=0||p.kind==="turf"||p.kind==="area",D.onclick=U=>{U.stopPropagation(),n.reorderStack(e,i,h,h-1)&&(this.selectedStackIdx=h-1,this.cb.onMutated())};let F=u("button","wb-icon-mini","⧉");F.type="button",F.title=f("duplicateAtom"),F.disabled=p.kind==="turf"||p.kind==="area",F.onclick=U=>{U.stopPropagation(),n.duplicateStackItem(e,i,h)&&(this.selectedStackIdx=h+1,this.cb.onMutated())};let q=u("button","wb-icon-mini danger","×");q.type="button",q.title=f("remove"),q.disabled=p.kind==="turf"&&t.filter(U=>U.kind==="turf").length<=1||p.kind==="area"&&t.filter(U=>U.kind==="area").length<=1,q.onclick=U=>{U.stopPropagation(),n.deleteStackItem(e,i,h)&&(this.selectedStackIdx=Math.max(0,Math.min(this.selectedStackIdx,t.length-2)),this.cb.onMutated())},_.append(z,H,D,F,q),y.append(T,S,_),y.onclick=()=>{this.selectedStackIdx=h,this.render()},l.append(y)}this.stackSection.replaceChildren(u("div","wb-section-bar",u("h3","",`${f("tileStack")} (${t.length})`),o),l,u("div","wb-insp-quick-add",c))}renderVarEditor(e,i,t,n){let r=this.cb.getDoc(),s=t[n];if(!s){this.varSection.replaceChildren();return}let c=this.cb.getIndex()?.types[s.path],l=this.typeVarsCache.get(s.path);if(!l){let D=s.path;this.ensureTypeVars(D).then(()=>{if(this.signal.aborted)return;let F=this.tile?r.getStack(this.tile.x,this.tile.y):null;F?.[this.selectedStackIdx]?.path===D&&this.renderVarEditor(this.tile.x,this.tile.y,F,this.selectedStackIdx)})}let d=l??ms(s.path,c),h=new Map;for(let D of d)h.set(D.name,D);let p=new Map;for(let D of s.vars)p.set(D.key,D.value);let b=ee(this.varFilter,"search");b.className="wb-var-filter",b.placeholder=f("filterVars"),b.oninput=()=>{this.varFilter=b.value,P()};let v=u("button","wb-mini-btn",f("sanitizePrefab"));v.type="button",v.disabled=s.vars.length===0,v.onclick=()=>{let D={};for(let q of d)D[q.name]=q.default;let F=r.sanitizePrefab(e,i,n,D);F>0?(this.cb.onMutated(),O(f("sanitizedCount").replace("{n}",String(F)))):O(f("sanitizeNone"))};let w=u("div","wb-var-rows"),x=(D,F)=>{r.mutateVar(e,i,n,D,F)&&this.cb.onMutated()},y=p.get("icon"),T=y?y.trim().replace(/^['"]|['"]$/g,""):c?.icon??void 0,k=T?this.atlas.getSheetStates(T):void 0,M=(D,F,q)=>{let U=F!==void 0,K=F??q?.default??"",ie=u("div","wb-var-row"+(U?" is-edited":"")),Q=u("button","wb-var-reset","↺");Q.type="button",Q.title=f("resetDefault"),Q.hidden=!U,Q.onclick=()=>x(D,null);let ce=u("div","wb-var-head",u("span","wb-var-name mono",D),q?u("span","wb-var-def mono",`= ${q.default}`):null,Q);q?.declared_on&&(ce.title=`${D} (${q.val_type}) · ${q.declared_on}`);let ye=u("div","wb-var-ctrl");if(D==="dir"||q?.val_type==="dir"){let B=Number(K.trim()),X=u("div","wb-compass");for(let J of ic){if(!J){X.append(u("span","wb-compass-mid mono",Number.isFinite(B)?String(B):"·"));continue}let[oe,xe,$]=J,me=u("button","wb-compass-btn"+(B===oe?" is-active":""),xe);me.type="button",me.title=$,me.onclick=()=>x(D,String(oe)),X.append(me)}ye.append(X)}else if(D==="color"||q?.val_type==="color"){let B=ee(nc(K),"color");B.className="wb-color-swatch";let X=ee(K,"text");X.className="mono",B.oninput=()=>{X.value=`"${B.value}"`},B.onchange=()=>x(D,`"${B.value}"`),X.onchange=()=>{let J=X.value.trim();x(D,J===""?null:J)},ye.append(u("div","wb-color-row",B,X))}else if(D==="piping_layer"){let B=Number(K.trim()),X=u("div","wb-pipe-pills");for(let J of[1,2,3,4,5]){let oe=u("button","wb-pipe-pill"+(B===J?" is-active":""),`L${J}`);oe.type="button",oe.onclick=()=>x(D,String(J)),X.append(oe)}ye.append(X)}else if(D==="alpha"){let B=Math.max(0,Math.min(255,Number(K.trim())||255)),X=ee(String(B),"range");X.min="0",X.max="255";let J=ee(String(B),"number");J.min="0",J.max="255",J.className="mono wb-alpha-num",X.oninput=()=>{J.value=X.value},X.onchange=()=>x(D,X.value),J.onchange=()=>{let oe=Math.max(0,Math.min(255,Math.round(Number(J.value)||0)));x(D,String(oe))},ye.append(u("div","wb-alpha-row",X,J))}else if(D==="icon_state"){let B=`wb-icon-states-${++this.datalistSeq}`,X=ee(gs(K),"text");if(X.className="mono",X.spellcheck=!1,k&&k.length>0){let J=u("datalist");J.id=B;for(let oe of k.slice(0,300))J.append(new Option(oe,oe));X.setAttribute("list",B),ye.append(J)}X.onchange=()=>{let J=X.value.trim();J?x(D,Ti(J)):x(D,'""')},ye.append(X)}else if(q?.val_type==="bool"){let B=K.trim()==="1"||K.trim().toLowerCase()==="true",X=u("button","wb-pipe-pill"+(B?"":" is-active"),"0 (FALSE)"),J=u("button","wb-pipe-pill"+(B?" is-active":""),"1 (TRUE)");X.type=J.type="button",X.onclick=()=>x(D,"0"),J.onclick=()=>x(D,"1"),ye.append(u("div","wb-pipe-pills",X,J))}else{let B=ee(K,"text");B.className="mono",B.spellcheck=!1,B.onchange=()=>{let X=B.value.trim();x(D,X===""?null:X)},ye.append(B)}return ie.append(ce,ye),ie},P=()=>{let D=this.varFilter.trim().toLowerCase(),F=document.createDocumentFragment(),U=Array.from(p.keys()).filter(ie=>!D||ie.toLowerCase().includes(D));if(U.length>0){F.append(u("div","wb-var-group-title",`${f("editedVars")} (${U.length})`));for(let ie of U)F.append(M(ie,p.get(ie),h.get(ie)))}let K=d.filter(ie=>!p.has(ie.name)&&(!D||ie.name.toLowerCase().includes(D)||ie.default.toLowerCase().includes(D)));if(K.length>0){F.append(u("div","wb-var-group-title",`${f("inheritedVars")} (${K.length})`));let ie=K.slice(0,120);for(let Q of ie)F.append(M(Q.name,void 0,Q));K.length>ie.length&&F.append(Se(f("moreVarsHint").replace("{n}",String(K.length-ie.length))))}!U.length&&!K.length&&F.append(Se(f("noMatchingVars"))),w.replaceChildren(F)};P();let L=ee("","text");L.placeholder=f("varKey"),L.className="mono",L.spellcheck=!1;let S=ee("","text");S.placeholder=f("varValue"),S.className="mono",S.spellcheck=!1;let _=u("button","wb-mini-btn","+");_.type="button",_.title=f("addCustomVar");let z=()=>{let D=L.value.trim(),F=S.value.trim();if(!/^[A-Za-z_]\w*$/.test(D)){O(f("invalidVarName"),!0);return}x(D,F||"null"),L.value="",S.value=""};_.onclick=z,S.onkeydown=D=>{D.key==="Enter"&&z()};let H=u("div","wb-var-target mono",s.path);H.title=s.path,this.varSection.replaceChildren(u("div","wb-section-bar",u("h3","",f("varEditor")),v),H,b,w,u("div","wb-var-add-row",L,S,_))}refreshThumbs(){if(!this.tile)return;let i=this.cb.getDoc().getStack(this.tile.x,this.tile.y);if(!i)return;let t=this.cb.getIndex(),n=this.stackSection.querySelectorAll("canvas[data-stack-idx]");for(let r of n){let s=Number(r.dataset.stackIdx),o=i[s];if(!o)continue;let c=this.atlas.resolveVisual(o),l=c?this.atlas.getSprite(c):this.atlas.getTypeThumbnail(o.path);jt(r,l,o.path,t?.types[o.path])}}};var vs="dmrun.world2.hotbar.v1",ii=9,ys={1:"↑",2:"↓",4:"→",8:"←",5:"↗",6:"↘",9:"↖",10:"↙"},rc=[{id:"common",nameKey:"hbCommon",items:[{label:"Floor",candidates:["/turf/open/floor/iron","/turf/open/floor/plasteel","/turf/simulated/floor/plasteel"],fallbackPattern:/\/turf\/.*floor/},{label:"Plating",candidates:["/turf/open/floor/plating","/turf/simulated/floor/plating"],fallbackPattern:/\/turf\/.*plating/},{label:"Wall",candidates:["/turf/closed/wall","/turf/simulated/wall"],fallbackPattern:/\/turf\/.*wall$/},{label:"R-Wall",candidates:["/turf/closed/wall/r_wall","/turf/simulated/wall/r_wall"],fallbackPattern:/\/turf\/.*r_wall/},{label:"Space",candidates:["/turf/open/space","/turf/space"],fallbackPattern:/\/turf\/.*space/},{label:"Airlock",candidates:["/obj/machinery/door/airlock","/obj/machinery/door/airlock/public"],fallbackPattern:/\/obj\/machinery\/door\/airlock/},{label:"Light",candidates:["/obj/machinery/light","/obj/machinery/light/small"],fallbackPattern:/\/obj\/machinery\/light/},{label:"Table",candidates:["/obj/structure/table","/obj/structure/table/reinforced"],fallbackPattern:/\/obj\/structure\/table/},{label:"Chair",candidates:["/obj/structure/chair","/obj/structure/chair/office"],fallbackPattern:/\/obj\/structure\/chair/}]},{id:"structure",nameKey:"hbStructure",items:[{label:"Wall",candidates:["/turf/closed/wall","/turf/simulated/wall"],fallbackPattern:/\/turf\/.*wall$/},{label:"R-Wall",candidates:["/turf/closed/wall/r_wall","/turf/simulated/wall/r_wall"],fallbackPattern:/\/turf\/.*r_wall/},{label:"Window",candidates:["/obj/structure/window/reinforced/fulltile","/obj/structure/window/fulltile","/obj/structure/window"],fallbackPattern:/\/obj\/structure\/window/},{label:"Grille",candidates:["/obj/structure/grille"],fallbackPattern:/\/obj\/structure\/grille/},{label:"Airlock",candidates:["/obj/machinery/door/airlock"],fallbackPattern:/\/obj\/machinery\/door\/airlock$/},{label:"GlassDoor",candidates:["/obj/machinery/door/airlock/public/glass","/obj/machinery/door/airlock/glass"],fallbackPattern:/\/obj\/machinery\/door\/airlock.*glass/},{label:"Firelock",candidates:["/obj/machinery/door/firedoor"],fallbackPattern:/\/obj\/machinery\/door\/firedoor/},{label:"ExtLock",candidates:["/obj/machinery/door/airlock/external"],fallbackPattern:/\/obj\/machinery\/door\/airlock\/external/},{label:"Lattice",candidates:["/obj/structure/lattice","/obj/structure/lattice/catwalk"],fallbackPattern:/\/obj\/structure\/lattice/}]},{id:"atmos",nameKey:"hbAtmos",items:[{label:"Supply",candidates:["/obj/machinery/atmospherics/pipe/smart/manifold4w/supply/hidden/layer4","/obj/machinery/atmospherics/pipe/simple/supply/hidden"],fallbackPattern:/\/obj\/machinery\/atmospherics\/pipe.*supply/},{label:"Scrub",candidates:["/obj/machinery/atmospherics/pipe/smart/manifold4w/scrubbers/hidden/layer2","/obj/machinery/atmospherics/pipe/simple/scrubbers/hidden"],fallbackPattern:/\/obj\/machinery\/atmospherics\/pipe.*scrub/},{label:"Pipe",candidates:["/obj/machinery/atmospherics/pipe/smart/manifold4w/general/visible","/obj/machinery/atmospherics/pipe/simple/general/visible"],fallbackPattern:/\/obj\/machinery\/atmospherics\/pipe/},{label:"Vent",candidates:["/obj/machinery/atmospherics/components/unary/vent_pump/on/layer4","/obj/machinery/atmospherics/unary/vent_pump/on"],fallbackPattern:/vent_pump/},{label:"Scrubber",candidates:["/obj/machinery/atmospherics/components/unary/vent_scrubber/on/layer2","/obj/machinery/atmospherics/unary/vent_scrubber/on"],fallbackPattern:/vent_scrubber/},{label:"AirAlarm",candidates:["/obj/machinery/airalarm/directional/north","/obj/machinery/airalarm"],fallbackPattern:/airalarm/},{label:"Disposal",candidates:["/obj/structure/disposalpipe/segment"],fallbackPattern:/\/obj\/structure\/disposalpipe\/segment/},{label:"Trunk",candidates:["/obj/structure/disposalpipe/trunk"],fallbackPattern:/\/obj\/structure\/disposalpipe\/trunk/},{label:"Bin",candidates:["/obj/machinery/disposal/bin","/obj/machinery/disposal"],fallbackPattern:/\/obj\/machinery\/disposal/}]},{id:"power",nameKey:"hbPower",items:[{label:"Cable",candidates:["/obj/structure/cable","/obj/structure/cable/yellow"],fallbackPattern:/\/obj\/structure\/cable/},{label:"APC",candidates:["/obj/machinery/power/apc/auto_name/directional/north","/obj/machinery/power/apc"],fallbackPattern:/\/obj\/machinery\/power\/apc/},{label:"Terminal",candidates:["/obj/machinery/power/terminal"],fallbackPattern:/\/obj\/machinery\/power\/terminal/},{label:"SMES",candidates:["/obj/machinery/power/smes/engineering","/obj/machinery/power/smes"],fallbackPattern:/\/obj\/machinery\/power\/smes/},{label:"Light",candidates:["/obj/machinery/light"],fallbackPattern:/\/obj\/machinery\/light/},{label:"FireAlarm",candidates:["/obj/machinery/firealarm/directional/north","/obj/machinery/firealarm"],fallbackPattern:/firealarm/},{label:"Console",candidates:["/obj/machinery/computer/communications","/obj/machinery/computer"],fallbackPattern:/\/obj\/machinery\/computer/},{label:"Closet",candidates:["/obj/structure/closet","/obj/structure/closet/crate"],fallbackPattern:/\/obj\/structure\/closet/},{label:"Area",candidates:["/area/station/hallway/primary","/area/station/maintenance/department","/area/space"],fallbackPattern:/\/area\/station/}]}];function ws(a){let e=a.slice(a.lastIndexOf("/")+1)||a;return e.length>10?e.slice(0,9)+"…":e}function ac(a,e,i){for(let t of a)if(e.has(t))return t;if(i&&e.size>0){for(let t of e)if(i.test(t))return t}return a[0]}var Mn=class{constructor(e,i,t){this.atlas=e;this.cb=i;this.pageTabsEl=u("div","wb-hb-pages"),this.slotsEl=u("div","wb-hb-slots");let n=u("button","wb-hb-nav","‹");n.type="button",n.title=f("prevPage")+" ([)",n.onclick=()=>this.stepPage(-1);let r=u("button","wb-hb-nav","›");r.type="button",r.title=f("nextPage")+" (])",r.onclick=()=>this.stepPage(1);let s=u("button","wb-hb-store",f("storeSlot"));s.type="button",s.title=f("storeSlotTip"),s.onclick=()=>this.storeCurrentBrush();let o=u("button","wb-hb-nav","+");o.type="button",o.title=f("newHotbarPage"),o.onclick=()=>this.addCustomPage();let c=u("div","wb-hb-head",n,this.pageTabsEl,r,o,s);this.root=u("div","wb-hotbar",c,this.slotsEl),this.loadPages(),this.render(),this.unwatchAtlas=this.atlas.watch(()=>{this.thumbRaf||(this.thumbRaf=requestAnimationFrame(()=>{this.thumbRaf=0,this.refreshThumbs()}))}),t.addEventListener("abort",()=>{cancelAnimationFrame(this.thumbRaf),this.unwatchAtlas()},{once:!0})}atlas;cb;root;pageTabsEl;slotsEl;pages=[];activePageIdx=0;activeSlotIdx=-1;unwatchAtlas;thumbRaf=0;userCustomized=!1;buildDefaultPages(e){return rc.map(i=>({id:i.id,name:f(i.nameKey),builtin:!0,slots:i.items.slice(0,ii).map(t=>{let n=ac(t.candidates,e,t.fallbackPattern);return{kind:"prefab",prefab:R(n),label:t.label}})}))}loadPages(){try{let e=localStorage.getItem(vs);if(e){let i=JSON.parse(e);if(Array.isArray(i)&&i.length>0){this.pages=i.map(t=>({id:String(t.id||Math.random()),name:String(t.name||"Page"),builtin:!!t.builtin,slots:Array.from({length:ii},(n,r)=>t.slots?.[r]??null)})),this.userCustomized=!0;return}}}catch{}this.pages=this.buildDefaultPages(new Set)}savePages(){this.userCustomized=!0;try{localStorage.setItem(vs,JSON.stringify(this.pages))}catch{}}syncAvailablePaths(e){this.userCustomized||e.size===0||(this.pages=this.buildDefaultPages(e),this.render())}stepPage(e){this.pages.length!==0&&(this.activePageIdx=(this.activePageIdx+e+this.pages.length)%this.pages.length,this.activeSlotIdx=-1,this.render())}selectSlot(e){let i=this.pages[this.activePageIdx];if(!i||e<0||e>=ii)return;let t=i.slots[e];if(!t){i.slots[e]=this.cloneSlot(this.cb.captureCurrent()),this.activeSlotIdx=e,this.savePages(),this.render(),O(f("slotSaved").replace("{n}",String(e+1)));return}this.activeSlotIdx=e,this.cb.onActivateSlot(this.cloneSlot(t)),this.render()}pinPath(e){let i=this.pages[this.activePageIdx];if(!i)return;let t={kind:"prefab",prefab:R(e),label:ws(e)},n=i.slots.findIndex(s=>s===null),r=n>=0?n:this.activeSlotIdx>=0?this.activeSlotIdx:ii-1;i.slots[r]=t,this.activeSlotIdx=r,this.savePages(),this.render(),O(f("slotSaved").replace("{n}",String(r+1)))}storeCurrentBrush(){let e=this.pages[this.activePageIdx];if(!e)return;let i=this.cloneSlot(this.cb.captureCurrent()),t=e.slots.findIndex(r=>r===null),n=t>=0?t:this.activeSlotIdx>=0?this.activeSlotIdx:0;e.slots[n]=i,this.activeSlotIdx=n,this.savePages(),this.render(),O(f("slotSaved").replace("{n}",String(n+1)))}addCustomPage(){let e=this.pages.length+1,i={id:`custom-${Date.now()}`,name:`${f("customPage")} ${e}`,builtin:!1,slots:new Array(ii).fill(null)};this.pages.push(i),this.activePageIdx=this.pages.length-1,this.activeSlotIdx=-1,this.savePages(),this.render()}cloneSlot(e){return e.kind==="prefab"?{kind:"prefab",prefab:te(e.prefab),label:e.label}:{kind:"stamp",stack:je(e.stack)??[],label:e.label}}render(){this.pageTabsEl.replaceChildren(...this.pages.map((n,r)=>{let s=u("button","wb-hb-tab"+(r===this.activePageIdx?" is-active":""),n.name);return s.type="button",s.onclick=()=>{this.activePageIdx=r,this.activeSlotIdx=-1,this.render()},n.builtin||(s.oncontextmenu=o=>{o.preventDefault(),this.pages.length>1&&(this.pages.splice(r,1),this.activePageIdx=Math.max(0,Math.min(this.activePageIdx,this.pages.length-1)),this.savePages(),this.render())},s.title=f("rightClickRemovePage")),s}));let e=this.pages[this.activePageIdx],i=this.cb.getIndex(),t=document.createDocumentFragment();for(let n=0;n<ii;n++){let r=e?.slots[n]??null,s=u("button","wb-hb-slot"+(n===this.activeSlotIdx?" is-active":"")+(r?"":" is-empty"));s.type="button",s.dataset.slot=String(n);let o=u("span","wb-hb-key mono",String(n+1));if(r){let c=u("canvas","wb-hb-thumb");c.width=28,c.height=28,c.dataset.hbSlot=String(n),this.paintSlotThumb(c,r,i);let l=u("span","wb-hb-label",r.label),d=null;if(r.kind==="prefab"){let h=ze(r.prefab,"dir");h&&ys[h]&&(d=u("span","wb-hb-dir",ys[h])),s.title=`${r.prefab.path} (${f("rightClickClear")})`}else d=u("span","wb-hb-dir","⧉"),s.title=`${r.label} · ${r.stack.length} atoms (${f("rightClickClear")})`;s.append(o),d&&s.append(d),s.append(c,l)}else s.title=f("emptySlotTip"),s.append(o,u("span","wb-hb-plus","+"));s.onclick=()=>this.selectSlot(n),s.oncontextmenu=c=>{c.preventDefault(),e&&e.slots[n]&&(e.slots[n]=null,this.activeSlotIdx===n&&(this.activeSlotIdx=-1),this.savePages(),this.render())},s.ondragover=c=>{c.preventDefault(),s.classList.add("is-drop")},s.ondragleave=()=>s.classList.remove("is-drop"),s.ondrop=c=>{c.preventDefault(),s.classList.remove("is-drop");let l=c.dataTransfer?.getData("application/x-dmrun-prefab");if(!(!l||!e))try{let d=JSON.parse(l);d.path&&d.path.startsWith("/")&&(e.slots[n]={kind:"prefab",prefab:R(d.path),label:ws(d.path)},this.activeSlotIdx=n,this.savePages(),this.render())}catch{}},t.append(s)}this.slotsEl.replaceChildren(t)}paintSlotThumb(e,i,t){let n=i.kind==="prefab"?i.prefab:i.stack.find(o=>o.kind==="obj"||o.kind==="mob")??i.stack.find(o=>o.kind==="turf")??i.stack[0];if(!n)return;let r=this.atlas.resolveVisual(n),s=r?this.atlas.getSprite(r):this.atlas.getTypeThumbnail(n.path);jt(e,s,n.path,t?.types[n.path])}refreshThumbs(){let e=this.pages[this.activePageIdx];if(!e)return;let i=this.cb.getIndex(),t=this.slotsEl.querySelectorAll("canvas[data-hb-slot]");for(let n of t){let r=Number(n.dataset.hbSlot),s=e.slots[r];s&&this.paintSlotThumb(n,s,i)}}};var pr=100;function sc(a,e,i){return e?i==="exact"?a===e:i==="subtype"?a===e||a.startsWith(e+"/"):a.toLowerCase().includes(e.toLowerCase()):!0}function oc(a,e,i){if(!e&&!i)return!0;let t=e.toLowerCase(),n=i.toLowerCase();for(let r of a.vars){let s=!t||r.key.toLowerCase()===t,o=!n||r.value.toLowerCase().includes(n);if(s&&o)return!0}return!1}function lc(a,e,i=5e4){let t=e.pathQuery.trim(),n=e.varKey.trim(),r=e.varValue.trim();if(!t&&!n&&!r)return{hits:[],truncated:!1};let s=e.allLoadedZ?a.getLoadedZLevels():[a.z],o=[],c=!1;for(let l of s)for(let d=1;d<=a.height;d++)for(let h=1;h<=a.width;h++){let p=a.getStack(h,d,l);if(p)for(let b=0;b<p.length;b++){let v=p[b];if(sc(v.path,t,e.matchMode)&&oc(v,n,r)){if(o.length>=i)return c=!0,{hits:o,truncated:c};o.push({x:h,y:d,z:l,stackIdx:b,prefab:v})}}}return{hits:o,truncated:c}}var Pn=class{constructor(e,i){this.cb=e;this.pathInput=ee("","search"),this.pathInput.className="mono",this.pathInput.placeholder="/obj/machinery/door/airlock",this.pathInput.spellcheck=!1,this.modeSelect=Jt([["contains",f("matchContains")],["subtype",f("matchSubtype")],["exact",f("matchExact")]],"contains"),this.varKeyInput=ee("","text"),this.varKeyInput.className="mono",this.varKeyInput.placeholder=f("varKeyOptional"),this.varKeyInput.spellcheck=!1,this.varValInput=ee("","text"),this.varValInput.className="mono",this.varValInput.placeholder=f("varValOptional"),this.varValInput.spellcheck=!1,this.allZCheck=ee("","checkbox");let t=u("label","check wb-srch-check",this.allZCheck,f("searchAllZ")),n=u("button","primary wb-mini-btn",f("searchRun"));n.type="button",n.onclick=()=>this.runSearch();let r=u("button","wb-mini-btn",f("clearHighlight"));r.type="button",r.onclick=()=>this.clearHighlights();let s=u("button","wb-icon-mini","×");s.type="button",s.title="Esc",s.onclick=()=>this.close(),this.replaceModeSelect=Jt([["path",f("replacePath")],["set_var",f("replaceSetVar")],["del_var",f("replaceDelVar")],["delete",f("replaceDeleteAtom")]],"path"),this.replaceValA=ee("","text"),this.replaceValA.className="mono",this.replaceValA.placeholder="/obj/...",this.replaceValA.spellcheck=!1,this.replaceValB=ee("","text"),this.replaceValB.className="mono",this.replaceValB.placeholder=f("varValue"),this.replaceValB.spellcheck=!1,this.replaceValB.hidden=!0,this.replaceModeSelect.onchange=()=>this.updateReplaceInputs();let o=u("button","wb-mini-btn danger",f("batchReplaceBtn"));o.type="button",o.onclick=()=>this.runBatchReplace(),this.summaryEl=u("div","wb-srch-summary muted",f("searchReady")),this.resultsEl=u("div","wb-srch-results"),this.pagerEl=u("div","wb-srch-pager");let c=p=>{p.key==="Enter"?(p.preventDefault(),this.runSearch()):p.key==="Escape"&&(p.preventDefault(),this.close())};for(let p of[this.pathInput,this.varKeyInput,this.varValInput])p.addEventListener("keydown",c,{signal:i});let l=u("div","wb-srch-head",u("strong","",f("globalSearchTitle")),s),d=u("div","wb-srch-form",u("div","wb-srch-row",this.pathInput,this.modeSelect),u("div","wb-srch-row",this.varKeyInput,this.varValInput),u("div","wb-srch-row wb-srch-actions",t,r,n)),h=u("details","wb-srch-replace",u("summary","",f("batchReplaceTitle")),u("div","wb-srch-replace-body",this.replaceModeSelect,this.replaceValA,this.replaceValB,o));this.root=u("section","wb-search-modal",l,d,h,this.summaryEl,this.resultsEl,this.pagerEl),this.root.hidden=!0}cb;root;pathInput;modeSelect;varKeyInput;varValInput;allZCheck;replaceModeSelect;replaceValA;replaceValB;summaryEl;resultsEl;pagerEl;hits=[];truncated=!1;page=0;activeHitIdx=-1;get isOpen(){return!this.root.hidden}open(e){this.root.hidden=!1,e&&!this.pathInput.value&&(this.pathInput.value=e),this.pathInput.focus(),this.pathInput.select()}close(){this.root.hidden=!0}toggle(e){this.isOpen?this.close():this.open(e)}updateReplaceInputs(){let e=this.replaceModeSelect.value;e==="path"?(this.replaceValA.hidden=!1,this.replaceValA.placeholder="/turf/... or /obj/...",this.replaceValB.hidden=!0):e==="set_var"?(this.replaceValA.hidden=!1,this.replaceValA.placeholder=f("varKey"),this.replaceValB.hidden=!1,this.replaceValB.placeholder=f("varValue")):e==="del_var"?(this.replaceValA.hidden=!1,this.replaceValA.placeholder=f("varKey"),this.replaceValB.hidden=!0):(this.replaceValA.hidden=!0,this.replaceValB.hidden=!0)}clearHighlights(){this.cb.getDoc().searchHighlights.clear(),this.hits=[],this.page=0,this.activeHitIdx=-1,this.summaryEl.textContent=f("searchReady"),this.resultsEl.replaceChildren(),this.pagerEl.replaceChildren(),this.cb.onHighlightsChanged()}syncHighlightsForActiveZ(){let e=this.cb.getDoc();e.searchHighlights.clear();for(let i of this.hits)i.z===e.z&&e.searchHighlights.add(e.tileIndex(i.x,i.y));this.cb.onHighlightsChanged()}runSearch(){let e=this.cb.getDoc(),i={pathQuery:this.pathInput.value,matchMode:this.modeSelect.value,varKey:this.varKeyInput.value,varValue:this.varValInput.value,allLoadedZ:this.allZCheck.checked},{hits:t,truncated:n}=lc(e,i);this.hits=t,this.truncated=n,this.page=0,this.activeHitIdx=-1,this.syncHighlightsForActiveZ(),this.renderResults()}renderResults(){let e=this.hits.length;if(e===0){this.summaryEl.textContent=f("searchNoHits"),this.resultsEl.replaceChildren(Se(f("searchNoHits"))),this.pagerEl.replaceChildren();return}let i=Math.ceil(e/pr);this.page=Math.max(0,Math.min(this.page,i-1));let t=this.page*pr,n=Math.min(e,t+pr);this.summaryEl.textContent=f("searchHitCount").replace("{n}",String(e))+(this.truncated?" (50,000+)":"");let r=document.createDocumentFragment();for(let s=t;s<n;s++){let o=this.hits[s],c=o.prefab.vars.length?o.prefab.vars.slice(0,3).map(d=>`${d.key}=${d.value}`).join("; ")+(o.prefab.vars.length>3?" …":""):"",l=u("button","wb-srch-hit"+(s===this.activeHitIdx?" is-active":""),et(`(${o.x},${o.y},Z${o.z})`),u("span","wb-srch-hit-path mono",o.prefab.path),c?u("span","wb-srch-hit-vars mono",c):null);l.type="button",l.title=o.prefab.path+(c?`
${c}`:""),l.onclick=()=>{this.activeHitIdx=s,this.cb.onJumpTo(o.x,o.y,o.z),this.renderResults()},r.append(l)}if(this.resultsEl.replaceChildren(r),i>1){let s=u("button","wb-mini-btn","‹");s.type="button",s.disabled=this.page<=0,s.onclick=()=>{this.page--,this.renderResults()};let o=u("button","wb-mini-btn","›");o.type="button",o.disabled=this.page>=i-1,o.onclick=()=>{this.page++,this.renderResults()},this.pagerEl.replaceChildren(s,et(`${this.page+1} / ${i}`),o)}else this.pagerEl.replaceChildren()}runBatchReplace(){if(this.hits.length===0){O(f("searchNoHits"),!0);return}let e=this.replaceModeSelect.value,i=this.replaceValA.value.trim(),t=this.replaceValB.value.trim();if(e==="path"&&!/^\/[A-Za-z_][\w/]*$/.test(i)){O(f("invalidReplacePath"),!0);return}if((e==="set_var"||e==="del_var")&&!/^[A-Za-z_]\w*$/.test(i)){O(f("invalidVarName"),!0);return}let n=this.cb.getDoc(),r=new Map;for(let o of this.hits){let c=`${o.z}:${o.x}:${o.y}`,l=r.get(c);l||(l=[],r.set(c,l)),l.push(o)}let s=0;n.beginBatch("batch_replace");for(let o of r.values()){let{x:c,y:l,z:d}=o[0],h=n.getStack(c,l,d);if(!h)continue;let p=h.map(v=>({kind:v.kind,path:v.path,vars:v.vars.map(w=>({key:w.key,value:w.value}))}));o.sort((v,w)=>w.stackIdx-v.stackIdx);let b=!1;for(let v of o){let w=v.stackIdx;if(w<0||w>=p.length)continue;let x=p[w];if(e==="path")p[w]={kind:Ae(i),path:i,vars:x.vars},b=!0,s++;else if(e==="set_var")p[w]=Be(x,i,t||"null"),b=!0,s++;else if(e==="del_var")x.vars.some(y=>y.key===i)&&(p[w]=Be(x,i,null),b=!0,s++);else if(e==="delete"){if(x.kind==="turf"||x.kind==="area")continue;p.splice(w,1),b=!0,s++}}b&&n.setTileStack(c,l,p,d)}n.commitBatch(),s>0?(this.cb.onMutated(),this.runSearch(),O(f("batchReplacedCount").replace("{n}",String(s)))):O(f("sanitizeNone"))}};var se=1,G=2,Y=4,ae=8,Ps=[{dir:se,opp:G,dx:0,dy:1},{dir:G,opp:se,dx:0,dy:-1},{dir:Y,opp:ae,dx:1,dy:0},{dir:ae,opp:Y,dx:-1,dy:0}],Ts=/^\/obj\/structure\/cable(?:\/|$)/,cc=/^\/obj\/machinery\/atmospherics\/(?:pipe|components|unary|binary|trinary)(?:\/|$)/,dc=/^\/obj\/machinery\/atmospherics\/pipe\/(?:smart|simple|manifold|manifold4w)(?:\/|$)/,uc=/^\/obj\/machinery\/atmospherics\/pipe\/smart(?:\/|$)/,pc=/^\/obj\/structure\/disposalpipe(?:\/|$)/,hc=/^\/obj\/structure\/disposalpipe\/(?:segment|junction)(?:\/|$)/,ni=/\/layer_?([1-5])$/i;function bt(a,e){return`${a},${e}`}function Cs(a){if(!a)return"";let e=a.trim();return e.length>=2&&(e.startsWith('"')&&e.endsWith('"')||e.startsWith("'")&&e.endsWith("'"))?e.slice(1,-1).replace(/\\(["'\\])/g,"$1"):e}function fr(a){let e=a.trim();return e==="null"?"null":e.length>=2&&e.startsWith('"')&&e.endsWith('"')?e:`"${e.replace(/\\/g,"\\\\").replace(/"/g,'\\"')}"`}function fc(a){switch(a){case se:return G;case G:return se;case Y:return ae;case ae:return Y;default:return 0}}function hr(a){let e=[];return a&se&&e.push(se),a&G&&e.push(G),a&Y&&e.push(Y),a&ae&&e.push(ae),e}function bc(a,e){return a<=e?`${a}-${e}`:`${e}-${a}`}function yr(a,e,i,t,n){let r=[{x:a,y:e}],s=i-a,o=t-e,c=n??Math.abs(s)>=Math.abs(o),l=a,d=e,h=()=>{let b=s>0?1:-1;for(;l!==i;)l+=b,r.push({x:l,y:d})},p=()=>{let b=o>0?1:-1;for(;d!==t;)d+=b,r.push({x:l,y:d})};return c?(h(),p()):(p(),h()),r}function _s(a,e,i){if(a.length===0)return[{x:e,y:i}];let t=a.slice(),n=t[t.length-1];if(n.x===e&&n.y===i)return t;if(t.length>=2){let s=t[t.length-2];if(s.x===e&&s.y===i)return t.pop(),t}let r=yr(n.x,n.y,e,i);for(let s=1;s<r.length;s++){let o=r[s];if(t.length>=2){let c=t[t.length-2];if(c.x===o.x&&c.y===o.y){t.pop();continue}}t.push(o)}return t}function br(a){switch(a&15){case 0:return["0-2"];case se:return["0-1"];case G:return["0-2"];case Y:return["0-4"];case ae:return["0-8"];case se|G:return["1-2"];case Y|ae:return["4-8"];case se|Y:return["1-4"];case se|ae:return["1-8"];case G|Y:return["2-4"];case G|ae:return["2-8"];case se|G|Y:return["1-2","2-4"];case se|G|ae:return["1-2","2-8"];case se|Y|ae:return["4-8","1-4"];case G|Y|ae:return["4-8","2-4"];case 15:return["1-2","4-8"];default:return["0-2"]}}function mc(a,e){let i=Cs(bn(a,"icon_state"))||(e?.types[a.path]?.icon_state??""),t=/^([01248])-([01248])$/.exec(i.trim());if(t){let s=Number(t[1]),o=Number(t[2]),c=Math.min(s,o),l=Math.max(s,o);if(l>0)return{d1:c,d2:l,state:`${c}-${l}`,prefab:a}}let n=ze(a,"d1"),r=ze(a,"d2");if(n!==void 0&&r!==void 0){let s=Math.min(n,r),o=Math.max(n,r);if(o>0)return{d1:s,d2:o,state:`${s}-${o}`,prefab:a}}return null}function xs(a){return Cs(a).trim().toLowerCase()}function gc(a){return Ts.test(a)}function Ls(a,e){if(!gc(a.path))return!1;let i=xs(bn(a,"color")),t=xs(e.color);if(a.path===e.basePath)return!(i&&t&&i!==t);let n=a.path==="/obj/structure/cable",r=e.basePath==="/obj/structure/cable";return n||r?!(i&&t&&i!==t):!1}function mr(a,e){let i=[{key:"icon_state",value:fr(e)}];return a.color&&a.color.trim()&&i.push({key:"color",value:fr(a.color.trim())}),R(a.basePath,i)}function ks(a,e,i,t){let n=[],r=[],s=[],o=new Set;for(let d of a){if(!Ls(d,i)){n.push(te(d));continue}let h=mc(d,t);if(!h){n.push(te(d));continue}h.d1>0&&h.d2>0?o.has(h.state)||(o.add(h.state),r.push(h)):h.d1===0&&h.d2>0&&s.push(h)}let c=0;for(let d of s)c|=d.d2;let l=[];if(r.length===0){let d=(e|c)&15,h=br(d);for(let p of h)l.push(mr(i,p))}else{let d=0,h=new Map,p=(y,T)=>{h.has(y)||h.set(y,new Set),h.has(T)||h.set(T,new Set),h.get(y).add(T),h.get(T).add(y)};for(let y of r)l.push(te(y.prefab)),d|=y.d1|y.d2,p(y.d1,y.d2);let b=(y,T)=>{let k=bc(y,T);o.has(k)||(o.add(k),l.push(mr(i,k)),d|=y|T,p(y,T))},v=(e|c)&~d&15,w=hr(v);if(w.length===1){let y=w[0],T=fc(y),k=0;d&T?k=T:(y===Y||y===ae)&&d&G?k=G:(y===se||y===G)&&d&Y?k=Y:k=hr(d)[0]??0,k>0?b(y,k):b(0,y)}else if(w.length===2)b(w[0],w[1]);else if(w.length>=3)for(let y of br(v)){let[T,k]=y.split("-").map(Number);b(T,k)}let x=hr(e&d);if(x.length>=2){let y=k=>{let M=new Set([k]),P=[k];for(;P.length;){let L=P.shift();for(let S of h.get(L)??[])M.has(S)||(M.add(S),P.push(S))}return M},T=y(x[0]);for(let k=1;k<x.length;k++)T.has(x[k])||(b(x[0],x[k]),T=y(x[0]))}}return wr(n,l)}function Es(a,e){let i=e?.types[a.path],t=yi(a,i);return t!==void 0&&t>=1&&t<=5?t:2}function gr(a){return uc.test(a)}function vc(a){return cc.test(a)}function yc(a){return dc.test(a)}function wc(a){switch(a&15){case 0:case se:case G:case se|G:return{shape:"simple",dir:G};case Y:case ae:case Y|ae:return{shape:"simple",dir:Y};case se|Y:return{shape:"simple",dir:5};case G|Y:return{shape:"simple",dir:6};case se|ae:return{shape:"simple",dir:9};case G|ae:return{shape:"simple",dir:10};case G|Y|ae:return{shape:"manifold",dir:se};case se|Y|ae:return{shape:"manifold",dir:G};case se|G|ae:return{shape:"manifold",dir:Y};case se|G|Y:return{shape:"manifold",dir:ae};case 15:return{shape:"manifold4w",dir:G};default:return{shape:"simple",dir:G}}}function xc(a,e,i,t,n,r,s){let o=a.path,c=ze(a,"dir")??e?.types[o]?.dir??G;if(!gr(o)&&/\/manifold4w(?:\/|$)/.test(o))return 15;if(!gr(o)&&/\/manifold(?:\/|$)/.test(o))return c===se||c===G||c===Y||c===ae?15&~c:15&~G;if(c===5||c===6||c===9||c===10)return c;let l=c===Y||c===ae,d=l?Y:se,h=l?ae:G;if(i&&t!==void 0&&n!==void 0&&r){let p=l?[t+1,n]:[t,n+1],b=l?[t-1,n]:[t,n-1],v=!s?.has(bt(p[0],p[1]))&&i.contains(p[0],p[1])&&vr(i.getStack(p[0],p[1]),r,e),w=!s?.has(bt(b[0],b[1]))&&i.contains(b[0],b[1])&&vr(i.getStack(b[0],b[1]),r,e);if(v&&!w)return d;if(w&&!v)return h}return d|h}function kc(a,e,i){let t;if(/\/(?:simple|manifold4w|manifold)(?:\/|$)/.test(a)?t=a.replace(/\/(?:simple|manifold4w|manifold)(?=\/|$)/,`/${e}`):t=`${a.replace(/\/+$/,"")}/${e}`,!i||i.types[t])return t;let n=t.replace(ni,"");if(i.types[n])return n;let r=`/obj/machinery/atmospherics/pipe/${e}`;return i.types[r]?r:t}function Sc(a,e,i){let t=ni.exec(a);if(t){let n=a.slice(0,t.index),r=`${n}/layer${e}`;if(i?.types[r])return{path:r,pathEncodesLayer:!0};if(Number(t[1])===e)return{path:a,pathEncodesLayer:!0};if(!i||i.types[n])return{path:n,pathEncodesLayer:!1}}else if(i&&e!==2){let n=`${a}/layer${e}`;if(i.types[n])return{path:n,pathEncodesLayer:!0}}return{path:a,pathEncodesLayer:!1}}function As(a,e,i,t){let n=t?.path??e.basePath,{shape:r,dir:s}=wc(a),o=gr(n),c,l=!1;if(o){let p=Sc(n,e.pipingLayer,i);c=p.path,l=p.pathEncodesLayer}else{let p=n,b=ni.exec(p);b&&Number(b[1])!==e.pipingLayer&&(p=p.slice(0,b.index)),c=kc(p,r,i)}let d=t?{kind:Ae(c),path:c,vars:t.vars.map(p=>({key:p.key,value:p.value}))}:R(c);d=Be(d,"dir",String(s));let h=i?.types[c]?.piping_layer;return e.pipingLayer!==2?d=Be(d,"piping_layer",String(e.pipingLayer)):l||typeof h=="number"&&h!==2?d=Be(d,"piping_layer","2"):d=Be(d,"piping_layer",null),e.color&&e.color.trim()&&!t&&(d=Be(d,"pipe_color",fr(e.color.trim()))),d}function Ss(a,e,i,t,n,r,s,o,c){let l=[],d,h=0;for(let v of a)yc(v.path)&&Es(v,n)===i.pipingLayer?(h|=xc(v,n,r,s,o,i,c),d||(d=v)):l.push(te(v));if(t&&!d)return a.map(te);let p=(e|h)&15,b=As(p,i,n,t?d:void 0);return wr(l,[b])}function Mc(a){return pc.test(a)}function Pc(a){return hc.test(a)}function Tc(a,e){let i=a.replace(/\/(?:segment|junction|broken)(?:\/.*)?$/,"")||"/obj/structure/disposalpipe",t=a.includes("/segment")?a:e?.types[`${i}/segment`]?`${i}/segment`:"/obj/structure/disposalpipe/segment",n=e?.types[`${i}/junction`]?`${i}/junction`:"/obj/structure/disposalpipe/junction";return{segment:t,junction:n}}function Cc(a,e){let i=a.path,t=ze(a,"dir")??e?.types[i]?.dir??G;if(/\/junction(?:\/|$)/.test(i))switch(t){case se:return se|G|Y;case G:return se|G|ae;case Y:return Y|ae|G;case ae:return Y|ae|se;default:return se|G|Y}return t===5||t===6||t===9||t===10?t:t===Y||t===ae?Y|ae:se|G}function Rs(a,e,i){let{segment:t,junction:n}=Tc(e.basePath,i);switch(a&15){case 0:case se:case G:case se|G:return[R(t,[{key:"dir",value:String(G)}])];case Y:case ae:case Y|ae:return[R(t,[{key:"dir",value:String(Y)}])];case se|Y:return[R(t,[{key:"dir",value:"5"}])];case G|Y:return[R(t,[{key:"dir",value:"6"}])];case se|ae:return[R(t,[{key:"dir",value:"9"}])];case G|ae:return[R(t,[{key:"dir",value:"10"}])];case se|G|Y:return[R(n,[{key:"dir",value:String(se)}])];case se|G|ae:return[R(n,[{key:"dir",value:String(G)}])];case Y|ae|G:return[R(n,[{key:"dir",value:String(Y)}])];case Y|ae|se:return[R(n,[{key:"dir",value:String(ae)}])];case 15:return[R(t,[{key:"dir",value:String(G)}]),R(t,[{key:"dir",value:String(Y)}])];default:return[R(t,[{key:"dir",value:String(G)}])]}}function Ms(a,e,i,t,n){let r=[],s=!1,o=0;for(let d of a)Pc(d.path)?(s=!0,o|=Cc(d,n)):r.push(te(d));if(t&&!s)return a.map(te);let c=(e|o)&15,l=Rs(c,i,n);return wr(r,l)}function wr(a,e){let i=a.slice(),t=i.findIndex(n=>n.kind==="turf"||n.kind==="area");return t>=0?i.splice(t,0,...e):i.push(...e),i}function vr(a,e,i){return a?e.kind==="cable"?a.some(t=>Ls(t,e)):e.kind==="pipe"?a.some(t=>vc(t.path)&&Es(t,i)===e.pipingLayer):a.some(t=>Mc(t.path)):!1}function Ds(a){let e=[],i=new Map,t=new Map;for(let n of a){let r=Math.round(n.x),s=Math.round(n.y),o=bt(r,s);if(!i.has(o)){let c={x:r,y:s};i.set(o,c),e.push(c),t.set(o,0)}}for(let n of e){let r=bt(n.x,n.y),s=t.get(r)??0;for(let o of Ps)i.has(bt(n.x+o.dx,n.y+o.dy))&&(s|=o.dir);t.set(r,s)}return{ordered:e,byKey:i,masks:t}}function Tn(a,e){let i=a.startsWith(e)?a.slice(e.length).replace(/^\/+/,""):a;return i?i.replace(/\//g," · "):a.split("/").at(-1)||a}function xr(a){let e=[{kind:"cable",basePath:"/obj/structure/cable",pipingLayer:2,label:"Default Cable"},{kind:"cable",basePath:"/obj/structure/cable/yellow",pipingLayer:2,color:"#ffd447",label:"Yellow"},{kind:"cable",basePath:"/obj/structure/cable/red",pipingLayer:2,color:"#ff4d4d",label:"Red (HV)"},{kind:"cable",basePath:"/obj/structure/cable/blue",pipingLayer:2,color:"#4da6ff",label:"Blue"},{kind:"cable",basePath:"/obj/structure/cable/green",pipingLayer:2,color:"#4dff88",label:"Green"}],i=[{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/smart/manifold4w/supply/hidden",pipingLayer:4,color:"#0099ff",label:"Smart Supply (hidden)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/smart/manifold4w/scrubbers/hidden",pipingLayer:2,color:"#ff3333",label:"Smart Scrubbers (hidden)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/smart/manifold4w/general/visible",pipingLayer:3,label:"Smart General (visible)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/simple/supply/hidden",pipingLayer:2,label:"Classic Supply (hidden)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/simple/scrubbers/hidden",pipingLayer:2,label:"Classic Scrubbers (hidden)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/simple/general/visible",pipingLayer:2,label:"Classic General (visible)"}],t=[{kind:"disposal",basePath:"/obj/structure/disposalpipe/segment",pipingLayer:2,label:"Disposal Segment"}];if(!a?.types)return{cable:e,pipe:i,disposal:t};let n=Object.keys(a.types),r=[],s=new Set,o=["/obj/structure/cable","/obj/structure/cable/yellow","/obj/structure/cable/red","/obj/structure/cable/blue","/obj/structure/cable/green","/obj/structure/cable/orange","/obj/structure/cable/cyan","/obj/structure/cable/white"],c=S=>{if(s.has(S)||!a.types[S])return;s.add(S);let _=a.types[S];r.push({kind:"cable",basePath:S,pipingLayer:2,color:_?.color??void 0,label:S==="/obj/structure/cable"?"cable (default)":Tn(S,"/obj/structure/cable")})};for(let S of o)c(S);for(let S of n){if(r.length>=12)break;if(!Ts.test(S))continue;let _=S.slice(20);!_||_.split("/").length>3||/\/(?:debug|abstract|broken|multiz|coil)/i.test(_)||c(S)}let l=[],d=new Set,h="/obj/machinery/atmospherics/pipe/smart/manifold4w",p=[`${h}/supply/hidden`,`${h}/scrubbers/hidden`,`${h}/general/hidden`,`${h}/general/visible`,`${h}/supply/visible`,`${h}/scrubbers/visible`,`${h}/cyan/hidden`,`${h}/orange/hidden`,`${h}/yellow/hidden`,`${h}/green/hidden`,`${h}/purple/hidden`,`${h}/dark/hidden`],b=S=>{let _=S.replace(ni,""),z=a.types[_]?_:S;if(d.has(z))return;d.add(z);let H=a.types[z],D=H?.piping_layer,F=ni.exec(z),q=typeof D=="number"&&D>=1&&D<=5?D:F?Number(F[1]):z.includes("/supply")?4:z.includes("/scrubbers")?2:3;l.push({kind:"pipe",basePath:z,pipingLayer:q,color:H?.color??void 0,label:`Smart · ${Tn(z,h)}`})};for(let S of p)a.types[S]&&b(S);for(let S of n){if(l.length>=14)break;(S===h||S.startsWith(`${h}/`))&&b(S)}let v=[],w=new Set,x="/obj/machinery/atmospherics/pipe/simple",y=[`${x}/supply/hidden`,`${x}/scrubbers/hidden`,`${x}/hidden/supply`,`${x}/hidden/scrubbers`,`${x}/general/hidden`,`${x}/general/visible`,`${x}/visible`,`${x}/hidden`,x],T=S=>{let _=S.replace(ni,""),z=a.types[_]?_:S;if(w.has(z)||!a.types[z])return;w.add(z);let H=a.types[z],D=H?.piping_layer,F=typeof D=="number"&&D>=1&&D<=5?D:2;v.push({kind:"pipe",basePath:z,pipingLayer:F,color:H?.color??void 0,label:`Classic · ${Tn(z,x)}`})};for(let S of y)T(S);for(let S of n){if(v.length>=10)break;if(S===x||S.startsWith(`${x}/`)){if(/\/(?:insulated|heat_exchanging|abstract|broken)/i.test(S))continue;T(S)}}let k=[...l,...v],M=[],P=new Set,L=["/obj/structure/disposalpipe/segment",...n.filter(S=>/^\/obj\/structure\/disposalpipe\/segment(?:\/|$)/.test(S))];for(let S of L)if(!(P.has(S)||!a.types[S])&&(P.add(S),M.push({kind:"disposal",basePath:S,pipingLayer:2,label:Tn(S,"/obj/structure/disposalpipe")}),M.length>=6))break;return{cable:r.length?r:e,pipe:k.length?k:i,disposal:M.length?M:t}}function Is(a,e,i,t){let n=e.filter(p=>a.contains(Math.round(p.x),Math.round(p.y)));if(n.length===0)return 0;let{ordered:r,byKey:s,masks:o}=Ds(n),c=new Map;for(let p of r){let b=bt(p.x,p.y),v=o.get(b)??0;for(let w of Ps){let x=p.x+w.dx,y=p.y+w.dy;if(!a.contains(x,y))continue;let T=bt(x,y);if(s.has(T))continue;let k=a.getStack(x,y);if(vr(k,i,t)){v|=w.dir;let M=c.get(T);M?M.addMask|=w.opp:c.set(T,{x,y,addMask:w.opp})}}o.set(b,v)}let l=new Set(s.keys()),d=[];for(let p of r){let b=a.getStack(p.x,p.y);if(!b)continue;let v=o.get(bt(p.x,p.y))??0,w;i.kind==="cable"?w=ks(b,v,i,t):i.kind==="pipe"?w=Ss(b,v,i,!1,t,a,p.x,p.y,l):w=Ms(b,v,i,!1,t),d.push({x:p.x,y:p.y,nextStack:w})}for(let p of c.values()){let b=a.getStack(p.x,p.y);if(!b)continue;let v;i.kind==="cable"?v=ks(b,p.addMask,i,t):i.kind==="pipe"?v=Ss(b,p.addMask,i,!0,t,a,p.x,p.y,l):v=Ms(b,p.addMask,i,!0,t),d.push({x:p.x,y:p.y,nextStack:v})}let h=0;a.beginBatch(`smart_${i.kind}`);try{for(let p of d)a.setTileStack(p.x,p.y,p.nextStack)&&h++}finally{a.commitBatch()}return h}function _c(a,e,i){if(!a.length)return[];let{ordered:t,masks:n}=Ds(a),r=[];for(let s of t){let o=n.get(bt(s.x,s.y))??0,c;e.kind==="cable"?c=br(o).map(l=>mr(e,l)):e.kind==="pipe"?c=[As(o,e,i)]:c=Rs(o,e,i),r.push({x:s.x,y:s.y,prefabs:c})}return r}function kr(a,e,i){let t=_c(a,e,i),n=[];for(let r of t)for(let s of r.prefabs)n.push(s);return n}var Lc=1500,Cn=25e3,Ec=1e4,Sr=5e3,Ac=250,_n=64;function Te(a,e){return document.documentElement.lang?.toLowerCase().startsWith("zh")?a:e}function Mr(){if(window.parent===window)return!1;try{return new URLSearchParams(window.location.search).get("embed")==="1"}catch{return!1}}function zs(a){if(!a)return"";try{let e=new URL(a,window.location.origin);return e.searchParams.set("autoconnect","1"),e.searchParams.set("player","Mapper"),e.href}catch{return a}}function Rc(a){if(!a||!a.trim())return"";try{let e=new URL(a.trim(),window.location.origin);if(e.protocol==="http:"||e.protocol==="https:")return e.href}catch{}return""}function Ci(a){if(a==null)return"null";if(typeof a=="string")return a;if(typeof a=="number"||typeof a=="boolean")return String(a);try{return JSON.stringify(a)}catch{return String(a)}}function Bs(a){if(!a||typeof a!="object")return null;let e=a,i=typeof e.path=="string"?e.path:typeof e.type=="string"?e.type:typeof e.type_path=="string"?e.type_path:"";if(!i)return null;let t=[];if(Array.isArray(e.vars)){for(let n of e.vars)if(n&&typeof n=="object"){let r=n,s=typeof r.key=="string"?r.key:typeof r.name=="string"?r.name:"";s&&t.push({key:s,value:Ci(r.value)})}}else if(e.vars&&typeof e.vars=="object")for(let[n,r]of Object.entries(e.vars))t.push({key:n,value:Ci(r)});return{kind:typeof e.kind=="string"&&e.kind?e.kind:Ae(i),path:i,vars:t}}function Dc(a){let e=[];if(Array.isArray(a))e=a;else if(a&&typeof a=="object"){let t=a,n=t.atoms??t.objects??t.items??t.contents;if(Array.isArray(n))e=n;else{let r=[];Array.isArray(t.movables)&&r.push(...t.movables),t.turf&&typeof t.turf=="object"&&r.push(t.turf),t.area&&typeof t.area=="object"&&r.push(t.area),e=r}}if(!Array.isArray(e))return[];let i=[];for(let t of e){if(!t||typeof t!="object")continue;let n=t,r=n.id??n.obj_id??n.ref;if(r==null)continue;let s=String(n.path??n.type??n.type_path??"/datum");i.push({id:typeof r=="number"||typeof r=="string"?r:String(r),path:s,name:typeof n.name=="string"?n.name:void 0,icon_state:typeof n.icon_state=="string"?n.icon_state:void 0,dir:typeof n.dir=="number"?n.dir:void 0,kind:typeof n.kind=="string"?n.kind:Ae(s)})}return i}function Ic(a){let e=a&&typeof a=="object"?a:{},i=String(e.id??e.obj_id??""),t=String(e.path??e.type??e.type_path??""),n=typeof e.name=="string"?e.name:"",r=typeof e.kind=="string"&&e.kind?e.kind:Ae(t),s=new Map,o=(l,d)=>{if(!(!l||typeof l!="object")){if(Array.isArray(l)){for(let h of l){if(!h||typeof h!="object")continue;let p=h,b=typeof p.name=="string"?p.name:typeof p.key=="string"?p.key:"";if(!b)continue;let v=Ci(p.value),w=p.default!==void 0?Ci(p.default):void 0,x=typeof p.is_own=="boolean"?p.is_own:typeof p.modified=="boolean"?p.modified:typeof p.overridden=="boolean"?p.overridden:d,y=s.get(b);s.set(b,{name:b,value:v,defaultValue:w??y?.defaultValue??(x?void 0:v),isOwn:x||!!y?.isOwn})}return}for(let[h,p]of Object.entries(l)){let b=Ci(p),v=s.get(h);d?s.set(h,{name:h,value:b,defaultValue:v?.defaultValue,isOwn:!0}):v?v.defaultValue=b:s.set(h,{name:h,value:b,defaultValue:b,isOwn:!1})}}};o(e.default_vars??e.defaults,!1),o(e.vars,!1),o(e.own_vars??e.overrides??e.modified_vars,!0);let c=Array.from(s.values()).sort((l,d)=>l.isOwn!==d.isOwn?l.isOwn?-1:1:l.name.localeCompare(d.name));return{id:i,path:t,name:n,kind:r,vars:c}}var Ln=class{constructor(e,i){this.cb=e;this.signal=i;this.barEl=u("div","wb-live-bar"),this.barEl.hidden=!0,this.splitUrlBadge=u("span","wb-live-split-url mono",""),this.splitOpenTabLink=u("a","wb-icon-mini","↗"),this.splitOpenTabLink.target="_blank",this.splitOpenTabLink.rel="noopener noreferrer",this.splitOpenTabLink.title=f("liveOpenTab");let t=u("button","wb-icon-mini","↻");t.type="button",t.title=f("liveReloadView"),t.onclick=()=>{if(this.iframeLoadedUrl){let s=this.iframeLoadedUrl;this.iframeEl.src="about:blank",requestAnimationFrame(()=>{!this.signal.aborted&&this.splitOpen&&(this.iframeEl.src=s)})}};let n=u("button","wb-icon-mini","×");n.type="button",n.title=f("liveSplitClose"),n.onclick=()=>{this.setSplitOpen(!1)},this.iframeEl=u("iframe","wb-live-iframe"),this.iframeEl.setAttribute("title",f("liveWebGpuView")),this.iframeEl.setAttribute("allow","fullscreen; pointer-lock");let r=u("div","wb-live-split-head",u("span","wb-live-split-title",f("liveWebGpuView")),this.splitUrlBadge,u("div","wb-live-split-acts",t,this.splitOpenTabLink,n));this.splitPaneEl=u("section","wb-live-split",r,this.iframeEl),this.splitPaneEl.hidden=!0,this.splitResizerEl=u("div","wb2-resizer wb-live-split-resizer"),this.splitResizerEl.hidden=!0,this.wireSplitResizer(),this.vvHeadEl=u("div","wb-insp-head wb-vv-head"),this.vvAtomsEl=u("div","wb-vv-atoms-sec"),this.vvVarsEl=u("div","wb-vv-vars-sec"),this.vvPanelEl=u("div","wb-vv-panel",this.vvHeadEl,this.vvAtomsEl,this.vvVarsEl),i.addEventListener("abort",()=>{this.stopPolling(),this.stopBootTimer(),this.startAbortCtrl?.abort(),this.startAbortCtrl=null},{once:!0}),this.renderBar(),this.renderVvPanel()}cb;signal;barEl;splitPaneEl;splitResizerEl;vvPanelEl;barOpen=!1;splitOpen=!1;logsExpanded=!1;phase="idle";paused=!0;tick=0;httpUrl="";errorMsg="";bootLogs=[];snapshots=[];selectedSnapshot="";checkpointSeq=1;busyAction=!1;stopping=!1;checkedInitialStatus=!1;attachUrlValue="http://127.0.0.1:8380";attachTokenValue="";checkpointInputValue="";pollTimer=0;pollInFlight=!1;bootElapsedTimer=0;bootStartedAtMs=0;elapsedMs=0;startAbortCtrl=null;sessionOpSeq=0;iframeEl;iframeLoadedUrl="";splitUrlBadge;splitOpenTabLink;vvTile=null;vvAtoms=[];vvSelectedId=null;vvSelectedObj=null;vvTileLoading=!1;vvObjLoading=!1;vvVarFilter="";vvError="";renderedPhase=null;statusPillEl=null;pushBtnEl=null;bootPillEl=null;bootTailEl=null;bootLogsEl=null;vvHeadEl;vvAtomsEl;vvVarsEl;get isOpen(){return this.barOpen}get isActive(){return this.phase==="booting"||this.phase==="ready"}get isReady(){return this.phase==="ready"}get isSplitOpen(){return this.splitOpen&&this.phase==="ready"&&!!this.httpUrl}get currentPhase(){return this.phase}toggleBar(){this.barOpen=!this.barOpen,this.barEl.hidden=!this.barOpen,this.barOpen&&!this.checkedInitialStatus&&!W.demo&&(this.checkedInitialStatus=!0,this.fetchStatus(!0)),this.renderBar(),this.cb.onStateChanged()}openBar(){this.barOpen||(this.barOpen=!0,this.barEl.hidden=!1,!this.checkedInitialStatus&&!W.demo&&(this.checkedInitialStatus=!0,this.fetchStatus(!0)),this.renderBar(),this.cb.onStateChanged())}setSplitOpen(e){let i=e&&this.phase==="ready"&&!!this.httpUrl;this.splitOpen=i,this.splitPaneEl.hidden=!i,this.splitResizerEl.hidden=!i,i&&this.syncIframeUrl(),this.renderBar(),this.cb.onStateChanged()}notifyDocDirtyChanged(){this.barOpen&&this.phase==="ready"&&this.renderBar()}onTileSelected(e){if(!e)return;let i=this.cb.getDoc().z,t=!this.vvTile||this.vvTile.x!==e.x||this.vvTile.y!==e.y||this.vvTile.z!==i;this.vvTile={x:e.x,y:e.y,z:i},this.phase==="ready"&&t?this.inspectLiveTile(e.x,e.y,i):t&&this.renderVvPanel()}async inspectLiveTile(e,i,t=this.cb.getDoc().z){if(this.vvTile={x:e,y:i,z:t},this.phase!=="ready"){this.renderVvPanel();return}this.vvTileLoading=!0,this.vvError="",this.renderVvPanel();try{let n=await W.request("atelier/live/vv/tile",{query:{x:e,y:i,z:t},signal:this.signal});if(this.signal.aborted||!this.vvTile||this.vvTile.x!==e||this.vvTile.y!==i||this.vvTile.z!==t)return;if(this.vvAtoms=Dc(n),this.vvSelectedId&&this.vvAtoms.some(r=>String(r.id)===this.vvSelectedId))this.inspectLiveObj(this.vvSelectedId);else if(this.vvAtoms.length>0){let r=String(this.vvAtoms[0].id);this.vvSelectedId=r,this.inspectLiveObj(r)}else this.vvSelectedId=null,this.vvSelectedObj=null}catch(n){if(this.signal.aborted)return;this.vvError=n.message||f("error"),this.vvAtoms=[],this.vvSelectedId=null,this.vvSelectedObj=null}finally{this.vvTileLoading=!1,this.renderVvPanel()}}async inspectLiveObj(e){let i=String(e);if(this.vvSelectedId=i,this.phase==="ready"){this.vvObjLoading=!0,this.renderVvPanel();try{let t=await W.request("atelier/live/vv/obj",{query:{id:i},signal:this.signal});if(this.signal.aborted||this.vvSelectedId!==i)return;this.vvSelectedObj=Ic(t)}catch(t){if(this.signal.aborted)return;O(t.message||f("error"),!0)}finally{this.vvObjLoading=!1,this.renderVvPanel()}}}startPolling(){this.pollTimer||this.signal.aborted||(this.pollTimer=window.setInterval(()=>{if(this.signal.aborted){this.stopPolling();return}this.phase==="booting"||this.phase==="ready"?this.fetchStatus(!1):this.stopPolling()},Lc))}stopPolling(){this.pollTimer&&(clearInterval(this.pollTimer),this.pollTimer=0)}startBootTimer(){this.bootElapsedTimer||this.signal.aborted||(this.bootElapsedTimer=window.setInterval(()=>{if(this.signal.aborted||this.phase!=="booting"){this.stopBootTimer();return}this.bootPillEl&&(this.bootPillEl.textContent=this.formatBootPillText())},1e3))}stopBootTimer(){this.bootElapsedTimer&&(clearInterval(this.bootElapsedTimer),this.bootElapsedTimer=0)}formatBootPillText(){let e=this.bootStartedAtMs>0?Math.max(this.elapsedMs,Date.now()-this.bootStartedAtMs):this.elapsedMs,i=Math.max(0,Math.floor(e/1e3));return`${f("liveBooting")} (${i}s)`}createTimedSignal(e){let i=new AbortController,t=!1,n=()=>i.abort();this.signal.aborted?i.abort():this.signal.addEventListener("abort",n,{once:!0});let r=window.setTimeout(()=>{t=!0,i.abort()},e);return{controller:i,isTimedOut:()=>t,cleanup:()=>{clearTimeout(r),this.signal.removeEventListener("abort",n)}}}applyStatus(e){let i=(e.state??e.status??"").toLowerCase(),t=this.phase,n=e.boot_logs??e.logs;Array.isArray(n)&&(this.bootLogs=n.slice(-200)),i==="exited"?(this.phase="error",this.errorMsg=e.error||(e.exit_code!==void 0&&e.exit_code!==null?`Live VM exited (code ${e.exit_code})`:f("liveStartError")),this.stopPolling(),this.stopBootTimer(),this.bootStartedAtMs=0,this.elapsedMs=0,this.splitOpen&&(this.splitOpen=!1,this.splitPaneEl.hidden=!0,this.splitResizerEl.hidden=!0)):i==="error"||i==="failed"||e.error?(this.phase="error",this.errorMsg=e.error||f("liveStartError"),this.stopPolling(),this.stopBootTimer(),this.bootStartedAtMs=0,this.elapsedMs=0,this.splitOpen&&(this.splitOpen=!1,this.splitPaneEl.hidden=!0,this.splitResizerEl.hidden=!0)):i==="starting"||i==="booting"||i==="compiling"?(this.phase="booting",this.errorMsg="",typeof e.elapsed_ms=="number"&&Number.isFinite(e.elapsed_ms)&&e.elapsed_ms>=0?(this.elapsedMs=e.elapsed_ms,this.bootStartedAtMs=Date.now()-e.elapsed_ms):this.bootStartedAtMs||(this.bootStartedAtMs=Date.now()),this.startPolling(),this.startBootTimer()):i==="ready"||i==="paused"||i==="running"||e.active===!0?(this.phase="ready",this.errorMsg="",this.stopBootTimer(),this.bootStartedAtMs=0,this.elapsedMs=0,this.startPolling()):(this.phase="idle",this.errorMsg="",this.stopPolling(),this.stopBootTimer(),this.bootStartedAtMs=0,this.elapsedMs=0,this.splitOpen&&(this.splitOpen=!1,this.splitPaneEl.hidden=!0,this.splitResizerEl.hidden=!0)),typeof e.paused=="boolean"?this.paused=e.paused:i==="paused"?this.paused=!0:(i==="running"||e.running===!0)&&(this.paused=!1);let r=e.tick??e.ticks??e.tick_count;typeof r=="number"&&Number.isFinite(r)&&(this.tick=r);let s=Rc(e.http_url??e.target_url??e.url);s?this.httpUrl=s:this.phase==="idle"&&(this.httpUrl="",this.iframeLoadedUrl="",this.iframeEl.src="about:blank");let o=e.snapshots??e.checkpoints;if(Array.isArray(o)&&(this.snapshots=o,o.length>0&&!o.includes(this.selectedSnapshot)&&(this.selectedSnapshot=o[o.length-1])),this.splitOpen&&this.phase==="ready"&&this.httpUrl&&this.syncIframeUrl(),t!=="ready"&&this.phase==="ready"){let c=this.cb.getSelectedTile();c&&this.inspectLiveTile(c.x,c.y,this.cb.getDoc().z)}this.renderBar(t!==this.phase),t!==this.phase&&(this.renderVvPanel(),this.cb.onStateChanged())}syncIframeUrl(){if(!this.httpUrl)return;let e=zs(this.httpUrl);this.splitUrlBadge.textContent=this.httpUrl,this.splitOpenTabLink.href=e,this.iframeLoadedUrl!==e&&(this.iframeLoadedUrl=e,this.iframeEl.src=e)}async fetchStatus(e=!1){if(this.pollInFlight||this.signal.aborted||W.demo)return;let i=this.sessionOpSeq;this.pollInFlight=!0;try{let t=await W.request("atelier/live/status",{signal:this.signal});if(this.signal.aborted||i!==this.sessionOpSeq)return;this.applyStatus(t??{})}catch(t){if(this.signal.aborted||i!==this.sessionOpSeq)return;if(!e){let n=t.status;(n===404||n===501)&&this.stopPolling()}}finally{this.pollInFlight=!1}}async startManaged(){if(this.busyAction||this.stopping)return;if(W.demo){O(f("liveDemoUnavailable"),!0);return}let e=++this.sessionOpSeq,i=this.createTimedSignal(Cn);this.startAbortCtrl=i.controller,this.busyAction=!0,this.errorMsg="",this.bootLogs=[],this.bootStartedAtMs=Date.now(),this.elapsedMs=0,this.phase="booting",this.logsExpanded=!0,this.startBootTimer(),this.renderBar(),this.cb.onStateChanged();try{let t=this.cb.getDoc(),n=this.cb.getIndex(),r=await W.request("atelier/live/start",{method:"POST",body:{...n?.dme?{dme:n.dme}:{},...t.path?{map_path:t.path}:{},start_paused:!0},signal:i.controller.signal});if(this.signal.aborted||e!==this.sessionOpSeq)return;this.applyStatus(r??{state:"booting"}),(this.phase==="booting"||this.phase==="ready")&&(this.startPolling(),O(f("liveStartedToast")))}catch(t){if(this.signal.aborted||e!==this.sessionOpSeq)return;this.phase="error",this.errorMsg=i.isTimedOut()?`Live start request timed out after ${Math.round(Cn/1e3)}s — check Studio logs or workspace .dme and retry.`:t.message||f("liveStartError"),this.stopPolling(),this.stopBootTimer(),O(this.errorMsg,!0)}finally{i.cleanup(),this.startAbortCtrl===i.controller&&(this.startAbortCtrl=null),e===this.sessionOpSeq&&(this.busyAction=!1,this.renderBar(),this.renderVvPanel(),this.cb.onStateChanged())}}async attachExisting(){if(this.busyAction||this.stopping)return;if(W.demo){O(f("liveDemoUnavailable"),!0);return}let e=this.attachUrlValue.trim();if(!e){O(f("liveAttachUrlHint"),!0);return}let i=++this.sessionOpSeq,t=this.createTimedSignal(Cn);this.startAbortCtrl=t.controller,this.busyAction=!0,this.errorMsg="",this.bootLogs=[],this.bootStartedAtMs=Date.now(),this.elapsedMs=0,this.phase="booting",this.startBootTimer(),this.renderBar(),this.cb.onStateChanged();try{let n=await W.request("atelier/live/start",{method:"POST",body:{target_url:e,...this.attachTokenValue.trim()?{admin_token:this.attachTokenValue.trim()}:{}},signal:t.controller.signal});if(this.signal.aborted||i!==this.sessionOpSeq)return;this.applyStatus(n??{state:"ready",http_url:e}),(this.phase==="booting"||this.phase==="ready")&&(this.startPolling(),O(f("liveAttachedToast")))}catch(n){if(this.signal.aborted||i!==this.sessionOpSeq)return;this.phase="error",this.errorMsg=t.isTimedOut()?`Live attach request timed out after ${Math.round(Cn/1e3)}s.`:n.message||f("liveStartError"),this.stopPolling(),this.stopBootTimer(),O(this.errorMsg,!0)}finally{t.cleanup(),this.startAbortCtrl===t.controller&&(this.startAbortCtrl=null),i===this.sessionOpSeq&&(this.busyAction=!1,this.renderBar(),this.renderVvPanel(),this.cb.onStateChanged())}}async stop(){if(this.stopping)return;this.sessionOpSeq++,this.stopping=!0,this.stopPolling(),this.stopBootTimer(),this.startAbortCtrl?.abort(),this.startAbortCtrl=null,this.busyAction=!0,this.renderBar();let e=this.createTimedSignal(Ec);try{W.demo||await W.request("atelier/live/stop",{method:"POST",body:{},signal:e.controller.signal})}catch(i){!this.signal.aborted&&!e.isTimedOut()&&O(i.message||f("error"),!0)}finally{e.cleanup(),this.stopping=!1,this.busyAction=!1,this.phase="idle",this.paused=!0,this.tick=0,this.bootStartedAtMs=0,this.elapsedMs=0,this.httpUrl="",this.iframeLoadedUrl="",this.iframeEl.src="about:blank",this.bootLogs=[],this.errorMsg="",this.splitOpen=!1,this.splitPaneEl.hidden=!0,this.splitResizerEl.hidden=!0,this.vvAtoms=[],this.vvSelectedId=null,this.vvSelectedObj=null,this.renderBar(),this.renderVvPanel(),this.cb.onStateChanged(),O(f("liveStoppedToast"))}}async runLivePost(e,i={},t){if(!(this.busyAction||this.signal.aborted)){this.busyAction=!0,this.renderBar();try{let n=await W.request(e,{method:"POST",body:i,signal:this.signal});if(this.signal.aborted)return;if(n&&typeof n=="object"){typeof n.paused=="boolean"&&(this.paused=n.paused);let r=n.tick??n.ticks??n.tick_count;typeof r=="number"&&Number.isFinite(r)&&(this.tick=r),Array.isArray(n.snapshots)&&(this.snapshots=n.snapshots)}return t&&O(t),n}catch(n){this.signal.aborted||O(n.message||f("error"),!0);return}finally{this.busyAction=!1,this.renderBar()}}}async togglePauseResume(){this.paused?await this.runLivePost("atelier/live/resume",{})!==void 0&&(this.paused=!1,this.renderBar()):await this.runLivePost("atelier/live/pause",{})!==void 0&&(this.paused=!0,this.renderBar())}resolveControlTargetCoords(){let e=this.cb.getDoc(),i=this.cb.getSelectedTile();if(i)return{x:Math.max(1,Math.min(e.width,Math.round(i.x))),y:Math.max(1,Math.min(e.height,Math.round(i.y))),z:e.z};let t=this.cb.getViewportCaptureBounds(),n=Math.round(t.x+Math.max(0,t.width-1)/2),r=Math.round(t.y+Math.max(0,t.height-1)/2);return{x:Math.max(1,Math.min(e.width,n)),y:Math.max(1,Math.min(e.height,r)),z:t.z||e.z}}focusLiveIframe(){this.splitOpen&&requestAnimationFrame(()=>{if(!(this.signal.aborted||!this.splitOpen))try{this.iframeEl.focus(),this.iframeEl.contentWindow?.focus()}catch{}})}async waitForLiveClientConnected(e=Sr){let i=Date.now()+e;for(;!this.signal.aborted&&Date.now()<i;){try{let t=await W.request("atelier/live/clients",{signal:this.signal});if(Array.isArray(t?.clients)&&t.clients.length>0)return!0}catch{}await new Promise(t=>{let n=window.setTimeout(t,Ac),r=()=>{clearTimeout(n),t()};this.signal.aborted?(clearTimeout(n),t()):this.signal.addEventListener("abort",r,{once:!0})})}return!1}isNoConnectedClientError(e){if(!e||typeof e!="object")return!1;let i=e.status,t=e instanceof Error?e.message:String(e);return i===409&&t.includes("no_connected_client")}async invokeLiveControl(e,i){if(this.busyAction||this.signal.aborted||this.phase!=="ready")return;i.ensureSplitVisibleIfLoaded&&this.iframeLoadedUrl&&!this.splitOpen&&this.httpUrl&&this.setSplitOpen(!0);let t=n=>{typeof n?.paused=="boolean"&&(this.paused=n.paused),O(i.formatSuccess(n)),this.splitOpen&&this.focusLiveIframe(),this.vvTile&&this.inspectLiveTile(this.vvTile.x,this.vvTile.y,this.vvTile.z)};this.busyAction=!0,this.renderBar(),this.renderVvPanel();try{let n=await W.request("atelier/live/control",{method:"POST",body:e,signal:this.signal});if(this.signal.aborted)return;t(n??{})}catch(n){if(this.signal.aborted)return;if(this.isNoConnectedClientError(n)){let r=Mr()&&!!this.httpUrl;r?this.openNativeGameWindow():(this.httpUrl&&!this.splitOpen&&this.setSplitOpen(!0),O(Te("已打开实时画面，正在等待客户端自动连入…","Opened Live View — waiting for client to auto-connect…")));let s=await this.waitForLiveClientConnected(r?Math.max(Sr,12e3):Sr);if(this.signal.aborted)return;if(s)try{let o=await W.request("atelier/live/control",{method:"POST",body:e,signal:this.signal});if(this.signal.aborted)return;t(o??{});return}catch(o){this.signal.aborted||O(o.message||f("error"),!0);return}O(Te(`实时客户端尚未连入，请等待画面连接后再点击一次「${i.retryLabel}」`,`No live client connected yet — click "${i.retryLabel}" again once Live View connects.`),!0);return}O(n.message||f("error"),!0)}finally{this.busyAction=!1,this.renderBar(),this.renderVvPanel()}}async controlHumanAtTarget(){let e=this.resolveControlTargetCoords();await this.invokeLiveControl({action:"human",x:e.x,y:e.y,z:e.z,resume:!0},{retryLabel:Te("操控角色","Control Character"),ensureSplitVisibleIfLoaded:!0,formatSuccess:i=>Te(`已切换操控角色 ${i.mob_path||"/mob"} @ (${i.x??e.x}, ${i.y??e.y}, Z${i.z??e.z}) — 可直接使用 WASD 移动`,`Controlling ${i.mob_path||"/mob"} @ (${i.x??e.x}, ${i.y??e.y}, Z${i.z??e.z}) — use WASD to move`)})}async controlGhostAtTarget(){let e=this.resolveControlTargetCoords();await this.invokeLiveControl({action:"ghost",x:e.x,y:e.y,z:e.z,resume:!0},{retryLabel:Te("自由视角","Free Ghost"),ensureSplitVisibleIfLoaded:!0,formatSuccess:i=>Te(`已切换自由观察视角 @ (${i.x??e.x}, ${i.y??e.y}, Z${i.z??e.z})`,`Free Ghost camera active @ (${i.x??e.x}, ${i.y??e.y}, Z${i.z??e.z})`)})}async teleportToSelectedTile(){let e=this.resolveControlTargetCoords();await this.invokeLiveControl({action:"teleport",x:e.x,y:e.y,z:e.z,resume:!1},{retryLabel:Te("传送到此格","Teleport Here"),ensureSplitVisibleIfLoaded:!0,formatSuccess:i=>Te(`已传送到 (${i.x??e.x}, ${i.y??e.y}, Z${i.z??e.z})`,`Teleported to (${i.x??e.x}, ${i.y??e.y}, Z${i.z??e.z})`)})}async possessLiveMob(e){let i=Number(e);Number.isFinite(i)&&await this.invokeLiveControl({action:"possess",mob_id:i,resume:!0},{retryLabel:Te("附身控制","Possess"),ensureSplitVisibleIfLoaded:!0,formatSuccess:t=>Te(`已附身控制 #${t.mob_id??i} (${t.mob_path||"/mob"})`,`Possessing #${t.mob_id??i} (${t.mob_path||"/mob"})`)})}openNativeGameWindow(){!this.httpUrl||!Mr()||(window.parent.postMessage({type:"dmrun:open-native-game",url:this.httpUrl,playerName:"Mapper",title:"DMRun Live Mapping"},window.location.origin),O(Te("已打开原生客户端窗口（Mapper）","Opened native client window (Mapper)")))}async stepTicks(e){await this.runLivePost("atelier/live/step",{ticks:e})!==void 0&&(this.paused=!0,await this.fetchStatus(!0),this.vvTile&&this.inspectLiveTile(this.vvTile.x,this.vvTile.y,this.vvTile.z))}async saveCheckpoint(){let i=this.checkpointInputValue.trim()||`pre-test-${this.checkpointSeq++}`;await this.runLivePost("atelier/live/snapshot/save",{name:i},f("liveCheckpointSaved").replace("{name}",i))!==void 0&&(this.snapshots.includes(i)||(this.snapshots=[...this.snapshots,i]),this.selectedSnapshot=i,this.checkpointInputValue="",this.renderBar())}async rewindCheckpoint(){let e=this.selectedSnapshot||this.snapshots[this.snapshots.length-1];if(!e){O(f("liveNoCheckpoint"),!0);return}await this.runLivePost("atelier/live/snapshot/restore",{name:e},f("liveRewound").replace("{name}",e))!==void 0&&(this.paused=!0,await this.fetchStatus(!0),this.vvTile&&this.inspectLiveTile(this.vvTile.x,this.vvTile.y,this.vvTile.z))}async pushEditsToLive(){let e=this.cb.getDoc(),i=e.buildDiffEdits(!1);if(i.length===0){let n=this.cb.getSelectionRect();if(n){let r=Math.min(_n,n.width),s=Math.min(_n,n.height);for(let o=0;o<s;o++)for(let c=0;c<r;c++){let l=n.x+c,d=n.y+o,h=e.getStack(l,d);h&&i.push({x:l,y:d,z:e.z,stack:h.map(te)})}}else{let r=this.cb.getSelectedTile();if(r){let s=e.getStack(r.x,r.y);s&&i.push({x:r.x,y:r.y,z:e.z,stack:s.map(te)})}}}if(i.length===0){O(f("liveNothingToPush"));return}await this.runLivePost("atelier/live/patch",{edits:i},f("livePushedToast").replace("{n}",String(i.length)))!==void 0&&this.vvTile&&this.inspectLiveTile(this.vvTile.x,this.vvTile.y,this.vvTile.z)}async captureFromLive(){if(this.busyAction||this.signal.aborted)return;let e=this.cb.getDoc(),i=this.cb.getViewportCaptureBounds(),t=Math.max(1,Math.min(e.width,Math.round(i.x))),n=Math.max(1,Math.min(e.height,Math.round(i.y))),r=i.z||e.z,s=Math.max(1,Math.min(_n,e.width-t+1,Math.round(i.width))),o=Math.max(1,Math.min(_n,e.height-n+1,Math.round(i.height)));this.busyAction=!0,this.renderBar();try{let c=await W.request("atelier/live/capture",{method:"POST",body:{x:t,y:n,z:r,width:s,height:o},signal:this.signal});if(this.signal.aborted)return;let l=this.applyCaptureResponse(e,c,t,n,r,s,o);l>0&&this.cb.onDocMutated(),O(f("liveCapturedToast").replace("{n}",String(l)).replace("{w}",String(s)).replace("{h}",String(o)))}catch(c){this.signal.aborted||O(c.message||f("error"),!0)}finally{this.busyAction=!1,this.renderBar()}}applyCaptureResponse(e,i,t,n,r,s,o){if(!i||typeof i!="object")return 0;let c=0;e.beginBatch("live_capture");try{let l=Array.isArray(i.tiles)?i.tiles:Array.isArray(i.edits)?i.edits:null;if(l)for(let d=0;d<l.length;d++){let h=l[d];if(h){if(!Array.isArray(h)&&typeof h=="object"&&"stack"in h){let p=h,b=Number(p.x),v=Number(p.y),w=p.z!==void 0?Number(p.z):r,y=(Array.isArray(p.stack)?p.stack:[]).map(Bs).filter(T=>T!==null);Number.isFinite(b)&&Number.isFinite(v)&&y.length>0&&e.hasZLoaded(w)&&e.setTileStack(b,v,y,w)&&c++;continue}if(Array.isArray(h)&&d<s*o){let p=d%s,b=Math.floor(d/s),v=t+p,w=n+b,x=h.map(Bs).filter(y=>y!==null);x.length>0&&e.hasZLoaded(r)&&e.setTileStack(v,w,x,r)&&c++}}}}finally{e.commitBatch()}return c}async setLiveVar(e,i,t){if(i.trim())try{if(await W.request("atelier/live/vv/set",{method:"POST",body:{id:/^\d+$/.test(e)?Number(e):e,var:i.trim(),value:t},signal:this.signal}),this.signal.aborted)return;O(`VV ${i.trim()} = ${t}`),await this.inspectLiveObj(e)}catch(n){this.signal.aborted||O(n.message||f("error"),!0)}}async spawnActiveBrushLive(){if(!this.vvTile)return;let e=this.cb.getActiveBrush();try{if(await W.request("atelier/live/vv/spawn",{method:"POST",body:{path:e.path,x:this.vvTile.x,y:this.vvTile.y,z:this.vvTile.z,...e.vars.length?{vars:e.vars}:{}},signal:this.signal}),this.signal.aborted)return;O(f("liveVvSpawned").replace("{path}",e.path)),await this.inspectLiveTile(this.vvTile.x,this.vvTile.y,this.vvTile.z)}catch(i){this.signal.aborted||O(i.message||f("error"),!0)}}async deleteLiveAtom(e){try{if(await W.request("atelier/live/vv/delete",{method:"POST",body:{id:typeof e=="string"&&/^\d+$/.test(e)?Number(e):e},signal:this.signal}),this.signal.aborted)return;this.vvSelectedId===String(e)&&(this.vvSelectedId=null,this.vvSelectedObj=null),O(f("liveVvDeleted").replace("{id}",String(e))),this.vvTile&&await this.inspectLiveTile(this.vvTile.x,this.vvTile.y,this.vvTile.z)}catch(i){this.signal.aborted||O(i.message||f("error"),!0)}}renderBar(e=!0){if(!e&&this.renderedPhase===this.phase){let z=document.activeElement,H=z!==null&&this.barEl.contains(z)&&(z instanceof HTMLInputElement||z instanceof HTMLSelectElement);if(this.phase==="ready"&&H&&this.statusPillEl){let D=(this.paused?f("livePausedStatus"):f("liveRunningStatus")).replace("{tick}",String(this.tick));if(this.statusPillEl.textContent=D,this.statusPillEl.className=`wb-live-pill ${this.paused?"is-paused":"is-running"} mono`,this.pushBtnEl){let F=this.cb.getDoc().totalChangedTiles,q=F>0?`${f("livePushMap")} (${F})`:f("livePushMap");this.pushBtnEl.textContent="↑ "+q}return}if(this.phase==="booting"&&this.bootTailEl){this.bootPillEl&&(this.bootPillEl.textContent=this.formatBootPillText()),this.bootTailEl.textContent=this.bootLogs[this.bootLogs.length-1]??"",this.bootLogsEl&&(this.bootLogsEl.textContent=this.bootLogs.length?this.bootLogs.join(`
`):f("liveBootingWait"),this.bootLogsEl.scrollTop=this.bootLogsEl.scrollHeight);return}}if(this.renderedPhase=this.phase,this.statusPillEl=null,this.pushBtnEl=null,this.bootPillEl=null,this.bootTailEl=null,this.bootLogsEl=null,this.barEl.dataset.phase=this.phase,this.phase==="idle"){let z=u("button","wb-live-btn primary","▶ "+f("liveLaunchManaged"));z.type="button",z.disabled=this.busyAction,z.onclick=()=>{this.startManaged()};let H=ee(this.attachUrlValue,"text");H.className="wb-live-url-inp mono",H.placeholder="http://127.0.0.1:8380",H.oninput=()=>{this.attachUrlValue=H.value};let D=ee(this.attachTokenValue,"password");D.className="wb-live-tok-inp mono",D.placeholder=f("liveAdminTokenOpt"),D.oninput=()=>{this.attachTokenValue=D.value};let F=u("button","wb-live-btn",f("liveAttachBtn"));F.type="button",F.disabled=this.busyAction,F.onclick=()=>{this.attachExisting()},H.onkeydown=D.onkeydown=ie=>{ie.key==="Enter"&&(ie.preventDefault(),this.attachExisting())};let q=u("button","wb-icon-mini","×");q.type="button",q.title=f("close"),q.onclick=()=>{this.barOpen=!1,this.barEl.hidden=!0,this.cb.onStateChanged()};let U=this.cb.getIndex()?.dme,K=U?u("span","wb-live-dme-hint mono",U.split(/[\\/]/).at(-1)||U):null;this.barEl.replaceChildren(u("div","wb-live-bar-row",u("span","wb-live-pill is-idle",f("liveMode")),z,K,u("span","wb2-sep"),u("span","wb-live-lbl",f("liveAttachLabel")),H,D,F,u("span","wb-live-spacer"),q));return}if(this.phase==="booting"){let z=u("button","wb-live-btn",this.logsExpanded?f("liveHideLogs"):f("liveShowLogs"));z.type="button",z.onclick=()=>{this.logsExpanded=!this.logsExpanded,this.renderBar()};let H=u("button","wb-live-btn danger",f("liveStop"));H.type="button",H.disabled=this.stopping,H.onclick=()=>{this.stop()};let D=u("span","wb-live-pill is-booting",this.formatBootPillText()),F=this.bootLogs.length?this.bootLogs.join(`
`):f("liveBootingWait"),q=u("span","wb-live-boot-tail mono",this.bootLogs[this.bootLogs.length-1]??""),U=this.logsExpanded?u("pre","wb-live-logs mono",F):null;this.bootPillEl=D,this.bootTailEl=q,this.bootLogsEl=U;let K=u("div","wb-live-bar-row",u("span","wb-live-spinner"),D,q,u("span","wb-live-spacer"),z,H);U?this.barEl.replaceChildren(K,U):this.barEl.replaceChildren(K),U&&(U.scrollTop=U.scrollHeight);return}if(this.phase==="error"){let z=u("button","wb-live-btn primary",f("liveRetry"));z.type="button",z.onclick=()=>{this.startManaged()};let H=u("button","wb-live-btn",f("liveBackIdle"));H.type="button",H.onclick=()=>{this.phase="idle",this.errorMsg="",this.renderBar(),this.cb.onStateChanged()};let D=this.bootLogs.length?u("pre","wb-live-logs mono",this.bootLogs.slice(-30).join(`
`)):null,F=u("div","wb-live-bar-row",u("span","wb-live-pill is-error",f("liveError")),u("span","wb-live-err-msg",this.errorMsg),u("span","wb-live-spacer"),z,H);D?this.barEl.replaceChildren(F,D):this.barEl.replaceChildren(F);return}let i=(this.paused?f("livePausedStatus"):f("liveRunningStatus")).replace("{tick}",String(this.tick)),t=u("span",`wb-live-pill ${this.paused?"is-paused":"is-running"} mono`,i);this.statusPillEl=t;let n=u("button",`wb-live-btn ${this.paused?"primary":""}`,this.paused?"▶ "+f("liveResume"):"⏸ "+f("livePause"));n.type="button",n.disabled=this.busyAction,n.onclick=()=>{this.togglePauseResume()};let r=u("button","wb-live-btn mono","+1");r.type="button",r.title=f("liveStep1Tip"),r.disabled=this.busyAction,r.onclick=()=>{this.stepTicks(1)};let s=u("button","wb-live-btn mono","+10");s.type="button",s.title=f("liveStep10Tip"),s.disabled=this.busyAction,s.onclick=()=>{this.stepTicks(10)};let o=ee(this.checkpointInputValue,"text");o.className="wb-live-ck-inp mono",o.placeholder=`pre-test-${this.checkpointSeq}`,o.oninput=()=>{this.checkpointInputValue=o.value};let c=u("button","wb-live-btn",f("liveSaveCheckpoint"));c.type="button",c.disabled=this.busyAction,c.onclick=()=>{this.saveCheckpoint()};let l=u("select","wb-live-snap-sel mono");if(this.snapshots.length===0)l.add(new Option(f("liveNoSnapshotsOpt"),"")),l.disabled=!0;else{for(let z of this.snapshots)l.add(new Option(z,z));(!this.selectedSnapshot||!this.snapshots.includes(this.selectedSnapshot))&&(this.selectedSnapshot=this.snapshots[this.snapshots.length-1]),l.value=this.selectedSnapshot,l.onchange=()=>{this.selectedSnapshot=l.value}}let d=u("button","wb-live-btn wb-live-rewind","⏪ "+f("liveRewind"));d.type="button",d.disabled=this.busyAction||this.snapshots.length===0,d.onclick=()=>{this.rewindCheckpoint()};let h=this.cb.getDoc().totalChangedTiles,p=h>0?`${f("livePushMap")} (${h})`:f("livePushMap"),b=u("button","wb-live-btn","↑ "+p);b.type="button",b.title=f("livePushTip"),b.disabled=this.busyAction,b.onclick=()=>{this.pushEditsToLive()},this.pushBtnEl=b;let v=u("button","wb-live-btn","↓ "+f("liveCaptureMap"));v.type="button",v.title=f("liveCaptureTip"),v.disabled=this.busyAction,v.onclick=()=>{this.captureFromLive()};let w=this.resolveControlTargetCoords(),x=u("button","wb-live-btn wb-live-ctrl-human","👤 "+Te("操控角色","Control Character"));x.type="button",x.title=Te(`在 (${w.x}, ${w.y}, Z${w.z}) 生成/切换可操控角色并启用 WASD 移动`,`Control Character (WASD) at (${w.x}, ${w.y}, Z${w.z})`),x.disabled=this.busyAction||!this.httpUrl,x.onclick=()=>{this.controlHumanAtTarget()};let y=u("button","wb-live-btn wb-live-ctrl-ghost","👻 "+Te("自由视角","Free Ghost"));y.type="button",y.title=Te(`切换到穿墙自由观察者视角 @ (${w.x}, ${w.y}, Z${w.z})`,`Free Ghost noclip camera @ (${w.x}, ${w.y}, Z${w.z})`),y.disabled=this.busyAction||!this.httpUrl,y.onclick=()=>{this.controlGhostAtTarget()};let T=u("button","wb-live-btn wb-live-ctrl-tp","📍 "+Te("传送到此格","Teleport Here"));T.type="button",T.title=Te(`将当前实时角色传送到 (${w.x}, ${w.y}, Z${w.z})`,`Teleport active live character to (${w.x}, ${w.y}, Z${w.z})`),T.disabled=this.busyAction||!this.httpUrl,T.onclick=()=>{this.teleportToSelectedTile()};let k=Mr()?u("button","wb-live-btn wb-live-ctrl-native","🖥️ "+Te("原生窗口","Native Window")):null;k&&(k.type="button",k.title=Te("在独立原生 wgpu 客户端窗口中运行实时映射测试","Open Live Mapping in native wgpu client window"),k.disabled=!this.httpUrl,k.onclick=()=>this.openNativeGameWindow());let M=u("button","wb-live-btn",f("liveSplitToggle"));M.type="button",M.setAttribute("aria-pressed",String(this.splitOpen)),M.disabled=!this.httpUrl,M.onclick=()=>this.setSplitOpen(!this.splitOpen);let P=u("a","wb-live-btn wb-live-link","↗ "+f("liveOpenTab"));this.httpUrl?(P.href=zs(this.httpUrl),P.target="_blank",P.rel="noopener noreferrer"):P.setAttribute("aria-disabled","true");let L=u("button","wb-live-btn",f("liveVvBtn"));L.type="button",L.onclick=()=>{this.cb.onRequestVvFocus();let z=this.cb.getSelectedTile();z&&this.inspectLiveTile(z.x,z.y,this.cb.getDoc().z)};let S=u("button","wb-live-btn danger",f("liveStop"));S.type="button",S.disabled=this.busyAction,S.onclick=()=>{this.stop()};let _=[x,y,T,k];this.barEl.replaceChildren(u("div","wb-live-bar-row",t,u("div","wb-live-grp",n,r,s),u("span","wb2-sep"),u("div","wb-live-grp wb-live-ctrl-grp",..._),u("span","wb2-sep"),u("div","wb-live-grp",o,c,l,d),u("span","wb2-sep"),u("div","wb-live-grp",b,v),u("span","wb2-sep"),u("div","wb-live-grp",M,P,L,S)))}renderVvPanel(){if(this.phase!=="ready"){let v=u("button","wb-mini-btn primary",f("liveOpenControls"));v.type="button",v.onclick=()=>this.openBar(),this.vvHeadEl.replaceChildren(u("div","wb-insp-head-top",u("strong","",f("liveVvTitle"))),Se(f("liveVvInactiveHint"))),this.vvAtomsEl.replaceChildren(v),this.vvVarsEl.replaceChildren();return}let e=this.vvTile??(this.cb.getSelectedTile()?{...this.cb.getSelectedTile(),z:this.cb.getDoc().z}:null),i=u("button","wb-mini-btn","↻");i.type="button",i.title=f("liveVvRefresh"),i.disabled=!e||this.vvTileLoading,i.onclick=()=>{e&&this.inspectLiveTile(e.x,e.y,e.z)};let t=u("button","wb-mini-btn primary-ghost","+ "+f("liveVvSpawnBrush"));t.type="button",t.title=this.cb.getActiveBrush().path,t.disabled=!e,t.onclick=()=>{this.spawnActiveBrushLive()},this.vvHeadEl.replaceChildren(u("div","wb-insp-head-top",u("strong","",f("liveVvTitle")),e?et(`(${e.x}, ${e.y}, Z${e.z})`):Se(f("selectTileHint"))),u("div","wb-insp-head-meta",i,t));let n=u("div","wb-stack-list wb-vv-atom-list");if(this.vvTileLoading)n.append(Se(f("loading")));else if(this.vvError)n.append(u("div","wb-vv-err",this.vvError));else if(!e)n.append(Se(f("liveVvClickTileHint")));else if(this.vvAtoms.length===0)n.append(Se(f("liveVvEmptyTile")));else for(let v of this.vvAtoms){let w=String(v.id),x=v.path||v.type||"/datum",y=v.kind||Ae(x),T=w===this.vvSelectedId,M=y!=="turf"&&y!=="area"?u("button","wb-icon-mini danger","×"):null;M&&(M.type="button",M.title=f("liveVvDeleteTip"),M.onclick=L=>{L.stopPropagation(),this.deleteLiveAtom(v.id)});let P=u("div","wb-stack-item wb-vv-atom"+(T?" is-selected":""),u("span","wb-vv-id mono",`#${w}`),u("div","wb-stack-info",u("div","wb-stack-name",v.name||x.split("/").at(-1)||x),u("div","wb-stack-path mono",x)),M);P.onclick=()=>{this.inspectLiveObj(w)},n.append(P)}if(this.vvAtomsEl.replaceChildren(u("div","wb-section-bar",u("h3","",`${f("liveVvAtoms")} (${this.vvAtoms.length})`)),n),!this.vvSelectedId){this.vvVarsEl.replaceChildren(Se(f("liveVvPickAtomHint")));return}let r=this.vvSelectedObj,s=ee(this.vvVarFilter,"search");s.className="wb-var-filter",s.placeholder=f("filterVars"),s.oninput=()=>{this.vvVarFilter=s.value,this.renderVvVarRows(c)};let o=u("button","wb-icon-mini","↻");o.type="button",o.title=f("liveVvRefresh"),o.onclick=()=>{this.vvSelectedId&&this.inspectLiveObj(this.vvSelectedId)};let c=u("div","wb-var-rows");this.vvObjLoading&&!r?c.append(Se(f("loading"))):this.renderVvVarRows(c);let l=ee("","text");l.className="mono",l.placeholder=f("varKey");let d=ee("","text");d.className="mono",d.placeholder=f("varValue");let h=u("button","wb-mini-btn primary","✓");h.type="button",h.title=f("liveVvSetVar");let p=()=>{if(!this.vvSelectedId)return;let v=l.value.trim();if(!/^[A-Za-z_][A-Za-z0-9_]*$/.test(v)){O(f("invalidVarName"),!0);return}this.setLiveVar(this.vvSelectedId,v,d.value.trim()||"null"),l.value="",d.value=""};h.onclick=p,d.onkeydown=v=>{v.key==="Enter"&&(v.preventDefault(),p())};let b=[u("div","wb-section-bar",u("h3","",`${f("liveVvVars")} #${this.vvSelectedId}`),o)];if(r?.path&&b.push(u("div","wb-var-target mono",r.path)),r&&(r.path.startsWith("/mob")||r.kind==="mob")){let v=u("button","wb-live-btn wb-live-possess-btn","🎮 "+Te("附身控制","Possess"));v.type="button",v.title=Te(`切换实时客户端操控此生物 #${r.id} (${r.path})`,`Possess and control #${r.id} (${r.path})`),v.disabled=this.busyAction||!Number.isFinite(Number(r.id)),v.onclick=()=>{this.possessLiveMob(r.id)},b.push(u("div","wb-live-vv-actions",v))}b.push(s,c,u("div","wb-var-add-row",l,d,h)),this.vvVarsEl.replaceChildren(...b)}renderVvVarRows(e){let i=this.vvSelectedObj;if(!i){e.replaceChildren(Se(f("loading")));return}let t=this.vvVarFilter.trim().toLowerCase(),n=t?i.vars.filter(l=>l.name.toLowerCase().includes(t)||l.value.toLowerCase().includes(t)):i.vars,r=n.filter(l=>l.isOwn),s=n.filter(l=>!l.isOwn),o=document.createDocumentFragment(),c=l=>{let d=ee(l.value,"text");d.className="mono wb-vv-val-inp";let h=u("button","wb-icon-mini","✓");h.type="button",h.title=f("liveVvSetVar");let p=()=>{if(!this.vvSelectedId)return;let v=d.value.trim();v!==l.value&&this.setLiveVar(this.vvSelectedId,l.name,v||"null")};h.onclick=p,d.onkeydown=v=>{v.key==="Enter"&&(v.preventDefault(),p())};let b=u("div","wb-var-row"+(l.isOwn?" is-edited":""),u("div","wb-var-head",u("span","wb-var-name mono",l.name),l.defaultValue!==void 0&&l.isOwn?u("span","wb-var-def mono",`= ${l.defaultValue}`):null),u("div","wb-var-ctrl wb-vv-var-ctrl",d,h));o.append(b)};if(r.length>0){o.append(u("div","wb-var-group-title",`${f("liveVvOwnVars")} (${r.length})`));for(let l of r)c(l)}if(s.length>0){o.append(u("div","wb-var-group-title",`${f("liveVvDefaultVars")} (${s.length})`));let l=t?120:60;for(let d of s.slice(0,l))c(d);s.length>l&&o.append(Se(f("moreVarsHint").replace("{n}",String(s.length-l))))}n.length===0&&o.append(Se(f("noMatchingVars"))),e.replaceChildren(o)}wireSplitResizer(){let e=!1,i=0,t=0;this.splitResizerEl.addEventListener("pointerdown",r=>{r.button===0&&(e=!0,i=r.clientX,t=this.splitPaneEl.getBoundingClientRect().width||420,this.splitResizerEl.setPointerCapture(r.pointerId),this.splitResizerEl.classList.add("is-dragging"),this.iframeEl.style.pointerEvents="none")},{signal:this.signal}),this.splitResizerEl.addEventListener("pointermove",r=>{if(!e)return;let s=this.splitPaneEl.closest(".wb2");if(!s)return;let o=i-r.clientX,c=Math.max(320,Math.round(s.getBoundingClientRect().width*.65)),l=Math.max(260,Math.min(c,Math.round(t+o)));s.style.setProperty("--wb-live-w",`${l}px`)},{signal:this.signal});let n=()=>{e&&(e=!1,this.splitResizerEl.classList.remove("is-dragging"),this.iframeEl.style.pointerEvents="")};this.splitResizerEl.addEventListener("pointerup",n,{signal:this.signal}),this.splitResizerEl.addEventListener("pointercancel",n,{signal:this.signal})}};var Vs=`/* DMRun World Studio 2.0 — 3-Pane SS13 Map Editor Workbench */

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
`;document.head.append(u("style","",Vs));var Ot="dmrun.world2.autosave",Pr="dmrun.world2.prefabs.local",Bc={1:"↑",2:"↓",4:"→",8:"←",5:"↗",6:"↘",9:"↖",10:"↙"},js={brush:"M19 3c2-1 3 0 2 2L11 16l-4-4z M7 12c-4 0-3 6-5 8 3 0 8 1 9-4",line:"M5 17 17 5 M3 17h4v4H3z M17 3h4v4h-4z",connect:"M4 6h7v6h2v6h7 M4 6m-2 0a2 2 0 1 0 4 0a2 2 0 1 0-4 0 M20 18m-2 0a2 2 0 1 0 4 0a2 2 0 1 0-4 0 M11 12h4",rect:"M3 5h18v14H3z",rect_outline:"M4 5h16v14H4z M8 9h8v6H8z",fill:"m3 12 9-9 9 9-9 9z M6 2l7 7 M6 14h12 M21 16v5",erase:"m3 14 11-11 7 7-11 11H8z M8 9l7 7 M9 21h12",select:"M3 6V3h3M10 3h4M18 3h3v3M3 10v4M21 10v4M3 18v3h3M10 21h4M18 21h3v-3",paste:"M9 9h12v12H9z M15 6V3H3v12h3",inspect:"M19 11a8 8 0 1 0-16 0 8 8 0 0 0 16 0ZM17 17l5 5M8 11h6M11 8v6",pan:"M12 2v20M2 12h20M9 5l3-3 3 3M19 9l3 3-3 3M9 19l3 3 3-3M5 9l-3 3 3 3",undo:"m8 4-6 6 6 6 M3 10h12a6 6 0 0 1 6 6v3",redo:"m16 4 6 6-6 6 M21 10H9a6 6 0 0 0-6 6v3",rotate:"M3 4v6h6 M3 10a9 9 0 1 1 3 9",mirrorH:"M12 3v18 M4 8l5 4-5 4z M20 8l-5 4 5 4z",mirrorV:"M3 12h18 M8 4l4 5 4-5z M8 20l4-5 4 5z",grid:"M3 3h18v18H3z M9 3v18M15 3v18M3 9h18M3 15h18",layers:"M12 3 2 8l10 5 10-5-10-5z M2 13l10 5 10-5 M2 18l10 5 10-5",search:"M11 19a8 8 0 1 0 0-16 8 8 0 0 0 0 16z M21 21l-4.3-4.3",lint:"M12 2 2 20h20L12 2z M12 9v5 M12 17h.01",fit:"M9 3H3v6 M15 3h6v6 M9 21H3v-6 M15 21h6v-6",expand:"M3 9V3h6M15 3h6v6M3 15v6h6M15 21h6v-6",open:"M3 19V5h7l3 3h7v3M3 19l3-8h16l-3 8z",folder:"M3 7a2 2 0 0 1 2-2h5l2 2h7a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z",new:"M4 12h16M12 4v16",save:"M5 3h11l5 5v13H3V3h2z M7 3v6h9V3 M7 21v-7h10v7",export:"M12 3v12 M7 10l5 5 5-5 M4 17v4h16v-4",play:"M6 4v16l14-8z",panelLeft:"M3 4h18v16H3z M9 4v16",panelRight:"M3 4h18v16H3z M15 4v16",smart:"M13 2 3 14h7l-1 8 10-12h-7l1-8z",areaTint:"M12 3a9 9 0 1 0 9 9c0-1.5-1-2.5-2.5-2.5H16a2 2 0 0 1 0-4h2"};function ve(a,e=16){let i=rn.services.svg;return i("svg",{viewBox:"0 0 24 24",width:String(e),height:String(e),stroke:"currentColor","stroke-width":"1.75","stroke-linecap":"round","stroke-linejoin":"round",fill:a==="play"?"currentColor":"none","aria-hidden":"true"},i("path",{d:js[a]??js.new}))}function Cr(a,e){let i=typeof e=="string"?new Blob([e],{type:"application/octet-stream"}):e,t=URL.createObjectURL(i),n=u("a");n.download=a,n.href=t,document.body.append(n),n.click(),n.remove(),setTimeout(()=>URL.revokeObjectURL(t),6e4)}var Vc=new Intl.Collator(void 0,{numeric:!0,sensitivity:"base"}).compare;function _i(a){if(a.path)return a.path.split(/[\\/]/).at(-1)?.replace(/\.dmm$/i,"")??"map";if(a.displayTitle){let e=a.displayTitle.replace(/[^\w.-]+/g,"_").replace(/^_+|_+$/g,"");if(e)return e}return"untitled"}function Hs(a){let e=a.toDraftSnapshot();Cr(`${_i(a)}.draft.json`,JSON.stringify(e,null,2))}function Os(a,e){let i=[];for(let n=1;n<=a.height&&i.length<500;n++)for(let r=1;r<=a.width&&i.length<500;r++){let s=a.getStack(r,n);if(!s||s.length===0)continue;let o=0,c=0;for(let l of s)l.kind==="turf"&&o++,l.kind==="area"&&c++,e&&!e.types[l.path]&&l.path!=="/turf"&&l.path!=="/area"&&i.push({code:"unknown_type",severity:"warning",message:`Type not found in .dme index: ${l.path}`,x:r,y:n,z:a.z,path:l.path});o===0?i.push({code:"missing_turf",severity:"error",message:"Tile is missing a /turf",x:r,y:n,z:a.z}):o>1&&i.push({code:"duplicate_turf",severity:"warning",message:`Tile has ${o} /turf atoms`,x:r,y:n,z:a.z}),c===0?i.push({code:"missing_area",severity:"error",message:"Tile is missing an /area",x:r,y:n,z:a.z}):c>1&&i.push({code:"duplicate_area",severity:"warning",message:`Tile has ${c} /area atoms`,x:r,y:n,z:a.z})}return i}var mt,En,An=!1;W.worldDraft={confirmSwitch:()=>!mt?.dirty||confirm(f("discard")),forget:()=>{mt=void 0,delete document.documentElement.dataset.worldDirty;try{sessionStorage.removeItem(Ot)}catch{}},recovery:()=>mt?.dirty?Xe(f("exportDraft"),()=>{mt&&Hs(mt)}):void 0};window.addEventListener("beforeunload",a=>{mt?.dirty&&(a.preventDefault(),a.returnValue=!0)});function jc(a){if(!(a instanceof HTMLElement))return!1;let e=a.tagName;return e==="INPUT"||e==="TEXTAREA"||e==="SELECT"||a.isContentEditable}var Tr=!1;async function Rn(a,e){if(W.demo)return null;if(Tr)return{cancelled:!0};Tr=!0;try{let i=await W.request("system/pick-path",{method:"POST",body:a,signal:e});return!i||typeof i!="object"?null:{path:i.path,relative_path:i.relative_path??null,in_workspace:!!i.in_workspace,cancelled:!!i.cancelled}}catch(i){let t=i.status;if(t===403||t===404||t===501)return null;throw i}finally{Tr=!1}}function Ns(a,e,i){let t=mt??Ze.createStarterStation();mt=t;let n=En,r=Ra(),s="brush",o=!0,c=!1,l=t.zLevels.length>1,d=!0,h=!1,p="replace",b=R("/turf/closed/wall"),v=null,w=null,x=null,y=null,T=null,k=!1,M=!1,P=!1,L=!1,S=!1,_="types",z="inspector",H=!1,D=[],F=[],q=!1,U=!1,K=xr(n),ie="cable",Q={cable:0,pipe:0,disposal:0},ce=K.pipe[0]?.pipingLayer??2;function ye(){let m=K[ie],g=Math.max(0,Math.min(m.length-1,Q[ie]??0)),C=m[g]??m[0];return{...C,pipingLayer:ie==="pipe"?ce:C.pipingLayer}}let B={x:t.width/2+.5,y:t.height/2+.5,zoom:32},X=0,J=0,oe=u("canvas","wb-canvas wb-map");oe.tabIndex=0,oe.setAttribute("role","application");let xe=()=>oe.focus({preventScroll:!0}),$=(m=!1)=>{X||e.aborted||(X=requestAnimationFrame(()=>{X=0,!e.aborted&&ao()}))},me=new un(()=>$());n&&me.setIndex(n);let Re=new wn(oe,me),tt=()=>{clearTimeout(J),J=window.setTimeout(()=>{if(!t.dirty){try{sessionStorage.removeItem(Ot)}catch{}return}try{let m=JSON.stringify(t.toDraftSnapshot());m.length<=262144&&sessionStorage.setItem(Ot,m)}catch{}},1200)},_e=new kn(me,{onSelect:m=>{v=null,b=R(m),s==="inspect"||s==="pan"||s==="paste"||s==="select"||s==="connect"?Le("brush"):fe(),xe()},onPinToHotbar:m=>{Ee.pinPath(m)}},e),we=new Sn(me,{getDoc:()=>t,getFilter:()=>r,getIndex:()=>n,getActiveBrush:()=>te(b),onMutated:()=>{Me()},onPickPrefab:m=>{v=null,b=te(m),_e.revealPath(m.path),Le("brush"),fe(),xe()},onCopyTileStamp:(m,g)=>{let C=je(t.getStack(m,g));C&&(v=C,Le("brush"),O(`${f("stamp")} (${m}, ${g})`),fe(),xe())}},e),Ee=new Mn(me,{getIndex:()=>n,captureCurrent:()=>{if(v)return{kind:"stamp",stack:je(v)??[],label:`${f("stamp")}(${v.length})`};let m=b.path.slice(b.path.lastIndexOf("/")+1)||b.path;return{kind:"prefab",prefab:te(b),label:m.length>10?m.slice(0,9)+"…":m}},onActivateSlot:m=>{m.kind==="prefab"?(v=null,b=te(m.prefab),_e.setActivePath(b.path,!0)):v=je(m.stack),s==="inspect"||s==="pan"||s==="erase"||s==="paste"||s==="connect"?Le("brush"):fe(),xe()}},e),Ye=new Pn({getDoc:()=>t,onJumpTo:(m,g,C)=>{Hr(m,g,C)},onHighlightsChanged:()=>$(!0),onMutated:()=>Me()},e);function Ke(){if(x)return{x:Math.max(1,Math.min(t.width,x.x)),y:Math.max(1,Math.min(t.height,x.y)),z:t.z,width:Math.max(1,Math.min(64,x.width)),height:Math.max(1,Math.min(64,x.height))};let m=oe.getBoundingClientRect(),g=m.width||640,C=m.height||480,E=g/Math.max(4,B.zoom)*.5,A=C/Math.max(4,B.zoom)*.5,I=Math.max(1,Math.floor(B.x-E)),N=Math.min(t.width,Math.ceil(B.x+E)),j=Math.max(1,Math.floor(B.y-A)),Z=Math.min(t.height,Math.ceil(B.y+A));if(N-I+1>64){let de=Math.max(1,Math.min(t.width,Math.round(B.x)));I=Math.max(1,Math.min(t.width-63,de-32)),N=Math.min(t.width,I+63)}if(Z-j+1>64){let de=Math.max(1,Math.min(t.height,Math.round(B.y)));j=Math.max(1,Math.min(t.height-63,de-32)),Z=Math.min(t.height,j+63)}return{x:I,y:j,z:t.z,width:Math.max(1,Math.min(64,N-I+1)),height:Math.max(1,Math.min(64,Z-j+1))}}let he=new Ln({getDoc:()=>t,getIndex:()=>n,getActiveBrush:()=>te(b),getSelectedTile:()=>y?{...y}:null,getSelectionRect:()=>x?{...x}:null,getViewportCaptureBounds:()=>Ke(),onDocMutated:()=>Me(),onStateChanged:()=>{fe(),$(!0)},onRequestVvFocus:()=>{S&&(S=!1,De.classList.remove("wb2-right-collapsed"),$t.setAttribute("aria-pressed","true")),zn("live_vv")}},e),De=u("section","wb wb2"),Dn=u("strong","wb-title"),_r=u("span","wb2-chip mono"),it=Jt([["1","Z1"]],"1");it.className="wb2-z-select mono",it.setAttribute("aria-label","Z-Level"),it.onchange=()=>{let m=Number(it.value);Number.isFinite(m)&&$r(m)};let gt=u("button","wb2-chip-btn",ve("layers",14),u("span","",f("multiZPreview")));gt.type="button",gt.dataset.action="multiZPreview",gt.title=f("multiZPreviewTip"),gt.hidden=t.zLevels.length<=1,gt.onclick=()=>{l=!l,l&&en(),fe(),$(!1),xe()};let Oe=u("button","wb2-dme-badge mono",f("dmeIndexing"));Oe.type="button",Oe.title=f("reindexDme"),Oe.onclick=()=>{Gt(!0)};let Ct=u("button","wb2-icon-btn",ve("folder",15));Ct.type="button",Ct.dataset.action="switchWorkspace",Ct.title=f("switchWorkspace"),Ct.setAttribute("aria-label",f("switchWorkspace")),Ct.hidden=!!W.demo,Ct.onclick=()=>{$n()};let vt=u("button","wb2-cmd primary",ve("save",15),u("span","",f("saveMap")));vt.type="button",vt.dataset.action="save",vt.title=`${f("saveMap")} (Ctrl+S)`,vt.onclick=()=>{Nr()};let ri=u("button","wb2-cmd",ve("open",15),u("span","",f("openMap")));ri.type="button",ri.dataset.action="openMap",ri.title=`${f("openMap")} (Ctrl+O)`,ri.onclick=()=>Wr();let Li=u("button","wb2-cmd",ve("new",15),u("span","",f("new")));Li.type="button",Li.dataset.action="newMap",Li.onclick=()=>io();let Ei=u("button","wb2-cmd",ve("export",15),u("span","",f("exportDmm")));Ei.type="button",Ei.dataset.action="export",Ei.onclick=()=>Hn();let _t=u("button","wb2-cmd wb2-live-btn",ve("play",14),u("span","",f("liveMode")));_t.type="button",_t.dataset.action="live",_t.onclick=()=>no();let Lt=u("button","wb2-icon-btn",ve("expand",16));Lt.type="button",Lt.dataset.action="expand",Lt.title=f("expand"),Lt.onclick=()=>{De.classList.toggle("wb-focus"),Lt.setAttribute("aria-pressed",String(De.classList.contains("wb-focus"))),$(!1),xe()};let ai=u("button","wb2-icon-btn",ve("panelLeft",16));ai.type="button",ai.title=f("toggleLeft"),ai.onclick=()=>{L=!L,De.classList.toggle("wb2-left-collapsed",L),ai.setAttribute("aria-pressed",String(!L)),$(!1)};let $t=u("button","wb2-icon-btn",ve("panelRight",16));$t.type="button",$t.title=f("toggleRight"),$t.onclick=()=>{S=!S,De.classList.toggle("wb2-right-collapsed",S),$t.setAttribute("aria-pressed",String(!S)),$(!1)};let Ws=u("header","wb2-topbar",u("div","wb2-top-left",ai,Dn,_r,it,gt,Oe,Ct),u("div","wb2-top-right",ri,Li,vt,Ei,_t,Lt,$t)),Fs=[{id:"brush",icon:"brush",labelKey:"brush",key:"B"},{id:"line",icon:"line",labelKey:"line",key:"L"},{id:"connect",icon:"connect",labelKey:"connectTool",key:"C"},{id:"rect",icon:"rect",labelKey:"rect",key:"R"},{id:"rect_outline",icon:"rect_outline",labelKey:"rectOutline",key:""},{id:"fill",icon:"fill",labelKey:"fill",key:"F"},{id:"erase",icon:"erase",labelKey:"erase",key:"E"},{id:"select",icon:"select",labelKey:"selectBox",key:"S"},{id:"paste",icon:"paste",labelKey:"pasteSlot",key:"V"},{id:"inspect",icon:"inspect",labelKey:"inspect",key:"I"},{id:"pan",icon:"pan",labelKey:"pan",key:"Space"}],Lr=new Map,Er=u("div","wb2-tgroup");for(let m of Fs){let g=u("button","wb2-tool-btn",ve(m.icon,15));g.type="button",g.dataset.tool=m.id,g.title=`${f(m.labelKey)}${m.key?` (${m.key})`:""}`,g.setAttribute("aria-label",f(m.labelKey)),g.onclick=()=>{if(m.id==="paste"&&!w){O(f("blockHint"));return}Le(m.id),xe()},Lr.set(m.id,g),Er.append(g)}let Ht=u("button","wb2-tool-btn",ve("undo",15));Ht.type="button",Ht.dataset.action="undo",Ht.title=`${f("undo")} (Ctrl+Z)`,Ht.onclick=()=>{t.undo()&&Me(),xe()};let Nt=u("button","wb2-tool-btn",ve("redo",15));Nt.type="button",Nt.dataset.action="redo",Nt.title=`${f("redo")} (Ctrl+Y)`,Nt.onclick=()=>{t.redo()&&Me(),xe()};let Ai=u("button","wb2-tool-btn",ve("rotate",15));Ai.type="button",Ai.title=`${f("rotate")} (Q / R)`,Ai.onclick=()=>{Wn(),xe()};let Ri=u("button","wb2-tool-btn",ve("mirrorH",15));Ri.type="button",Ri.title=`${f("mirrorH")} (H)`,Ri.onclick=()=>{tn("h"),xe()};let Di=u("button","wb2-tool-btn",ve("mirrorV",15));Di.type="button",Di.title=`${f("mirrorV")} (J)`,Di.onclick=()=>{tn("v"),xe()};let Wt=u("button","wb2-chip-btn",f("pasteModeReplace"));Wt.type="button",Wt.hidden=!0,Wt.onclick=()=>{p=p==="replace"?"overlay":"replace",fe()};let si=u("button","wb2-chip-btn",ve("smart",14),u("span","",f("smartReplace")));si.type="button",si.title=f("smartReplaceTip"),si.onclick=()=>{o=!o,fe(),xe()};let oi=u("button","wb2-chip-btn",ve("grid",14),u("span","",f("grid")));oi.type="button",oi.title=`${f("grid")} (G)`,oi.onclick=()=>{c=!c,fe(),$(!1),xe()};let Ii=u("button","wb2-chip-btn",ve("areaTint",14),u("span","",f("areaTint")));Ii.type="button",Ii.onclick=()=>{r.areaTint=!r.areaTint,r.areaLabels=r.areaTint,fe(),Ki(),$(!1),xe()};let He=u("div","wb2-layer-popover");He.hidden=!0;let yt=u("button","wb2-chip-btn",ve("layers",14),u("span","",f("layerFilter")));yt.type="button",yt.onclick=m=>{m.stopPropagation(),He.hidden=!He.hidden,yt.setAttribute("aria-pressed",String(!He.hidden)),He.hidden||Ki()};let zi=u("button","wb2-chip-btn",ve("search",14),u("span","",f("globalSearch")));zi.type="button",zi.title=`${f("globalSearch")} (Ctrl+F)`,zi.onclick=()=>{Ye.toggle(b.path)};let Bi=u("button","wb2-chip-btn",ve("lint",14),u("span","",f("lintMap")));Bi.type="button",Bi.dataset.action="lint",Bi.onclick=()=>{Br()};let li=u("button","wb2-tool-btn",ve("fit",15));li.type="button",li.dataset.action="fit",li.title=`${f("fit")} (0)`,li.onclick=()=>{at(),xe()};let Zs=u("div","wb2-toolbar",Er,u("span","wb2-sep"),u("div","wb2-tgroup",Ht,Nt),u("span","wb2-sep"),u("div","wb2-tgroup",Ai,Ri,Di,Wt),u("span","wb2-sep"),u("div","wb2-tgroup",si,oi,Ii,yt,zi,Bi,li)),Vi=u("div","wb2-connect-bar");Vi.hidden=!0;function Ft(){let m=[{id:"cable",labelKey:"connectKindCable"},{id:"pipe",labelKey:"connectKindPipe"},{id:"disposal",labelKey:"connectKindDisposal"}],g=u("div","wb2-connect-kinds");for(let j of m){let Z=u("button","wb2-connect-kind",f(j.labelKey));Z.type="button",Z.setAttribute("aria-pressed",String(ie===j.id)),Z.onclick=()=>{ie=j.id,Ft(),$e(),$(!1),xe()},g.append(Z)}let C=K[ie],E=Math.max(0,Math.min(C.length-1,Q[ie]??0));Q[ie]=E;let A=u("select","wb2-connect-preset mono");A.setAttribute("aria-label",f("connectPreset")),C.forEach((j,Z)=>{let de=j.label?`${j.label} (${j.basePath.split("/").slice(-2).join("/")})`:j.basePath;A.add(new Option(de,String(Z)))}),A.value=String(E),A.onchange=()=>{let j=Number(A.value)||0;Q[ie]=j;let Z=C[j];ie==="pipe"&&Z?.pipingLayer&&(ce=Z.pipingLayer),Ft(),$e(),$(!1),xe()};let I=null;if(ie==="pipe"){I=u("div","wb2-connect-layers",u("span","wb2-connect-lbl",f("connectLayer")));for(let j of[1,2,3,4,5]){let Z=u("button","wb-pipe-pill"+(ce===j?" is-active":""),`L${j}`);Z.type="button",Z.onclick=()=>{ce=j,Ft(),$e(),$(!1),xe()},I.append(Z)}}let N=[u("span","wb2-connect-lbl",f("connectTool")),g,A];I&&N.push(I),N.push(u("span","wb2-connect-hint",f("connectHint"))),Vi.replaceChildren(...N)}Ft();let Zt=u("span","wb2-tab-badge mono","");Zt.hidden=!0;let ji=u("button","wb2-tab is-active",f("tabTypes")),Oi=u("button","wb2-tab",f("tabPrefabs")),$i=u("button","wb2-tab",f("tabLint"),Zt);ji.type=Oi.type=$i.type="button";let Hi=u("div","wb2-side-pane wb2-prefabs-pane"),Ni=u("div","wb2-side-pane wb2-lint-pane");Hi.hidden=!0,Ni.hidden=!0;let Wi=m=>{_=m,ji.classList.toggle("is-active",m==="types"),Oi.classList.toggle("is-active",m==="prefabs"),$i.classList.toggle("is-active",m==="lint"),_e.root.hidden=m!=="types",Hi.hidden=m!=="prefabs",Ni.hidden=m!=="lint",m==="prefabs"&&Ut(),m==="lint"&&Ji()};ji.onclick=()=>Wi("types"),Oi.onclick=()=>{Wi("prefabs"),Js()},$i.onclick=()=>Wi("lint");let Us=u("aside","wb2-left",u("div","wb2-side-tabs",ji,Oi,$i),_e.root,Hi,Ni),Ar=u("div","wb2-resizer"),Rr=u("div","wb2-resizer wb2-right-resizer");$s(Ar,"--wb-left-w",210,460,1,e),$s(Rr,"--wb-right-w",240,480,-1,e);let Ue=u("canvas","wb2-minimap-canvas");Ue.width=164,Ue.height=164;let ci=u("button","wb2-minimap-toggle","−");ci.type="button",ci.title="Minimap";let Gs=u("div","wb2-minimap",u("div","wb2-minimap-bar",u("span","mono","MAP"),ci),Ue);ci.onclick=()=>{H=!H,Ue.hidden=H,ci.textContent=H?"+":"−",H||$(!0)};let Fi=!1,Dr=m=>{let g=Ue.getBoundingClientRect();if(g.width<=0||g.height<=0)return;let C=Math.min(g.width/t.width,g.height/t.height),E=t.width*C,A=t.height*C,I=(g.width-E)*.5,N=(g.height-A)*.5,j=Math.max(0,Math.min(1,(m.clientX-g.left-I)/Math.max(1,E))),Z=Math.max(0,Math.min(1,(m.clientY-g.top-N)/Math.max(1,A)));B.x=1+j*Math.max(0,t.width-1),B.y=1+(1-Z)*Math.max(0,t.height-1),$(!1)};Ue.addEventListener("pointerdown",m=>{m.button===0&&(Fi=!0,Ue.setPointerCapture(m.pointerId),Dr(m))},{signal:e}),Ue.addEventListener("pointermove",m=>{Fi&&Dr(m)},{signal:e}),Ue.addEventListener("pointerup",()=>{Fi=!1},{signal:e}),Ue.addEventListener("pointercancel",()=>{Fi=!1},{signal:e});let Xs=u("div","wb2-viewport",oe,He,Ye.root,Gs,Ee.root),Zi=u("button","wb2-tab is-active",f("tabInspector")),In=u("span","wb2-tab-badge mono","LIVE");In.hidden=!0;let Ui=u("button","wb2-tab",f("tabLiveVv"),In);Zi.type=Ui.type="button",he.vvPanelEl.hidden=!0;function zn(m){z=m,Zi.classList.toggle("is-active",m==="inspector"),Ui.classList.toggle("is-active",m==="live_vv"),we.root.hidden=m!=="inspector",he.vvPanelEl.hidden=m!=="live_vv",m==="live_vv"&&y&&he.isReady&&he.inspectLiveTile(y.x,y.y,t.z)}Zi.onclick=()=>zn("inspector"),Ui.onclick=()=>zn("live_vv");let qs=u("aside","wb2-right",u("div","wb2-side-tabs",Zi,Ui),we.root,he.vvPanelEl),Ys=u("div","wb2-workspace",Us,Ar,Xs,he.splitResizerEl,he.splitPaneEl,Rr,qs),Ir=u("span","wb2-stat mono","X 1 Y 1 Z 1"),Bn=u("button","wb2-stat-btn","−"),Gi=u("button","wb2-stat-btn mono","100%"),Vn=u("button","wb2-stat-btn","+");Bn.type=Gi.type=Vn.type="button",Bn.onclick=()=>Nn(1/1.25),Vn.onclick=()=>Nn(1.25),Gi.onclick=()=>{B.zoom=32,$e(),$(!1)};let Xi=u("span","wb2-stat wb2-backend mono",Re.backend.toUpperCase());Xi.title=Re.backend==="webgl2"?f("backendWebgl2Tip"):f("backendCanvas2dTip");let qi=u("span","wb2-stat wb2-brush-stat mono",""),nt=u("span","wb2-mod-pill","");nt.hidden=!0;let jn=u("span","wb2-stat mono",""),zr=u("span","wb2-stat mono",""),Ks=u("footer","wb2-statusbar",u("div","wb2-stat-group",Ir,u("div","wb2-zoom-ctrl",Bn,Gi,Vn),Xi),u("div","wb2-stat-group",nt,qi),u("div","wb2-stat-group",jn,zr)),rt=u("div","wb-nodme-banner");rt.setAttribute("role","status"),rt.hidden=!0;let di=u("button","wb-nodme-dismiss","×");di.type="button",di.title=f("noDmeBannerDismiss"),di.setAttribute("aria-label",f("noDmeBannerDismiss")),di.onclick=()=>{An=!0,rt.hidden=!0,$(!1)};let Yi=u("button","wb-mini-btn primary",ve("folder",13),u("span","",f("switchWorkspace")));Yi.type="button",Yi.hidden=!!W.demo,Yi.onclick=()=>{$n()},rt.append(u("span","wb-nodme-pill mono",f("noDmeBannerTitle")),u("span","wb-nodme-msg",f("noDmeBannerBody")),Yi,di),De.append(Ws,Zs,Vi,he.barEl,rt,Ys,Ks),a.replaceChildren(De);function Ki(){let m=u("div","wb2-lp-presets"),g=["all","structure","atmos","power","areas","playview"];for(let I of g){let N=u("button","wb-mini-btn",f(`preset_${I}`));N.type="button",N.onclick=()=>{r=Da(I,r),Ki(),fe(),$(!0)},m.append(N)}let C=u("div","wb2-lp-table");C.append(u("div","wb2-lp-head",u("span","",f("layerFilter")),u("span","",f("visibleCol")),u("span","",f("lockedCol"))));for(let I of Aa){let N=ee("","checkbox");N.checked=r.visible[I],N.onchange=()=>{r.visible[I]=N.checked,$(!0),we.refresh()};let j=ee("","checkbox");j.checked=r.locked[I],j.onchange=()=>{r.locked[I]=j.checked,we.refresh()},C.append(u("div","wb2-lp-row",u("span","",f(`cat_${I}`)),N,j))}let E=u("div","wb2-lp-pipes");for(let I of[1,2,3,4,5]){let N=u("button","wb-pipe-pill"+(r.pipeLayers[I]?" is-active":""),`L${I}`);N.type="button",N.onclick=()=>{r.pipeLayers[I]=!r.pipeLayers[I],Ki(),$(!1)},E.append(N)}let A=u("button","wb-icon-mini","×");A.type="button",A.onclick=()=>{He.hidden=!0,yt.setAttribute("aria-pressed","false")},He.replaceChildren(u("div","wb2-lp-top",u("strong","",f("layerFilter")),A),u("div","wb2-lp-sec-label",f("layerPreset")),m,C,u("div","wb2-lp-sec-label",f("pipeLayersLabel")),E)}document.addEventListener("pointerdown",m=>{!He.hidden&&!He.contains(m.target)&&!yt.contains(m.target)&&(He.hidden=!0,yt.setAttribute("aria-pressed","false"))},{signal:e});async function Js(){if(!W.demo)try{let m=await W.request("atelier/prefabs/list",{signal:e}),g=Array.isArray(m)?m:m?.prefabs;if(Array.isArray(g)){D=g,Ut();return}}catch{}try{let m=localStorage.getItem(Pr);D=m?JSON.parse(m):[]}catch{D=[]}Ut()}async function Qs(){if(!w){O(f("blockHint"),!0);return}let m=prompt(f("prefabNamePrompt"),w.label||`Prefab ${w.width}x${w.height}`);if(!m||!m.trim())return;let g={id:`pf-${Date.now()}-${Math.random().toString(36).slice(2,7)}`,name:m.trim(),width:w.width,height:w.height,created_at:Date.now(),tiles:w.tiles.map(E=>je(E))},C=!1;if(!W.demo)try{let E=await W.request("atelier/prefabs/save",{method:"POST",body:{id:g.id,name:g.name,width:g.width,height:g.height,tiles:g.tiles},signal:e}),A=E&&"prefab"in E&&E.prefab?E.prefab:E;A?.id&&(g.id=A.id,g.created_at=A.created_at??g.created_at),C=!0}catch{}if(D.unshift(g),!C)try{localStorage.setItem(Pr,JSON.stringify(D.slice(0,50)))}catch{}O(f("prefabSaved")),Ut()}async function eo(m){if(!W.demo)try{await W.request("atelier/prefabs/delete",{method:"POST",body:{id:m},signal:e})}catch{}D=D.filter(g=>g.id!==m);try{localStorage.setItem(Pr,JSON.stringify(D.slice(0,50)))}catch{}O(f("prefabDeleted")),Ut()}function Ut(){let m=u("button","primary wb-mini-btn","+ "+f("savePrefabBtn"));m.type="button",m.disabled=!w,m.onclick=()=>{Qs()};let g=u("div","wb2-prefab-list");if(!D.length)g.append(Se(f("prefabsEmpty")));else for(let C of D){let E=u("button","wb-icon-mini danger","×");E.type="button",E.title=f("remove"),E.onclick=I=>{I.stopPropagation(),eo(C.id)};let A=u("div","wb2-prefab-card",u("div","wb2-prefab-info",u("strong","",C.name),et(`${C.width}×${C.height}`)),E);A.onclick=()=>{w={width:C.width,height:C.height,tiles:C.tiles.map(I=>je(I)),label:C.name},Le("paste"),xe()},g.append(A)}Hi.replaceChildren(u("div","wb2-pane-head",m),g)}async function Br(){if(!q){q=!0,Wi("lint"),L&&(L=!1,De.classList.remove("wb2-left-collapsed")),Ji();try{if(!W.demo&&t.path&&t.sha256&&!t.isMerged)try{F=(await W.request("atelier/dmm/lint",{method:"POST",body:{path:t.path,z:t.z,...n?.dme?{dme:n.dme}:{},max_issues:500},signal:e})).issues??[]}catch{F=Os(t,n)}else F=Os(t,n);On()}finally{q=!1,Ji()}}}function On(){t.lintHighlights.clear();let m={info:1,warning:2,error:3};for(let g of F){if(g.z!==t.z||!t.contains(g.x,g.y))continue;let C=t.tileIndex(g.x,g.y),E=t.lintHighlights.get(C),A=g.severity==="error"||g.severity==="warning"?g.severity:"info";(!E||m[A]>m[E])&&t.lintHighlights.set(C,A)}F.length>0?(Zt.textContent=String(F.length),Zt.hidden=!1):Zt.hidden=!0,$(!0)}function Ji(){let m=u("button","primary wb-mini-btn",q?f("lintRunning"):f("lintMap"));m.type="button",m.disabled=q,m.onclick=()=>{Br()};let g=u("button","wb-mini-btn",f("clearHighlight"));g.type="button",g.disabled=F.length===0,g.onclick=()=>{F=[],On(),Ji()};let C=0,E=0,A=0;for(let j of F)j.severity==="error"?C++:j.severity==="warning"?E++:A++;let I=F.length===0?f("lintClean"):f("lintSummary").replace("{e}",String(C)).replace("{w}",String(E)).replace("{i}",String(A)),N=u("div","wb2-lint-list");for(let j of F.slice(0,300)){let Z=u("button",`wb2-lint-item sev-${j.severity}`,u("div","wb2-lint-top",et(`(${j.x},${j.y},Z${j.z})`),u("span","mono",j.code)),u("div","wb2-lint-msg",j.message));Z.type="button",Z.onclick=()=>{Hr(j.x,j.y,j.z)},N.append(Z)}Ni.replaceChildren(u("div","wb2-pane-head",m,g),u("div","wb2-lint-summary mono",I),N)}async function Gt(m=!1){if(W.demo){rt.hidden=!0,Oe.textContent=f("dmeFallback"),Et();return}m&&(An=!1),Oe.textContent=f("dmeIndexing");try{let g=await W.request("atelier/project/dmes",{signal:e});if(e.aborted)return;if(Array.isArray(g?.dmes)&&g.dmes.length===0){n=void 0,En=void 0,Oe.textContent=f("dmeFallback"),Oe.title=f("reindexDme"),Oe.classList.remove("is-ready"),rt.hidden=An,Et(),$(!1);return}rt.hidden=!0}catch{}try{let g=await W.request("atelier/project/index",{query:m?{refresh:1}:void 0,signal:e});if(e.aborted)return;if(g&&g.types&&typeof g.types=="object"){n=g,En=g,rt.hidden=!0,me.setIndex(g),we.clearTypeVarsCache(),Oe.textContent=f("dmeReady").replace("{n}",String(g.type_count??Object.keys(g.types).length)).replace("{ms}",String(g.parse_ms??0)),Oe.title=`${g.dme||".dme"} · ${f("reindexDme")}`,Oe.classList.add("is-ready"),K=xr(g),Q.cable=Math.min(Q.cable,Math.max(0,K.cable.length-1)),Q.pipe=Math.min(Q.pipe,Math.max(0,K.pipe.length-1)),Q.disposal=Math.min(Q.disposal,Math.max(0,K.disposal.length-1)),ce=K.pipe[Q.pipe]?.pipingLayer??ce,Ft(),Et(),Re.invalidateAll(),$(!0);return}}catch{}e.aborted||(Oe.textContent=f("dmeFallback"),Oe.classList.remove("is-ready"),Et())}function Et(){let m=t.collectAllPaths();_e.setData(n,m),_e.setActivePath(b.path);let g=new Set(m);if(n?.types)for(let C of Object.keys(n.types))g.add(C);Ee.syncAvailablePaths(g)}async function Qi(m){let g=await W.request("system/workspace",{method:"POST",body:{path:m},signal:e});return n=void 0,En=void 0,An=!1,me.setIndex(void 0),we.clearTypeVarsCache(),Re.invalidateAll(),g}async function $n(m){try{let g=await Rn({kind:"folder",title:f("switchWorkspace")},e);if(g===null)return O(f("pickerUnavailable"),!0),!1;if(g.cancelled||!g.path)return!1;let C=await Qi(g.path);return await Gt(!0),O(f("workspaceSwitched").replace("{path}",C.workspace_root)),m?.(),!0}catch(g){return g instanceof DOMException&&g.name==="AbortError"||O(g.message||f("error"),!0),!1}}function Vr(m){let g=ee("","file");g.accept=".dmm",g.multiple=!0,g.hidden=!0,g.addEventListener("cancel",()=>g.remove(),{once:!0}),g.onchange=async()=>{let C=Array.from(g.files??[]);if(g.remove(),C.length!==0)try{if(t.dirty&&!confirm(f("discard")))return;if(C.length===1){let E=C[0],A=await E.text(),I=hn(A,E.name),N=Ze.fromFullMap(I[0]);for(let j=1;j<I.length;j++)N.loadZLevel(I[j],{switchTo:!1,targetZ:I[j].z});N.switchZ(I[0].z),N.savedRevision=N.revision,xt(N),at(),O(`${E.name} (${t.width}×${t.height} · Z${t.z})`)}else{C.sort((I,N)=>Vc(I.name,N.name));let E=await Promise.all(C.map(async I=>({name:I.name,text:await I.text()}))),A=Ze.mergeParsedMaps(E);xt(A),at(),O(f("mergeOpenedToast").replace("{n}",String(C.length)).replace("{w}",String(t.width)).replace("{h}",String(t.height)).replace("{z}",String(t.zLevels.length)))}m?.()}catch(E){O(E.message||f("error"),!0)}},document.body.append(g),g.click()}let ui=new Map;async function pi(m){if(t.hasZLoaded(m))return!0;if(!t.zLevels.includes(m)||W.demo)return!1;let g=ui.get(m);if(g)return g;let C=t,E=t.zSources?.get(m),A=E?E.path:t.path,I=E?E.sourceZ:m;if(!A)return!1;let N;return N=(async()=>{try{let j=await W.request("atelier/dmm/map",{method:"POST",body:{path:A,z:I},signal:e});return e.aborted||t!==C?!1:(E?t.loadZLevelPadded(j,m,!1):t.loadZLevel(j,{switchTo:!1,targetZ:m}),$(!0),!0)}catch{return!1}finally{ui.get(m)===N&&ui.delete(m)}})(),ui.set(m,N),N}function en(){if(!l||t.z<=1||W.demo)return;let m=t.z-1,g=t.z-2,C=t.zLevels.includes(m)&&!t.hasZLoaded(m),E=g>=1&&t.zLevels.includes(g)&&!t.hasZLoaded(g);!C&&!E||t.hasOpenspaceTurf(t.z)&&(C?pi(m).then(A=>{A&&l&&t.z>2&&t.zLevels.includes(g)&&!t.hasZLoaded(g)&&t.hasOpenspaceTurf(m)&&pi(g)}):E&&t.hasOpenspaceTurf(m)&&pi(g))}async function jr(){if(!(!t.zSources||t.zSources.size===0)){for(let m of t.zLevels)if(!t.hasZLoaded(m)&&!await pi(m))throw new Error(`Failed to load Z${m}`)}}async function wt(m,g=1,C){let E=await W.request("atelier/dmm/map",{method:"POST",body:{path:m,z:g},signal:e});e.aborted||(xt(Ze.fromFullMap(E)),C?(B.x=Math.max(1,Math.min(t.width,C.centerX)),B.y=Math.max(1,Math.min(t.height,C.centerY)),B.zoom=C.zoom??32,$(!0)):at(),O(`${m} (${t.width}×${t.height} · Z${t.z})`))}async function Or(m,g,C){if(m.length===0)return;if(m.length===1&&(!C||C.length===0)){await wt(m[0],1);return}let E=await W.request("atelier/dmm/merge",{method:"POST",body:{paths:m},signal:e});e.aborted||(xt(Ze.fromMergedMap(E,g,C)),at(),O(f("mergeOpenedToast").replace("{n}",String(m.length)).replace("{w}",String(t.width)).replace("{h}",String(t.height)).replace("{z}",String(t.zLevels.length))))}async function $r(m){if(t.hasZLoaded(m))t.switchZ(m);else if(!W.demo&&(t.zSources?.has(m)||t.path)){let g=await pi(m);if(e.aborted)return;if(!g||!t.switchZ(m)){O(f("error"),!0),it.value=String(t.z);return}}else return;en(),Ye.syncHighlightsForActiveZ(),On(),Et(),we.refresh(),he.onTileSelected(y),fe(),$(!0)}function xt(m){ui.clear(),t=m,mt=m,l=m.zLevels.length>1,x=null,y={x:Math.ceil(t.width/2),y:Math.ceil(t.height/2)},F=[],Zt.hidden=!0,Ye.clearHighlights(),Re.invalidateAll(),Et(),we.setTile(y),he.onTileSelected(y),fe(),en(),$(!0)}async function Hr(m,g,C){C!==t.z&&await $r(C),B.x=m,B.y=g,B.zoom=Math.max(B.zoom,32),y={x:m,y:g},we.setTile(y),he.onTileSelected(y),$e(),$(!0)}async function Nr(){if(!U){if(!t.path||!t.sha256||t.isMerged||W.demo){Hn();return}if(!t.dirty){O(f("saveNoChanges"));return}U=!0,vt.disabled=!0;try{let m=t.buildSavePayload({sanitize:d,pruneUnusedKeys:h,dme:n?.dme}),g=await W.request("atelier/dmm/save",{method:"POST",body:m,signal:e});if(e.aborted)return;t.markSaved(g.sha256);try{sessionStorage.removeItem(Ot)}catch{}fe(),we.refresh(),$(!0),O(f("saveSuccess").replace("{path}",g.path).replace("{n}",String(g.edited_tiles)))}catch(m){m.status===409?(O(f("saveConflict"),!0),Hn(f("saveConflict"))):O(m.message||f("error"),!0)}finally{U=!1,vt.disabled=!1}}}async function to(){if(W.demo||!t.path||!t.sha256||t.isMerged){!W.demo&&t.isMerged&&await jr(),Cr(`${_i(t)}.dmm`,t.serializeTgm());return}let m=t.buildExportFullPayload({sanitize:d,pruneUnusedKeys:h,dme:n?.dme}),g=await fetch("/api/v1/atelier/dmm/export-full",{method:"POST",cache:"no-store",credentials:"same-origin",signal:e,body:JSON.stringify(m),headers:{"Content-Type":"application/json",Accept:"application/octet-stream",...W.token&&{Authorization:"Bearer "+W.token},...W.bridgeToken&&{"X-DMRun-Token":W.bridgeToken}}});if(g.status===401&&W.onUnauthorized(),g.status===409)throw new Error(f("saveConflict"));if(!g.ok){let E=await g.json().catch(()=>({}));throw new Error(E.error??`HTTP ${g.status}`)}let C=await g.blob();Cr(`${_i(t)}.dmm`,C)}function Wr(){let m=ee("","search");m.placeholder=f("openMapFilter");let g=u("div","wb2-modal-list"),C=u("div","wb2-modal-preview muted",f("loading")),E=Jt([["1","Z1"]],"1"),A=u("button","primary",f("openFullMap"));A.type="button",A.disabled=!0;let I="",N=0,j=[],Z=[],de=u("div","stack");de.hidden=!0,de.style.gap="6px",de.style.padding="8px 10px",de.style.borderRadius="7px",de.style.border="1px solid var(--bd)",de.style.background="var(--s2)";let pe=u("div","stack");pe.hidden=!0,pe.style.gap="6px",pe.style.padding="9px 10px",pe.style.borderRadius="7px",pe.style.border="1px solid color-mix(in srgb, var(--tl) 42%, var(--bd))",pe.style.background="var(--s2)";let ge=ee("","file");ge.accept=".json";let Ge=Xe(f("browseLocalDmm"),async()=>{if(!W.demo){let le=await Rn({kind:"file",extensions:["dmm"],title:f("browseLocalDmm")},e);if(le!==null){if(le.cancelled||!le.path||t.dirty&&!confirm(f("discard")))return;if(le.in_workspace&&le.relative_path){await wt(le.relative_path,1),We.close();return}let ne=await Qi(le.path);if(await Gt(!0),ne.relative_path){await wt(ne.relative_path,1),O(f("workspaceSwitched").replace("{path}",ne.workspace_root)),We.close();return}}}Vr(()=>We.close())},"wb2-open-browse-btn");Ge.prepend(ve("open",15));let Ne=Xe(f("mergeLocalFiles"),()=>{Vr(()=>We.close())});Ne.prepend(ve("layers",15));let qr=W.demo?null:Xe(f("switchWorkspace"),async()=>{await $n(()=>{I="",Z.length=0,qt(),Kr(),Fn()})});qr?.prepend(ve("folder",15));let We=an(f("openMap"),Kt(Ge,Ne,qr),de,u("div","wb2-open-grid",u("div","stack",m,g),u("div","stack",C,Qe("Z-Level",E),A,u("hr","wb2-hr"),Qe(f("importDraftJson"),ge))),pe);We.classList.add("wb-dialog","wb2-open-dialog");let Yr=async le=>{I=le,A.disabled=!0,C.textContent=f("loading");try{let ne=await W.request("atelier/dmm/summary",{query:{path:le,z:1},wrap:"summary",signal:e});if(!We.open||I!==le)return;E.replaceChildren(...ne.z_levels.map(Ie=>new Option(`Z${Ie}`,String(Ie))));let ke=u("img","wb2-open-minimap");ke.src=`data:image/png;base64,${ne.minimap_png_base64}`,C.replaceChildren(ke,u("div","mono",`${ne.width} × ${ne.height} · ${ne.z_levels.length} Z`)),A.disabled=!1}catch(ne){C.textContent=ne.message||f("error")}},qt=()=>{if(Z.length===0){pe.hidden=!0,pe.replaceChildren();return}pe.hidden=!1;let le=u("button","wb-mini-btn",f("mergeClear"));le.type="button",le.onclick=()=>{Z.length=0,qt(),Yt()};let ne=u("button","primary wb-mini-btn",f("mergeOpenBtn").replace("{n}",String(Z.length)));ne.type="button",ne.onclick=async()=>{if(Z.length!==0&&!(t.dirty&&!confirm(f("discard")))){ne.disabled=!0;try{await Or([...Z]),We.close()}catch(Ce){O(Ce.message||f("error"),!0),ne.disabled=!1}}};let ke=u("div","",u("strong","",f("mergeQueueTitle")),u("div","row",le,ne));ke.style.display="flex",ke.style.alignItems="center",ke.style.justifyContent="space-between",ke.style.gap="8px",ke.style.flexWrap="wrap";let Ie=u("div","stack");Ie.style.gap="4px",Ie.style.maxHeight="156px",Ie.style.overflowY="auto",Z.forEach((Ce,Pe)=>{let Ve=u("span","wb2-chip mono",`Z${Pe+1}`);Ve.style.flex="none";let Je=u("span","mono",Ce);Je.title=Ce,Je.style.flex="1",Je.style.minWidth="0",Je.style.overflow="hidden",Je.style.textOverflow="ellipsis",Je.style.whiteSpace="nowrap",Je.style.fontSize="11px";let fi=u("button","wb-icon-mini","↑");fi.type="button",fi.title=f("moveUpShort"),fi.disabled=Pe===0,fi.onclick=()=>{if(Pe<=0)return;let Zn=Z[Pe-1];Z[Pe-1]=Z[Pe],Z[Pe]=Zn,qt(),Yt()};let bi=u("button","wb-icon-mini","↓");bi.type="button",bi.title=f("moveDownShort"),bi.disabled=Pe===Z.length-1,bi.onclick=()=>{if(Pe>=Z.length-1)return;let Zn=Z[Pe+1];Z[Pe+1]=Z[Pe],Z[Pe]=Zn,qt(),Yt()};let nn=u("button","wb-icon-mini danger","×");nn.type="button",nn.title=f("remove"),nn.onclick=()=>{Z.splice(Pe,1),qt(),Yt()};let kt=u("div","",Ve,Je,fi,bi,nn);kt.style.display="flex",kt.style.alignItems="center",kt.style.gap="5px",kt.style.padding="3px 6px",kt.style.borderRadius="5px",kt.style.background="var(--sf)",kt.style.border="1px solid var(--bd)",Ie.append(kt)}),pe.replaceChildren(ke,Ie)},Yt=()=>{j.length&&g.replaceChildren(...j.map(le=>{let ne=u("button","file-choice"+(le.path===I?" current":""),le.path);ne.type="button",ne.style.flex="1",ne.style.minWidth="0",ne.onclick=()=>{for(let Pe of g.querySelectorAll("button.file-choice"))Pe.classList.toggle("current",Pe===ne);Yr(le.path)},ne.ondblclick=()=>{I||(I=le.path),A.click()};let ke=Z.indexOf(le.path),Ie=u("button","wb-mini-btn mono"+(ke>=0?" primary-ghost":""),ke>=0?`Z${ke+1} ✓`:f("mergeAddZ"));Ie.type="button",Ie.title=f("mergeAddZTip"),Ie.setAttribute("aria-pressed",String(ke>=0)),Ie.style.flex="none",Ie.onclick=Pe=>{Pe.stopPropagation();let Ve=Z.indexOf(le.path);Ve>=0?Z.splice(Ve,1):Z.length<32&&Z.push(le.path),qt(),Yt()};let Ce=u("div","",ne,Ie);return Ce.style.display="flex",Ce.style.alignItems="center",Ce.style.gap="4px",Ce}))},Kr=async()=>{if(W.demo){de.hidden=!0;return}try{let le=await W.request("atelier/dmm/stations",{signal:e});if(!We.open)return;let ne=le?.stations??[];if(ne.length===0){de.hidden=!0,de.replaceChildren();return}de.hidden=!1;let ke=u("div","");ke.style.display="flex",ke.style.flexWrap="wrap",ke.style.gap="6px",ke.style.maxHeight="112px",ke.style.overflowY="auto";for(let Ce of ne){let Pe=u("span","wb2-chip mono",Ce.files.length>1?`${Ce.files.length} files · ${Ce.z_levels_hint}Z`:`${Ce.z_levels_hint}Z`),Ve=u("button","wb-mini-btn",u("strong","",Ce.name),Pe);Ve.type="button",Ve.title=`${Ce.json_path}
${Ce.files.join(`
`)}`,Ve.style.display="inline-flex",Ve.style.alignItems="center",Ve.style.gap="6px",Ve.onclick=async()=>{if(!(t.dirty&&!confirm(f("discard")))){Ve.disabled=!0;try{await Or(Ce.files,Ce.name,Ce.z_names),We.close()}catch(Je){O(Je.message||f("error"),!0),Ve.disabled=!1}}},ke.append(Ve)}let Ie=u("div","wb2-lp-sec-label",f("stationPresetsTitle"));de.replaceChildren(Ie,ke)}catch{de.hidden=!0}},Fn=async()=>{if(W.demo){j=[],g.replaceChildren(Se(f("noAssets")));return}try{let le=await W.request("atelier/dmm/list",{query:{q:m.value.trim(),limit:500},wrap:"files",signal:e});if(!We.open)return;if(j=le,!le.length){g.replaceChildren(Se(f("noMatchingTypes")));return}Yt(),!I&&le[0]&&(g.querySelector("button.file-choice")?.classList.add("current"),Yr(le[0].path))}catch(le){j=[],g.replaceChildren(Se(le.message||f("error")))}};m.oninput=()=>{clearTimeout(N),N=window.setTimeout(()=>{Fn()},150)},A.onclick=async()=>{if(I&&!(t.dirty&&!confirm(f("discard")))){A.disabled=!0;try{await wt(I,Number(E.value)||1),We.close()}catch(le){O(le.message||f("error"),!0),A.disabled=!1}}},ge.onchange=async()=>{let le=ge.files?.[0];if(le)try{let ne=JSON.parse(await le.text());if(ne.format!=="dmrun-world-doc-v2")throw new Error(f("invalid_draft"));if(t.dirty&&!confirm(f("discard")))return;ne.path&&!W.demo?await wt(ne.path,ne.z||1):xt(Ze.createBlank(ne.width,ne.height,ne.z_levels?.length||1));let ke=t.applyDraftSnapshot(ne);Me(),O(`${f("resume")} (${ke})`),We.close()}catch(ne){O(ne.message||f("invalid_draft"),!0)}},We.addEventListener("close",()=>clearTimeout(N),{once:!0}),Kr(),Fn()}function io(){let m=sn(64,1,512),g=sn(64,1,512),C=sn(1,1,16),E=ee("/turf/open/space"),A=ee("/area/space"),I=ee("");I.placeholder="maps/custom_station.dmm",E.className=A.className=I.className="mono";let N=Xe(f("browse"),async()=>{let Z=I.value.trim().split(/[\\/]/).at(-1)||"custom_station.dmm",de=ge=>/\.dmm$/i.test(ge)?ge:`${ge}.dmm`,pe=await Rn({kind:"save_file",extensions:["dmm"],default_name:de(Z),title:f("newMapTitle")},e);if(pe===null){O(f("pickerUnavailable"),!0);return}if(!(pe.cancelled||!pe.path)){if(pe.in_workspace&&pe.relative_path)I.value=de(pe.relative_path);else if(confirm(f("switchWorkspaceForSave").replace("{path}",pe.path))){let ge=await Qi(de(pe.path));await Gt(!0),ge.relative_path&&(I.value=de(ge.relative_path)),O(f("workspaceSwitched").replace("{path}",ge.workspace_root))}}}),j=an(f("newMapTitle"),Jr(f("createAndOpen"),[Un(Qe(f("width"),m),Qe(f("height"),g)),Qe(f("zLevelsCount"),C),Un(Qe(f("turfDefault"),E),Qe(f("areaDefault"),A)),!W.demo&&Qe(f("saveToWorkspace"),Kt(I,N))],async()=>{if(t.dirty&&!confirm(f("discard")))return;let Z=Math.max(1,Math.min(512,Math.floor(m.valueAsNumber||32))),de=Math.max(1,Math.min(512,Math.floor(g.valueAsNumber||32))),pe=Math.max(1,Math.min(16,Math.floor(C.valueAsNumber||1))),ge=E.value.trim()||"/turf/open/space",Ge=A.value.trim()||"/area/space",Ne=I.value.trim();Ne&&!W.demo?(await W.request("atelier/dmm/create",{method:"POST",body:{path:Ne,width:Z,height:de,z_levels:pe,turf:ge,area:Ge,tgm:!0},signal:e}),await wt(Ne,1)):(xt(Ze.createBlank(Z,de,pe,ge,Ge)),at()),j.close()}),Xe(f("demoStation"),()=>{t.dirty&&!confirm(f("discard"))||(xt(Ze.createStarterStation()),at(),j.close())}));j.classList.add("wb-dialog")}function Hn(m){let g=ee("","checkbox");g.checked=d,g.onchange=()=>{d=g.checked};let C=ee("","checkbox");C.checked=h,C.onchange=()=>{h=C.checked};let E=null;if(!W.demo&&(!t.path||!t.sha256||t.isMerged)){let I=ee(t.suggestedSavePath||`_maps/${_i(t)}.dmm`);I.className="mono",I.placeholder="_maps/merged_station.dmm";let N=ee("","checkbox"),j=pe=>/\.dmm$/i.test(pe)?pe:`${pe}.dmm`,Z=Xe(f("browse"),async()=>{let pe=I.value.trim().split(/[\\/]/).at(-1)||`${_i(t)}.dmm`,ge=await Rn({kind:"save_file",extensions:["dmm"],default_name:j(pe),title:f("saveMergedWorkspace")},e);if(ge===null){O(f("pickerUnavailable"),!0);return}if(!(ge.cancelled||!ge.path)){if(ge.in_workspace&&ge.relative_path)I.value=j(ge.relative_path);else if(confirm(f("switchWorkspaceForSave").replace("{path}",ge.path))){let Ge=await Qi(j(ge.path));await Gt(!0),Ge.relative_path&&(I.value=j(Ge.relative_path)),O(f("workspaceSwitched").replace("{path}",Ge.workspace_root))}}}),de=Xe(f("saveMergedBtn"),async()=>{let pe=I.value.trim();if(!pe){O(f("saveMergedPathHint"),!0);return}let ge=j(pe);await jr();let Ge=t.serializeTgm(),Ne=await W.request("atelier/dmm/save-merged",{method:"POST",body:{path:ge,content:Ge,overwrite:N.checked},signal:e});if(!e.aborted){t.path=Ne.path,t.sha256=Ne.sha256,t.zSources=void 0,t.displayTitle=void 0,t.suggestedSavePath=Ne.path,t.markSaved(Ne.sha256);try{sessionStorage.removeItem(Ot)}catch{}fe(),we.refresh(),$(!0),O(f("saveMergedSuccess").replace("{path}",Ne.path).replace("{z}",String(Ne.z_levels.length))),A.close()}},"primary");E=u("div","stack",Qe(f("saveMergedWorkspace"),Kt(I,Z)),u("label","check",N,f("saveMergedOverwrite")),Kt(de),u("hr","wb2-hr")),E.style.gap="8px"}let A=an(f("export"),m?u("div","wb-feedback",m):null,E,u("label","check",g,f("sanitizeOnSave")),u("label","check",C,f("pruneKeysOnSave")),Kt(Xe(f("exportDmm"),async()=>{await to(),A.close()},E?"":"primary"),Xe(f("exportDraft"),()=>{Hs(t),A.close()})));A.classList.add("wb-dialog")}function no(){let m=window.__dmrunLiveMapping;if(m?.open){m.open({doc:t,camera:B});return}he.toggleBar()}function at(){let m=oe.getBoundingClientRect(),g=m.width||640,C=m.height||480;B.x=t.width/2+.5,B.y=t.height/2+.5;let E=Math.min(g*.92/t.width,C*.92/t.height);B.zoom=Math.max(4,Math.min(64,E)),$e(),$(!0)}function Nn(m,g,C){let E=oe.getBoundingClientRect(),A=Math.max(4,Math.min(192,B.zoom*m));if(A!==B.zoom){if(g!==void 0&&C!==void 0&&E.width>0&&E.height>0){let I=g-(E.left+E.width/2),N=C-(E.top+E.height/2),j=B.x+I/B.zoom,Z=B.y-N/B.zoom;B.zoom=A,B.x=j-I/A,B.y=Z+N/A}else B.zoom=A;$e(),$(!1)}}function Le(m){s=m,De.dataset.tool=m,Vi.hidden=m!=="connect",m==="connect"&&Ft(),fe(),$(!1)}function Wn(){if(s==="paste"&&w){w=Wa(w,n),$(!1),fe();return}if(v){v=v.map(C=>rr(C,n)),fe(),$(!1);return}let m=ze(b,"dir")??n?.types[b.path]?.dir??2,g={1:4,4:2,2:8,8:1,5:6,6:10,10:9,9:5}[m]??2;b={...te(b),vars:[...b.vars.filter(C=>C.key!=="dir"),{key:"dir",value:String(g)}]},fe(),$(!1)}function tn(m){if(s==="paste"&&w){w=m==="h"?Fa(w,n):Za(w,n),$(!1),fe();return}if(v){v=v.map(g=>m==="h"?mn(g,n):gn(g,n)),fe(),$(!1);return}b=m==="h"?mn(b,n):gn(b,n),fe(),$(!1)}function hi(m,g){return t.contains(m,g)?v?t.setTileStack(m,g,v):t.paintPrefab(m,g,b,o?"replace_same":"add",n,r):!1}function Fr(m,g,C){if(t.contains(m,g)){if(C){let E=je(t.getStack(m,g));if(!E)return;v=E,O(`${f("stamp")} (${m}, ${g})`)}else{let E=t.pickTopVisible(m,g,r,n);if(!E)return;v=null,b=E,_e.revealPath(E.path)}s==="erase"||s==="inspect"||s==="pan"||s==="paste"||s==="connect"?Le("brush"):fe(),$(!1)}}function Me(){en(),fe(),we.refresh(),he.notifyDocDirtyChanged(),tt(),$(!0)}let V=null,st=new Map,ot=null;function Zr(m,g){let C=Re.screenToTile(m,g,B),E=oe.getBoundingClientRect();if(C.x===1&&C.y===1&&E.width>0&&E.height>0&&Math.hypot(B.x-1,B.y-1)>1.5){let A=(m-(E.left+E.width/2))/B.zoom,I=(E.top+E.height/2-g)/B.zoom;return{x:Math.floor(B.x+A+.5),y:Math.floor(B.y+I+.5)}}return C}oe.addEventListener("contextmenu",m=>m.preventDefault(),{signal:e}),oe.addEventListener("wheel",m=>{m.preventDefault();let g=Math.pow(1.0018,-m.deltaY);Nn(g,m.clientX,m.clientY)},{passive:!1,signal:e}),oe.addEventListener("pointerdown",m=>{if(xe(),st.set(m.pointerId,m),st.size===2){V&&((V.kind==="brush"||V.kind==="erase_free")&&t.commitBatch(),V=null);let[E,A]=Array.from(st.values());ot={dist:Math.hypot(E.clientX-A.clientX,E.clientY-A.clientY)||1,zoom:B.zoom,midX:(E.clientX+A.clientX)/2,midY:(E.clientY+A.clientY)/2};return}oe.setPointerCapture(m.pointerId);let g=Zr(m.clientX,m.clientY);if(T=t.contains(g.x,g.y)?g:null,m.button===1||m.button===2||m.button===0&&(P||s==="pan")){V={pointerId:m.pointerId,kind:"pan",startX:g.x,startY:g.y,lastX:g.x,lastY:g.y,startClientX:m.clientX,startClientY:m.clientY,startCamX:B.x,startCamY:B.y,moved:!1};return}if(m.button!==0)return;if(k||m.altKey){Fr(g.x,g.y,m.shiftKey);return}if(M){m.ctrlKey||m.metaKey?V={pointerId:m.pointerId,kind:"erase_rect",startX:g.x,startY:g.y,lastX:g.x,lastY:g.y,startClientX:m.clientX,startClientY:m.clientY,startCamX:B.x,startCamY:B.y,moved:!1}:(t.beginBatch("quick_erase"),t.eraseTopVisible(g.x,g.y,r,n)&&Me(),V={pointerId:m.pointerId,kind:"erase_free",startX:g.x,startY:g.y,lastX:g.x,lastY:g.y,startClientX:m.clientX,startClientY:m.clientY,startCamX:B.x,startCamY:B.y,moved:!1}),$(!1);return}if(s==="inspect"){t.contains(g.x,g.y)&&(y={x:g.x,y:g.y},we.setTile(y),he.onTileSelected(y),$(!1));return}if(s==="connect"){V={pointerId:m.pointerId,kind:"connect",startX:g.x,startY:g.y,lastX:g.x,lastY:g.y,startClientX:m.clientX,startClientY:m.clientY,startCamX:B.x,startCamY:B.y,moved:!1,connectPoints:t.contains(g.x,g.y)?[{x:g.x,y:g.y}]:[]},$(!1);return}if(s==="paste"){w&&t.contains(g.x,g.y)&&t.pasteBlock(g.x,g.y,w,p,n)>0&&Me();return}if(s==="fill"){if(!t.contains(g.x,g.y))return;let E=t.getStack(g.x,g.y);if(!E)return;let A=v?"turf":b.kind,I=A==="area"?E.find(j=>j.kind==="area")?.path:E.find(j=>j.kind==="turf")?.path,N=Ua(t,g.x,g.y,j=>j?(A==="area"?j.find(de=>de.kind==="area")?.path:j.find(de=>de.kind==="turf")?.path)===I:!1);if(N.length>0){t.beginBatch("fill");let j=0;for(let Z of N)hi(Z.x,Z.y)&&j++;t.commitBatch(),j>0&&Me()}return}if(s==="select"){V={pointerId:m.pointerId,kind:"select",startX:g.x,startY:g.y,lastX:g.x,lastY:g.y,startClientX:m.clientX,startClientY:m.clientY,startCamX:B.x,startCamY:B.y,moved:!1},x={x:g.x,y:g.y,width:1,height:1},$(!1);return}if(s==="erase"){V={pointerId:m.pointerId,kind:"erase_rect",startX:g.x,startY:g.y,lastX:g.x,lastY:g.y,startClientX:m.clientX,startClientY:m.clientY,startCamX:B.x,startCamY:B.y,moved:!1},$(!1);return}let C=s==="line"||s==="brush"&&m.shiftKey?"line":s==="rect"||s==="brush"&&(m.ctrlKey||m.metaKey)?"rect":s==="rect_outline"?"rect_outline":"brush";C==="brush"&&(t.beginBatch("paint"),hi(g.x,g.y)&&(y={x:g.x,y:g.y},he.onTileSelected(y),Me())),V={pointerId:m.pointerId,kind:C,startX:g.x,startY:g.y,lastX:g.x,lastY:g.y,startClientX:m.clientX,startClientY:m.clientY,startCamX:B.x,startCamY:B.y,moved:!1},$(!1)},{signal:e}),oe.addEventListener("pointermove",m=>{if(st.has(m.pointerId)&&st.set(m.pointerId,m),ot&&st.size===2){let[A,I]=Array.from(st.values()),N=Math.hypot(A.clientX-I.clientX,A.clientY-I.clientY)||1,j=(A.clientX+I.clientX)/2,Z=(A.clientY+I.clientY)/2,de=Math.max(4,Math.min(192,ot.zoom*(N/ot.dist))),pe=j-ot.midX,ge=Z-ot.midY;B.zoom=de,B.x-=pe/B.zoom,B.y+=ge/B.zoom,ot.midX=j,ot.midY=Z,$e(),$(!1);return}let g=Zr(m.clientX,m.clientY),C=t.contains(g.x,g.y)?g:null,E=T?.x!==C?.x||T?.y!==C?.y;if(T=C,!V||V.pointerId!==m.pointerId){E&&($e(),$(!1));return}if(Math.hypot(m.clientX-V.startClientX,m.clientY-V.startClientY)>4&&(V.moved=!0),V.kind==="pan"){B.x=V.startCamX-(m.clientX-V.startClientX)/B.zoom,B.y=V.startCamY+(m.clientY-V.startClientY)/B.zoom,$(!1);return}if(!(g.x===V.lastX&&g.y===V.lastY)){if(V.kind==="brush"){let A=Si(V.lastX,V.lastY,g.x,g.y),I=!1;for(let N of A)hi(N.x,N.y)&&(I=!0);V.lastX=g.x,V.lastY=g.y,I?Me():$(!1);return}if(V.kind==="erase_free"){let A=Si(V.lastX,V.lastY,g.x,g.y),I=!1;for(let N of A)t.eraseTopVisible(N.x,N.y,r,n)&&(I=!0);V.lastX=g.x,V.lastY=g.y,I?Me():$(!1);return}if(V.lastX=g.x,V.lastY=g.y,V.kind==="connect"){if(V.connectHorizFirst===void 0&&(g.x!==V.startX||g.y!==V.startY)&&(V.connectHorizFirst=Math.abs(g.x-V.startX)>=Math.abs(g.y-V.startY)),m.shiftKey)V.connectPoints=yr(V.startX,V.startY,g.x,g.y,V.connectHorizFirst).filter(A=>t.contains(A.x,A.y));else{let A=V.connectPoints?.length?V.connectPoints:[{x:V.startX,y:V.startY}];V.connectPoints=_s(A,g.x,g.y).filter(I=>t.contains(I.x,I.y))}$e(),$(!1);return}if(V.kind==="select"){let A=Math.max(1,Math.min(V.startX,V.lastX)),I=Math.min(t.width,Math.max(V.startX,V.lastX)),N=Math.max(1,Math.min(V.startY,V.lastY)),j=Math.min(t.height,Math.max(V.startY,V.lastY));x={x:A,y:N,width:I-A+1,height:j-N+1}}$e(),$(!1)}},{signal:e});let Ur=(m,g)=>{if(st.delete(m.pointerId),st.size<2&&(ot=null),!V||V.pointerId!==m.pointerId)return;let C=V;if(V=null,g){(C.kind==="brush"||C.kind==="erase_free")&&(t.commitBatch(),fe()),$(!1);return}if(C.kind==="pan"){m.button===2&&!C.moved&&s==="paste"&&Le("brush");return}if(C.kind==="brush"||C.kind==="erase_free"){t.commitBatch(),fe(),$(!0);return}if(C.kind==="line"){let E=Si(C.startX,C.startY,C.lastX,C.lastY);t.beginBatch("line");let A=0;for(let I of E)hi(I.x,I.y)&&A++;t.commitBatch(),A>0?Me():$(!1);return}if(C.kind==="connect"){let E=C.connectPoints?.length?C.connectPoints:[{x:C.startX,y:C.startY}],A=ye();Is(t,E,A,n)>0?(y={x:E[E.length-1].x,y:E[E.length-1].y},we.setTile(y),he.onTileSelected(y),Me()):$(!1);return}if(C.kind==="rect"||C.kind==="rect_outline"){let E=vn(C.startX,C.startY,C.lastX,C.lastY,C.kind==="rect");t.beginBatch(C.kind);let A=0;for(let I of E)hi(I.x,I.y)&&A++;t.commitBatch(),A>0?Me():$(!1);return}if(C.kind==="erase_rect"){t.eraseRect(C.startX,C.startY,C.lastX,C.lastY,r,n)>0?Me():$(!1);return}if(C.kind==="select"&&x){let E=x.x,A=x.y,I=x.x+x.width-1,N=x.y+x.height-1;w=t.copyRegion(E,A,I,N),y={x:E,y:A},we.setTile(y),he.onTileSelected(y),fe(),_==="prefabs"&&Ut(),O(f("clipboardReady").replace("{w}",String(w.width)).replace("{h}",String(w.height))),$(!1)}};oe.addEventListener("pointerup",m=>Ur(m,!1),{signal:e}),oe.addEventListener("pointercancel",m=>Ur(m,!0),{signal:e}),oe.addEventListener("pointerleave",()=>{V||(T=null,$e(),$(!1))},{signal:e}),window.addEventListener("keydown",m=>{let g=m.ctrlKey||m.metaKey;if(g&&m.key.toLowerCase()==="s"){m.preventDefault(),Nr();return}if(g&&m.key.toLowerCase()==="f"){m.preventDefault(),Ye.open(b.path);return}if(g&&m.key.toLowerCase()==="o"){m.preventDefault(),Wr();return}if(!jc(m.target)){if(m.key==="Alt"){k||(k=!0,Xt(),$(!1));return}if(m.code==="Space"){m.preventDefault(),P||(P=!0,De.classList.add("wb2-panning"));return}if(!g&&m.key.toLowerCase()==="x"&&!m.repeat){M=!0,Xt(),$(!1);return}if(g){let C=m.key.toLowerCase();if(C==="z"&&!m.shiftKey)m.preventDefault(),t.undo()&&Me();else if(C==="y"||C==="z"&&m.shiftKey)m.preventDefault(),t.redo()&&Me();else if(C==="c")m.preventDefault(),x?(w=t.copyRegion(x.x,x.y,x.x+x.width-1,x.y+x.height-1),O(f("clipboardReady").replace("{w}",String(w.width)).replace("{h}",String(w.height))),fe()):y&&(w=t.copyRegion(y.x,y.y,y.x,y.y),fe());else if(C==="x"){if(m.preventDefault(),x){let E=x.x,A=x.y,I=E+x.width-1,N=A+x.height-1;w=t.copyRegion(E,A,I,N),t.eraseRect(E,A,I,N,r,n),Me()}}else C==="v"&&w&&(m.preventDefault(),Le("paste"));return}if(m.key>="1"&&m.key<="9"){m.preventDefault(),Ee.selectSlot(Number(m.key)-1);return}if(m.key==="["){m.preventDefault(),Ee.stepPage(-1);return}if(m.key==="]"){m.preventDefault(),Ee.stepPage(1);return}switch(m.key.toLowerCase()){case"b":Le("brush");break;case"l":Le("line");break;case"c":Le("connect");break;case"r":s==="paste"||m.shiftKey?Wn():Le("rect");break;case"f":Le("fill");break;case"e":Le("erase");break;case"s":Le("select");break;case"v":w&&Le("paste");break;case"i":Le("inspect");break;case"p":{let C=T??y;C&&Fr(C.x,C.y,m.shiftKey);break}case"q":Wn();break;case"h":tn("h");break;case"j":tn("v");break;case"g":c=!c,fe(),$(!1);break;case"0":at();break;case"delete":case"backspace":x&&(m.preventDefault(),t.eraseRect(x.x,x.y,x.x+x.width-1,x.y+x.height-1,r,n)>0&&Me());break;case"escape":V?((V.kind==="brush"||V.kind==="erase_free")&&t.commitBatch(),V=null):Ye.isOpen?Ye.close():He.hidden?s==="paste"?Le("brush"):x?x=null:De.classList.contains("wb-focus")&&Lt.click():(He.hidden=!0,yt.setAttribute("aria-pressed","false")),$(!1);break}}},{signal:e}),window.addEventListener("keyup",m=>{m.key==="Alt"?(k=!1,Xt(),$(!1)):m.code==="Space"?(P=!1,De.classList.remove("wb2-panning")):m.key.toLowerCase()==="x"&&(M=!1,Xt(),$(!1))},{signal:e}),window.addEventListener("blur",()=>{k=!1,M=!1,P=!1,De.classList.remove("wb2-panning"),Xt(),$(!1)},{signal:e});function ro(){if(!T&&!V)return{hover:null,ghost:null};if(k&&T)return{hover:{x:T.x,y:T.y,color:"pick"},ghost:{points:[T],valid:!0,mode:"pick"}};if(V){if(V.kind==="line"){let m=Si(V.startX,V.startY,V.lastX,V.lastY);return{hover:T?{x:T.x,y:T.y,color:"hover"}:null,ghost:{points:m,valid:!0,mode:"line",prefabs:v??[b]}}}if(V.kind==="connect"){let m=V.connectPoints?.length?V.connectPoints:[{x:V.startX,y:V.startY}],g=ye(),C=kr(m,g,n),E=C.length?[C[Math.floor(C.length/2)]]:void 0;return{hover:T?{x:T.x,y:T.y,color:"hover"}:null,ghost:{points:m,valid:!0,mode:"line",prefabs:E}}}if(V.kind==="rect"||V.kind==="rect_outline"){let m=vn(V.startX,V.startY,V.lastX,V.lastY,V.kind==="rect");return{hover:T?{x:T.x,y:T.y,color:"hover"}:null,ghost:{points:m,valid:!0,mode:"rect",prefabs:v??[b]}}}if(V.kind==="erase_rect"){let m=vn(V.startX,V.startY,V.lastX,V.lastY,!0);return{hover:T?{x:T.x,y:T.y,color:"delete"}:null,ghost:{points:m,valid:!0,mode:"erase"}}}if(V.kind==="select")return{hover:T?{x:T.x,y:T.y,color:"select"}:null,ghost:null}}if(!T)return{hover:null,ghost:null};if(M||s==="erase")return{hover:{x:T.x,y:T.y,color:"delete"},ghost:{points:[T],valid:!0,mode:"erase"}};if(s==="paste"&&w)return{hover:{x:T.x,y:T.y,color:"hover"},ghost:{points:[T],valid:!0,mode:"paste",block:{width:w.width,height:w.height,tiles:w.tiles}}};if(s==="connect"){let m=ye(),g=kr([T],m,n);return{hover:{x:T.x,y:T.y,color:"hover"},ghost:{points:[T],valid:!0,mode:"place",prefabs:g.length?[g[0]]:void 0}}}return s==="brush"||s==="line"||s==="rect"||s==="rect_outline"?{hover:{x:T.x,y:T.y,color:"hover"},ghost:{points:[T],valid:!0,mode:"place",prefabs:v??[b]}}:{hover:{x:T.x,y:T.y,color:s==="inspect"?"select":"hover"},ghost:null}}function ao(){let m=document.documentElement.dataset.theme==="light",{hover:g,ghost:C}=ro(),E=x??(y?{x:y.x,y:y.y,width:1,height:1}:null);if(Re.render(t,{camera:B,filter:r,grid:c,lightTheme:m,multiZPreview:l&&t.zLevels.length>1,selection:E,hover:g,ghost:C}),!H){let A=oe.getBoundingClientRect();Re.renderMinimap(Ue,t,B,A.width||640,A.height||480)}$e()}function Xt(){k?(nt.hidden=!1,nt.className="wb2-mod-pill is-pick",nt.textContent=`ALT · ${f("eyedropper")}`,De.dataset.mod="pick"):M?(nt.hidden=!1,nt.className="wb2-mod-pill is-erase",nt.textContent=`X · ${f("quickErase")}`,De.dataset.mod="erase"):(nt.hidden=!0,delete De.dataset.mod)}function $e(){let m=T??y;if(Ir.textContent=m?`X ${m.x}  Y ${m.y}  Z ${t.z}`:`${t.width}×${t.height} Z${t.z}`,Gi.textContent=`${Math.round(B.zoom/32*100)}%`,Xi.textContent=Re.backend.toUpperCase(),Xi.title=Re.backend==="webgl2"?f("backendWebgl2Tip"):f("backendCanvas2dTip"),s==="connect"){let E=ye(),A=E.kind==="pipe"?` · L${E.pipingLayer}`:"";qi.textContent=`CONNECT(${E.kind.toUpperCase()}) · ${E.basePath}${A}`}else if(v)qi.textContent=`${f("stamp")} (${v.length} atoms)`;else{let E=ze(b,"dir")??n?.types[b.path]?.dir??2,A=Bc[E]??"";qi.textContent=`${b.path}${A?` ${A}`:""} · ${o?"SMART":"ADD"}`}let g=t.totalChangedTiles;jn.textContent=g>0?`${g} Δ`:f("editedBadge")+": 0",jn.classList.toggle("has-edits",g>0);let C=me.getStats();zr.textContent=`${C.sheetsLoaded} DMI · ${C.spritesCached} spr${C.pending?` · ${C.pending}…`:""}`}function fe(){let m=t.dirty;document.documentElement.dataset.worldDirty=De.dataset.dirty=String(m);let g=t.displayTitle?t.displayTitle:t.path?t.path.split(/[\\/]/).at(-1):f("untitled");Dn.textContent=g,Dn.title=t.path??t.displayTitle??f("untitled"),_r.textContent=`${t.width}×${t.height}`;let C=t.zLevels.map(A=>`${A}:${t.zNames?.get(A)??""}`),E=Array.from(it.options).map(A=>`${A.value}:${A.dataset.zname??""}`);C.join(",")!==E.join(",")&&it.replaceChildren(...t.zLevels.map(A=>{let I=t.zNames?.get(A),N=new Option(I?`Z${A} · ${I}`:`Z${A}`,String(A));return I&&(N.dataset.zname=I),N})),it.value=String(t.z),gt.hidden=t.zLevels.length<=1,gt.setAttribute("aria-pressed",String(l)),Ht.disabled=!t.canUndo,Nt.disabled=!t.canRedo;for(let[A,I]of Lr)I.setAttribute("aria-pressed",String(A===s)),A==="paste"&&(I.disabled=!w);si.setAttribute("aria-pressed",String(o)),oi.setAttribute("aria-pressed",String(c)),Ii.setAttribute("aria-pressed",String(r.areaTint)),Wt.hidden=!w,Wt.textContent=p==="replace"?f("pasteModeReplace"):f("pasteModeOverlay"),vt.classList.toggle("is-dirty",m),_t.setAttribute("aria-pressed",String(he.isOpen||he.isActive)),_t.classList.toggle("is-live-ready",he.isReady),_t.classList.toggle("is-live-booting",he.currentPhase==="booting"),In.hidden=!he.isReady,Xt(),$e()}let Gr=new ResizeObserver(()=>$(!0));Gr.observe(oe);let Xr=new MutationObserver(()=>$(!1));if(Xr.observe(document.documentElement,{attributes:!0,attributeFilter:["data-theme"]}),e.addEventListener("abort",()=>{clearTimeout(J),cancelAnimationFrame(X),Gr.disconnect(),Xr.disconnect(),Re.dispose(),me.dispose()},{once:!0}),Et(),y={x:Math.ceil(t.width/2),y:Math.ceil(t.height/2)},we.setTile(y),he.onTileSelected(y),fe(),!i&&!t.dirty)try{let m=sessionStorage.getItem(Ot);if(m){let g=JSON.parse(m);g.format==="dmrun-world-doc-v2"&&g.edits?.length>0&&confirm(f("draftRecovered"))?g.path&&!W.demo?Gn(async()=>{await wt(g.path,g.z||1),t.applyDraftSnapshot(g),Me()}):(xt(Ze.createBlank(g.width,g.height,g.z_levels?.length||1)),t.applyDraftSnapshot(g),Me()):sessionStorage.removeItem(Ot)}}catch{}Gt(!1),i&&!W.demo?Gn(()=>wt(i.path,i.z,{centerX:i.x+i.width/2,centerY:i.y+i.height/2,zoom:32})):requestAnimationFrame(()=>at())}function $s(a,e,i,t,n,r){let s=0,o=0,c=null,l=!1;a.addEventListener("pointerdown",h=>{if(h.button!==0||(c=a.closest(".wb2"),!c))return;l=!0,s=h.clientX;let p=n===1?a.previousElementSibling:a.nextElementSibling;o=p?p.getBoundingClientRect().width:260,a.setPointerCapture(h.pointerId),a.classList.add("is-dragging")},{signal:r}),a.addEventListener("pointermove",h=>{if(!l||!c)return;let p=(h.clientX-s)*n,b=Math.max(i,Math.min(t,Math.round(o+p)));c.style.setProperty(e,`${b}px`)},{signal:r});let d=()=>{l=!1,a.classList.remove("is-dragging")};a.addEventListener("pointerup",d,{signal:r}),a.addEventListener("pointercancel",d,{signal:r})}rn.mount=Ns;typeof window<"u"&&(window.__dmrunWorld={mount:Ns});})();
//! Built-in procedural 32x32 pixel-art sprite library for DMRun World Studio 2.0.
//! Provides original, zero-dependency, lazy-initialized SS13-style pixel art
//! whenever no workspace `.dme`/`.dmi` asset is loaded (or a sheet fails to load).
