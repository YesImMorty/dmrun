"use strict";(()=>{function yr(a){let e=a.trim();if(/^[a-z][a-z0-9+.-]+:\/\//i.test(e)&&!/^[a-z]:/i.test(e))return e;let t=e.replaceAll("\\","/").replace(/^\/\/\?\/UNC\//i,"//").replace(/^\/\/\?\/(?=[a-z]:\/)/i,"");return(t.startsWith("//")?"/":"")+t.replace(/\/{2,}/g,"/")}var Si=document.currentScript,{action:mt,addMessages:vd,api:W,area:yd,badge:xd,btn:wd,buildApiUrl:kd,buildAtelierImageUrl:Sd,copy:Md,disclosure:Pd,el:u,field:Ge,form:Pa,grid:xr,HttpError:Td,imports:Cd,input:de,modal:Ft,mono:wt,muted:Ie,numeric:Ln,panel:Ld,poll:_d,row:st,run:wr,scoped:Ed,segment:Ad,select:dt,stack:Id,t:Cn,toast:O,toggle:Rd,withBridgeToken:Dd,withBrowse:zd}=Si.services;function rt(a,e={}){return e.signal?.aborted?Promise.resolve(!1):new Promise(t=>{let i=!1,n=p=>{i||(i=!0,t(p))},r=u("button","",e.cancelLabel||Cn("cancel"));r.type="button",r.dataset.confirmCancel="true";let o=u("button",e.danger?"danger":"primary",e.confirmLabel||Cn("confirm"));o.type="button",o.dataset.confirmOk="true";let s=u("p","confirm-modal-msg",a),c=u("div","row confirm-modal-actions",r,o),l=Ft(e.title||"confirm",s,c);l.classList.add("confirm-modal"),l.dataset.confirmModal="true";let d=()=>{n(!1),l.open&&l.close()};e.signal?.addEventListener("abort",d,{once:!0}),r.onclick=()=>{n(!1),l.close()},o.onclick=()=>{n(!0),l.close()},l.addEventListener("cancel",()=>n(!1),{once:!0}),l.addEventListener("close",()=>{e.signal?.removeEventListener("abort",d),n(!1)},{once:!0}),(e.danger?r:o).focus()})}function Ta(a){if(!a||a.length>1024)return;let e=/^list\s*\(([^()]*)\)$/i.exec(a.trim());if(!e)return;let t=e[1].split(",");if(![9,12,16,20].includes(t.length)||t.some(n=>!n.trim()))return;let i=t.map(Number);if(i.every(Number.isFinite))return i.length<=12?[i[0],i[1],i[2],0,i[3],i[4],i[5],0,i[6],i[7],i[8],0,0,0,0,1,i[9]??0,i[10]??0,i[11]??0,0]:(i.length===16&&i.push(0,0,0,0),i)}function Ca(a,e){for(let t=0;t<a.length;t+=4){let i=a[t],n=a[t+1],r=a[t+2],o=a[t+3];for(let s=0;s<4;s++)a[t+s]=i*e[s]+n*e[s+4]+r*e[s+8]+o*e[s+12]+255*e[s+16]}}var La=[2,1,4,8],kr=[2,1,4,8,6,10,5,9];function _a(a,e,t,i){return a+i*e+t}function Ea(a,e,t,i){return{x:a%e*t,y:Math.floor(a/e)*i,width:t,height:i}}var zo="__builtin__/",ut="__builtin__/turfs",Pe="__builtin__/objs",si="__builtin__/pipes",qi="__builtin__/mobs";var Aa={black:"#1a1e24",white:"#e8eef5",red:"#e05252",crimson:"#dc2646",green:"#3dd67a",lime:"#5ce668",blue:"#4a9eff",cyan:"#4cc9f0",aqua:"#4cc9f0",yellow:"#f2c94c",gold:"#f2c94c",orange:"#f2943c",amber:"#e6a832",purple:"#a66cff",violet:"#a66cff",pink:"#f279b8",magenta:"#e65cd0",teal:"#2ca6a4",gray:"#8a96a6",grey:"#8a96a6",silver:"#b8c4d2",brown:"#9e6d47"},Ia={NORTH:1,SOUTH:2,EAST:4,WEST:8,NORTHEAST:5,SOUTHEAST:6,NORTHWEST:9,SOUTHWEST:10},Bo=new Set([1,2,4,5,6,8,9,10]),Va=["space","floor_iron","floor_dark","floor_white","floor_plating","floor_engine","floor_hazard","floor_catwalk",...Array.from({length:16},(a,e)=>`wall-${e}`),...Array.from({length:16},(a,e)=>`rwall-${e}`)],Oa=["grille","window","window_reinforced","window_spawner","lattice","catwalk","airlock","airlock_command","airlock_engineering","airlock_medical","airlock_security","airlock_external","airlock_glass","airlock_command_glass","airlock_engineering_glass","airlock_medical_glass","airlock_security_glass","airlock_external_glass","firedoor","computer","computer_comms","computer_crew","computer_sec","computer_eng","chair","chair_office",...Array.from({length:16},(a,e)=>`table-${e}`),"light","closet","closet_command","closet_engineering","closet_medical","closet_security","crate","apc","airalarm","firealarm","vending","bed","smes","power_terminal","vent_pump","vent_scrubber","disposal_bin","decal_hazard","decal_blue","decal_teal","decal_red","decal_amber","landmark","landmark_start","spawner"],ja=["human","human_command","human_medical","human_eng","human_sec"],$o=new Set(Va),Vo=new Set(Oa),Oo=new Set(ja),Mi=new Map;function It(a){return typeof a=="string"&&a.startsWith(zo)}function Ha(a,e){return It(a)?a===ut?$o.has(e)||e.startsWith("space:"):a===Pe?Vo.has(e):a===si?e.startsWith("cable:")||e.startsWith("pipe:")||e.startsWith("disposal:"):a===qi?Oo.has(e):!1:!1}function Na(a){if(a===ut)return[...Va];if(a===Pe)return[...Oa];if(a===qi)return[...ja];if(a===si)return["cable:4-8:#f2c94c","pipe:supply:smart:4","pipe:scrubbers:smart:2","disposal:segment"]}function Za(a){let e=(a||"").toLowerCase();if(e){if(e==="/turf/closed/wall"||e.startsWith("/turf/closed/wall/")||/^\/turf\/.*\/wall(\/|$)/.test(e)){let i=e.includes("r_wall")||e.includes("reinforced")||e.includes("plastitanium")||e.includes("titanium")||e.includes("vault")?"rwall":"wall";return{kind:"turf",smoothing_flags:1,base_icon_state:i,icon_state:`${i}-0`,smoothing_groups:["builtin_wall"],can_smooth_with:["builtin_wall","builtin_wall_neighbor"]}}if(/^\/obj\/machinery\/door\/(airlock|firedoor)(\/|$)/.test(e)||/^\/obj\/structure\/window\/(reinforced\/)?fulltile(\/|$)/.test(e)||/^\/obj\/effect\/spawner\/structure\/window(\/|$)/.test(e))return{kind:"obj",smoothing_groups:["builtin_wall_neighbor"]};if(/^\/obj\/structure\/table(\/|$)/.test(e))return{kind:"obj",smoothing_flags:1,base_icon_state:"table",icon_state:"table-0",smoothing_groups:["builtin_table"],can_smooth_with:["builtin_table"]}}}function Wa(a){if(!a)return null;let e=a.trim();return!e||e==="null"?null:e.length>=2&&(e.startsWith('"')&&e.endsWith('"')||e.startsWith("'")&&e.endsWith("'"))?e.slice(1,-1).replace(/\\(["'\\])/g,"$1"):e}function At(a){if(!a)return;let e=a.trim();if(!e||e==="null")return;let t=Number(e);return Number.isFinite(t)?t:void 0}function jo(a){if(!a)return;let e=a.trim(),t=e.toUpperCase();if(t in Ia)return Ia[t];let i=Number(e);return Number.isInteger(i)&&Bo.has(i)?i:void 0}function Fa(a){return a<0?0:a>1?1:a}function Ho(a){return a<0?0:a>255?255:Math.round(a)}function Ki(a){if(!a)return null;let e=Wa(a);if(!e)return null;let t=e.trim().toLowerCase();if(!t||t==="null"||t==="none")return null;if(t in Aa)return Ki(Aa[t]);if(t.startsWith("#")){let i=t.slice(1);if(i.length===3&&/^[0-9a-f]{3}$/.test(i))return[parseInt(i[0],16)*17,parseInt(i[1],16)*17,parseInt(i[2],16)*17];if((i.length===6||i.length===8)&&/^[0-9a-f]+$/.test(i))return[parseInt(i.slice(0,2),16),parseInt(i.slice(2,4),16),parseInt(i.slice(4,6),16)]}return null}function Mr(a,e,t){let i=n=>Ho(n).toString(16).padStart(2,"0");return`#${i(a)}${i(e)}${i(t)}`}function Ra(a,e){let t=Ki(a);return t?Mr(t[0],t[1],t[2]):e}function Ua(a,e){let t=Ki(a)??[180,180,180];return Mr(t[0]*e,t[1]*e,t[2]*e)}function Xa(a,e){let t=Ki(a)??[180,180,180];return Mr(t[0]+(255-t[0])*e,t[1]+(255-t[1])*e,t[2]+(255-t[2])*e)}function No(a,e){let t=e!==void 0&&Number.isFinite(e)?Fa(e/255):1,i=Ki(a);return i?[i[0]/255,i[1]/255,i[2]/255,t]:[1,1,1,t]}function _n(a){if(/\/directional\/north(\/|$)/.test(a))return 1;if(/\/directional\/south(\/|$)/.test(a))return 2;if(/\/directional\/east(\/|$)/.test(a))return 4;if(/\/directional\/west(\/|$)/.test(a))return 8}function gt(a){return a===1||a===2||a===4||a===8?a:a&2?2:a&1?1:a&4?4:a&8?8:2}function Ya(a){let e=(a.path||"").trim();if(!e)return;let t=e.toLowerCase();if(a.kind==="area"||t==="/area"||t.startsWith("/area/"))return;let i=null,n,r,o,s,c,l=0,d=0,p=0,f=0,g=0,y;if(a.vars&&a.vars.length>0)for(let m=0;m<a.vars.length;m++){let{key:P,value:S}=a.vars[m];switch(P){case"icon_state":i=Wa(S);break;case"dir":{let w=jo(S);w!==void 0&&(n=w);break}case"color":r=S.trim()==="null"?null:S;break;case"alpha":{let w=At(S);w!==void 0&&(o=w);break}case"layer":{let w=At(S);w!==void 0&&(s=w);break}case"plane":{let w=At(S);w!==void 0&&(c=w);break}case"pixel_x":{let w=At(S);w!==void 0&&(l=w);break}case"pixel_y":{let w=At(S);w!==void 0&&(d=w);break}case"pixel_w":{let w=At(S);w!==void 0&&(p=w);break}case"pixel_z":{let w=At(S);w!==void 0&&(f=w);break}case"invisibility":{let w=At(S);w!==void 0&&(g=w);break}case"piping_layer":{let w=At(S);w!==void 0&&Number.isInteger(w)&&w>=1&&w<=5&&(y=w);break}default:break}}let x=o!==void 0&&Number.isFinite(o)?Fa(o/255):1,M=(m,P,S,w,T=!1)=>({icon:m,state:P,dir:w??n??_n(t)??2,color:T?[1,1,1,x]:No(r,o),layer:s??S,plane:c??0,pixelX:l+p,pixelY:d+f,invisibility:g,gagsConfig:null,gagsColors:null});if(a.kind==="turf"||t==="/turf"||t.startsWith("/turf/")){if(t.includes("space")||t.includes("openspace")||t.includes("open_space")){let m=i&&i.trim()?`space:${i.trim()}`:"space";return M(ut,m,2,2)}if(t.includes("/closed/")||t.includes("wall")){let m=t.includes("r_wall")||t.includes("reinforced")||t.includes("plastitanium")||t.includes("titanium")||t.includes("vault");return M(ut,m?"rwall-0":"wall-0",2,2)}return t.includes("plating")?M(ut,"floor_plating",2,2):t.includes("catwalk")?M(ut,"floor_catwalk",2,2):t.includes("hazard")?M(ut,"floor_hazard",2,2):t.includes("engine")?M(ut,"floor_engine",2,2):t.includes("white")||t.includes("medical")||t.includes("sterile")||t.includes("freezer")?M(ut,"floor_white",2,2):t.includes("dark")||t.includes("blue")||t.includes("command")||t.includes("bridge")?M(ut,"floor_dark",2,2):M(ut,"floor_iron",2,2)}if(a.kind==="mob"||t==="/mob"||t.startsWith("/mob/")){let m="human";return t.includes("captain")||t.includes("command")||t.includes("hop")?m="human_command":t.includes("medical")||t.includes("doctor")||t.includes("cmo")?m="human_medical":t.includes("engineer")||t.includes("atmos")||t.includes("ce")?m="human_eng":(t.includes("security")||t.includes("officer")||t.includes("warden"))&&(m="human_sec"),M(qi,m,4)}if(t.includes("/effect/spawner/structure/window"))return M(Pe,"window_spawner",3.2,2);if(t.includes("/effect/turf_decal")||t.includes("/effect/decal")){let m="decal_hazard";return t.includes("blue")||t.includes("command")?m="decal_blue":t.includes("green")||t.includes("teal")||t.includes("medical")?m="decal_teal":t.includes("red")||t.includes("sec")?m="decal_red":(t.includes("yellow")||t.includes("amber")||t.includes("delivery"))&&(m="decal_amber"),M(Pe,m,2.04)}if(t.includes("/effect/landmark")){let m=t.includes("start")||t.includes("latejoin")||t.includes("spawn");return M(Pe,m?"landmark_start":"landmark",10,2)}if(t.includes("/effect/spawner")||t.includes("/effect/mapping_helpers")||t.includes("/effect/abstract"))return M(Pe,"spawner",10,2);if(/\/(cable|wire|wiring)(\/|$)/.test(t)){let m=i&&/^[0-9]+(?:-[0-9]+)*$/.test(i.trim())?i.trim():"4-8",P="#f2c94c";t.includes("/red")?P="#e05252":t.includes("/blue")?P="#4a9eff":t.includes("/green")?P="#3dd67a":t.includes("/orange")?P="#f2943c":t.includes("/cyan")?P="#4cc9f0":t.includes("/white")?P="#dce6f2":t.includes("/pink")&&(P="#f279b8");let S=Ra(r,P);return M(si,`cable:${m}:${S}`,2.44,2,!0)}if(/\/(disposalpipe|disposal_pipe|disposal_pipes|disposals?\/pipe)/.test(t)){let m="segment";return t.includes("junction")?m="junction":t.includes("trunk")&&(m="trunk"),M(si,`disposal:${m}`,2.35)}if(t.includes("vent_pump"))return M(Pe,"vent_pump",2.46);if(t.includes("vent_scrubber"))return M(Pe,"vent_scrubber",2.46);if(/\/(atmospherics\/pipe|atmospherics\/components|pipes?)(\/|$)/.test(t)){let m=/(?:\/layer_?|[_-]l)([1-5])(?=\/|$)/i.exec(t),P=y??(m?Number(m[1]):t.includes("supply")?4:t.includes("scrub")?2:3),S="general";t.includes("supply")?S="supply":t.includes("scrub")?S="scrubbers":t.includes("fuel")||t.includes("orange")?S="orange":t.includes("yellow")?S="yellow":t.includes("cyan")?S="cyan":t.includes("blue")?S="blue":t.includes("red")?S="red":t.includes("green")?S="green":(t.includes("violet")||t.includes("purple"))&&(S="purple"),r&&(S=Ra(r,"#74b88a"));let w="smart";return t.includes("/smart/")||(t.includes("manifold4w")?w="manifold4w":t.includes("manifold")?w="manifold":w="simple"),M(si,`pipe:${S}:${w}:${P}`,2.4+P*.004,n??2,!!r)}if(t.includes("firedoor")||t.includes("firelock"))return M(Pe,"firedoor",3.12);if(t.includes("airlock")||t.includes("/door")){let m=t.includes("glass"),P="airlock";return t.includes("external")||t.includes("highsecurity")||t.includes("vault")?P="airlock_external":t.includes("command")||t.includes("bridge")?P="airlock_command":t.includes("engineering")||t.includes("atmos")?P="airlock_engineering":t.includes("medical")||t.includes("virology")||t.includes("medbay")?P="airlock_medical":(t.includes("security")||t.includes("brig"))&&(P="airlock_security"),m&&(P+="_glass"),M(Pe,P,3.1)}if(t.includes("grille"))return M(Pe,"grille",2.9,2);if(t.includes("window")){let m=t.includes("reinforced")||t.includes("plastitanium")||t.includes("fulltile");return M(Pe,m?"window_reinforced":"window",3.2,2)}if(t.includes("lattice/catwalk"))return M(Pe,"catwalk",2.2,2);if(t.includes("lattice"))return M(Pe,"lattice",2.2,2);if(t.includes("computer")||t.includes("console")){let m="computer";return t.includes("communications")||t.includes("comms")?m="computer_comms":t.includes("crew")||t.includes("med_data")||t.includes("medical")?m="computer_crew":t.includes("security")||t.includes("sec_data")||t.includes("brig")?m="computer_sec":(t.includes("power")||t.includes("atmos")||t.includes("engine")||t.includes("solar"))&&(m="computer_eng"),M(Pe,m,3.05)}if(t.includes("chair")||t.includes("stool")){let m=t.includes("office")||t.includes("comfy")||t.includes("captain");return M(Pe,m?"chair_office":"chair",3.02)}if(t.includes("/table"))return M(Pe,"table-0",3,2);if(/\/machinery\/light(\/|$)/.test(t)||t.endsWith("/light"))return M(Pe,"light",3.3);if(t.includes("/closet/crate")||t.includes("/crate"))return M(Pe,"crate",3.04,2);if(t.includes("/closet")||t.includes("/locker")){let m="closet";return t.includes("command")||t.includes("captain")?m="closet_command":t.includes("engineering")||t.includes("atmos")?m="closet_engineering":t.includes("medical")||t.includes("medbay")||t.includes("doctor")?m="closet_medical":(t.includes("security")||t.includes("warden")||t.includes("hos"))&&(m="closet_security"),M(Pe,m,3.06,2)}if(t.includes("/power/apc")||t.endsWith("/apc"))return M(Pe,"apc",3.3,n??_n(t)??1);if(t.includes("/power/smes")||t.endsWith("/smes"))return M(Pe,"smes",3.06,2);if(t.includes("/power/terminal"))return M(Pe,"power_terminal",2.45);if(t.includes("airalarm"))return M(Pe,"airalarm",3.3,n??_n(t)??1);if(t.includes("firealarm"))return M(Pe,"firealarm",3.3,n??_n(t)??1);if(t.includes("vending"))return M(Pe,"vending",3.06,2);if(t.includes("/bed"))return M(Pe,"bed",3.01,2);if(t.includes("/machinery/disposal"))return M(Pe,"disposal_bin",3.05,2)}function we(a,e=1){let t=(s,c,l,d,p)=>{if(l<=0||d<=0)return;a.fillStyle=p;let f=Math.round(s),g=Math.round(c),y=Math.round(l),x=Math.round(d);e===1?a.fillRect(f,g,y,x):e===4?a.fillRect(32-g-x,f,x,y):e===2?a.fillRect(32-f-y,32-g-x,y,x):a.fillRect(g,32-f-y,x,y)},i=(s,c,l)=>t(s,c,1,1,l),n=(s,c,l,d)=>t(s,c,l,1,d),r=(s,c,l,d)=>t(s,c,1,l,d);return{px:i,rect:t,hline:n,vline:r,box:(s,c,l,d,p)=>{n(s,c,l,p),n(s,c+d-1,l,p),r(s,c,d,p),r(s+l-1,c,d,p)}}}function Zo(a){let e=2166136261;for(let t=0;t<a.length;t++)e=Math.imul(e^a.charCodeAt(t),16777619);return e>>>0}function Wo(a){let e=a>>>0;return()=>{e=e+1831565813>>>0;let t=Math.imul(e^e>>>15,1|e);return t=t+Math.imul(t^t>>>7,61|t)^t,((t^t>>>14)>>>0)/4294967296}}function Fo(a,e){let t=we(a);t.rect(0,0,32,32,"#080d18");let i=Wo(Zo(e||"space")^2654435769);for(let o=0;o<14;o++){let s=Math.floor(i()*32),c=Math.floor(i()*32);t.px(s,c,o%2===0?"#0d1526":"#101b30")}let n=["#e8f2ff","#9fe3ff","#ffd694","#b8ccf2","#6ec5eb"],r=7;for(let o=0;o<r;o++){let s=2+Math.floor(i()*28),c=2+Math.floor(i()*28),l=n[Math.floor(i()*n.length)];if(t.px(s,c,l),o===0){let d="rgba(180, 224, 255, 0.38)";t.px(s-1,c,d),t.px(s+1,c,d),t.px(s,c-1,d),t.px(s,c+1,d),t.px(s,c,"#ffffff")}}}function Uo(a){let e=we(a);e.rect(0,0,32,32,"#5b6470");for(let t=0;t<2;t++)for(let i=0;i<2;i++){let n=i*16,r=t*16,o=(i+t)%2===0?"#616b78":"#5c6673";e.rect(n+1,r+1,15,15,o),e.hline(n+1,r+1,14,"#727e8e"),e.vline(n+1,r+1,14,"#6c7787"),e.hline(n+2,r+15,14,"#4f5865"),e.vline(n+15,r+2,14,"#4f5865"),e.hline(n+4,r+5,6,"#677280"),e.hline(n+7,r+10,5,"#677280"),e.hline(n,r,16,"#3b434f"),e.vline(n,r,16,"#3b434f"),e.px(n+3,r+3,"#464f5c"),e.px(n+13,r+3,"#464f5c"),e.px(n+3,r+13,"#464f5c"),e.px(n+13,r+13,"#464f5c")}}function Xo(a){let e=we(a);e.rect(0,0,32,32,"#3a4556");for(let t=0;t<2;t++)for(let i=0;i<2;i++){let n=i*16,r=t*16;e.rect(n+1,r+1,15,15,(i+t)%2===0?"#3c485a":"#374252"),e.hline(n+1,r+1,14,"#4a586e"),e.vline(n+1,r+1,14,"#455267"),e.hline(n+2,r+15,14,"#2f3847"),e.vline(n+15,r+2,14,"#2f3847"),e.hline(n,r,16,"#232a36"),e.vline(n,r,16,"#232a36")}e.hline(2,15,12,"#4d6d96"),e.hline(18,15,12,"#4d6d96"),e.vline(15,2,12,"#4d6d96"),e.vline(15,18,12,"#4d6d96"),e.rect(15,15,2,2,"#6389b8")}function Yo(a){let e=we(a);e.rect(0,0,32,32,"#cfd8e0");for(let t=0;t<2;t++)for(let i=0;i<2;i++){let n=i*16,r=t*16;e.rect(n+1,r+1,15,15,(i+t)%2===0?"#d5dfe7":"#cdd7e0"),e.hline(n+1,r+1,14,"#e6eef4"),e.vline(n+1,r+1,14,"#e0e9f0"),e.hline(n+2,r+15,14,"#b8c5d1"),e.vline(n+15,r+2,14,"#b8c5d1"),e.hline(n,r,16,"#9aaab8"),e.vline(n,r,16,"#9aaab8")}e.rect(15,15,2,2,"#879dae"),e.px(0,0,"#879dae")}function Go(a){let e=we(a);e.rect(0,0,32,32,"#3c434d"),e.box(0,0,32,32,"#252a32"),e.hline(1,1,30,"#4c5562"),e.vline(1,1,30,"#48515d"),e.hline(1,30,30,"#2f353e"),e.vline(30,1,30,"#2f353e"),e.hline(2,16,28,"#292f38"),e.hline(2,17,28,"#47505c"),e.vline(16,2,28,"#292f38"),e.vline(17,2,28,"#47505c");for(let i=4;i<28;i++)i>13&&i<19||(e.px(i,i,"#2c323b"),e.px(i+1,i,"#48515e"));let t=[[3,3],[27,3],[3,27],[27,27],[13,3],[19,3],[13,27],[19,27],[3,13],[3,19],[27,13],[27,19]];for(let[i,n]of t)e.px(i,n,"#22272f"),e.px(i+1,n+1,"#596370")}function qo(a){let e=we(a);e.rect(0,0,32,32,"#3d444f"),e.box(0,0,32,32,"#252a32");for(let t=1;t<7;t++)for(let i=1;i<31;i++){let n=i+t>>2&1;e.px(i,t,n===0?"#d9a226":"#242830"),e.px(i,31-t,n===0?"#d9a226":"#242830")}e.hline(1,7,30,"#232830"),e.hline(1,24,30,"#232830"),e.rect(2,8,28,16,"#49525f"),e.hline(2,8,28,"#5d6878"),e.hline(2,23,28,"#38404b"),e.px(4,10,"#2c323c"),e.px(27,10,"#2c323c"),e.px(4,21,"#2c323c"),e.px(27,21,"#2c323c")}function Ko(a){let e=we(a);e.rect(0,0,32,32,"#363d47"),e.box(0,0,32,32,"#22272e");for(let t=4;t<=26;t+=6)for(let i=4;i<=24;i+=8)e.rect(i,t,5,3,"#1f242c"),e.hline(i,t+3,5,"#505a68");e.rect(1,1,5,2,"#d49b28"),e.rect(26,1,5,2,"#d49b28"),e.rect(1,29,5,2,"#d49b28"),e.rect(26,29,5,2,"#d49b28")}function Da(a,e){let t=we(a);e||t.rect(0,0,32,32,"#19202a"),t.box(0,0,32,32,"#2c3440"),t.box(1,1,30,30,"#647080"),t.hline(1,1,30,"#8391a3"),t.vline(1,1,30,"#7a8799");for(let i=5;i<28;i+=4)t.vline(i,2,28,"#4c5766"),t.vline(i+1,2,28,"#768394");for(let i=5;i<28;i+=4)t.hline(2,i,28,"#4c5766"),t.hline(2,i+1,28,"#768394");t.rect(2,15,28,2,"#5b6778"),t.rect(15,2,2,28,"#5b6778");for(let[i,n]of[[2,2],[28,2],[2,28],[28,28]])t.rect(i,n,2,2,"#98a6b8")}function Jo(a,e,t){let i=we(a),n=(e&1)!==0,r=(e&2)!==0,o=(e&4)!==0,s=(e&8)!==0;if(!t){i.rect(0,0,32,32,"#7e8b9b");let S=n?0:4,w=r?32:24,T=s?0:4,_=o?32:28;if(i.rect(T,S,_-T,w-S,"#7e8b9b"),_-T>=12&&w-S>=12&&(i.box(T+3,S+3,_-T-6,w-S-6,"#6d7a8a"),i.hline(T+4,S+4,_-T-8,"#8c99aa")),i.hline(T,12,_-T,"#738090"),i.vline(16,S,w-S,"#738090"),s||(i.rect(0,0,2,32,"#242b36"),i.rect(2,n?0:2,2,r?32-(n?0:2):28-(n?0:2),"#98a6b8")),o||(i.rect(30,0,2,32,"#242b36"),i.rect(28,n?0:2,2,r?32-(n?0:2):28-(n?0:2),"#546070")),n||(i.rect(0,0,32,2,"#242b36"),i.rect(s?0:2,2,(o?32:30)-(s?0:2),2,"#a4b3c4"),i.hline(s?0:3,4,(o?32:29)-(s?0:3),"#8b98a8")),!r){let k=s?0:2,C=(o?32:30)-k;i.hline(k,23,C,"#627082"),i.rect(k,24,C,6,"#546070");for(let A=6;A<=26;A+=6)A>k+1&&A<k+C-2&&(i.vline(A,24,6,"#465160"),i.vline(A+1,24,6,"#5e6b7c"));i.rect(0,30,32,2,"#242b36"),s||i.rect(0,24,2,8,"#242b36"),o||i.rect(30,24,2,8,"#242b36")}!n&&!s&&(i.px(5,5,"#4a5564"),i.px(6,6,"#9aa8ba")),!n&&!o&&(i.px(26,5,"#4a5564"),i.px(25,6,"#9aa8ba")),!r&&!s&&(i.px(5,20,"#4a5564"),i.px(6,21,"#9aa8ba")),!r&&!o&&(i.px(26,20,"#4a5564"),i.px(25,21,"#9aa8ba"));return}i.rect(0,0,32,32,"#8e99a8");let c=n?0:4,l=r?32:24,d=s?0:4,p=o?32:28,f=Math.max(4,d+2),g=Math.max(4,c+1),y=Math.min(28,p-2),x=Math.min(24,l-2),M=y-f,m=x-g;if(M>=8&&m>=8){i.rect(f,g,M,m,"#626d7d"),i.box(f,g,M,m,"#333c4a");let S=Math.max(M,m)-2;for(let _=0;_<S;_++){let k=f+1+Math.floor(_*(M-3)/Math.max(1,S-1)),C=g+1+Math.floor(_*(m-3)/Math.max(1,S-1)),A=x-2-Math.floor(_*(m-3)/Math.max(1,S-1));i.rect(k,C,2,2,"#394352"),i.px(k,C,"#9aa6b5"),i.rect(k,A,2,2,"#394352"),i.px(k,A,"#9aa6b5")}let w=Math.floor((f+y)/2)-2,T=Math.floor((g+x)/2)-2;i.rect(w,T,4,4,"#7a8696"),i.box(w,T,4,4,"#2f3745"),i.px(w+1,T+1,"#b4c0cf")}if(n&&(i.rect(13,0,6,g+1,"#6f7b8c"),i.vline(13,0,g+1,"#333c4a"),i.vline(18,0,g+1,"#333c4a"),i.vline(14,0,g,"#a6b3c2")),r&&(i.rect(13,x-1,6,33-x,"#6f7b8c"),i.vline(13,x-1,33-x,"#333c4a"),i.vline(18,x-1,33-x,"#333c4a"),i.vline(14,x,32-x,"#a6b3c2")),s&&(i.rect(0,11,f+1,6,"#6f7b8c"),i.hline(0,11,f+1,"#333c4a"),i.hline(0,16,f+1,"#333c4a"),i.hline(0,12,f,"#a6b3c2")),o&&(i.rect(y-1,11,33-y,6,"#6f7b8c"),i.hline(y-1,11,33-y,"#333c4a"),i.hline(y-1,16,33-y,"#333c4a"),i.hline(y,12,32-y,"#a6b3c2")),s||(i.rect(0,0,2,32,"#1c222b"),i.rect(2,n?0:2,2,r?32-(n?0:2):28-(n?0:2),"#aebacc"),i.vline(4,n?0:4,(r?32:24)-(n?0:4),"#465060")),o||(i.rect(30,0,2,32,"#1c222b"),i.rect(28,n?0:2,2,r?32-(n?0:2):28-(n?0:2),"#586475"),i.vline(27,n?0:4,(r?32:24)-(n?0:4),"#38414f")),n||(i.rect(0,0,32,2,"#1c222b"),i.rect(s?0:2,2,(o?32:30)-(s?0:2),2,"#b8c4d4"),i.hline(s?0:4,4,(o?32:28)-(s?0:4),"#465060")),!r){let S=s?0:2,w=(o?32:30)-S;i.hline(S,23,w,"#333c4a"),i.rect(S,24,w,6,"#495364"),i.hline(S,24,w,"#6b788a");for(let T=8;T<=24;T+=8)T>S+1&&T<S+w-2&&(i.vline(T,24,6,"#28303b"),i.vline(T+1,24,6,"#657285"));i.rect(0,30,32,2,"#1c222b"),s||i.rect(0,24,2,8,"#1c222b"),o||i.rect(30,24,2,8,"#1c222b")}let P=[[3,3],[27,3],[3,21],[27,21]];for(let[S,w]of P)i.rect(S,w,2,2,"#28303d"),i.px(S,w,"#c6d2e0")}function Ga(a){let e=we(a);e.box(1,1,30,30,"#2f3844"),e.box(2,2,28,28,"#7c8896");for(let t=7;t<=25;t+=6)e.vline(t,2,28,"#333d4a"),e.vline(t+1,2,28,"#8a96a6"),e.hline(2,t,28,"#333d4a"),e.hline(2,t+1,28,"#8a96a6");for(let t=7;t<=25;t+=6)for(let i=7;i<=25;i+=6)e.px(i+1,t+1,"#bcc8d6")}function Qo(a){let e=we(a);e.rect(0,14,32,4,"#38424f"),e.hline(0,15,32,"#7e8c9e"),e.hline(0,17,32,"#242a33"),e.rect(14,0,4,32,"#38424f"),e.vline(15,0,32,"#7e8c9e"),e.vline(17,0,32,"#242a33");for(let t=3;t<14;t++)e.px(t,t,"#5c6878"),e.px(31-t,t,"#5c6878"),e.px(t,31-t,"#5c6878"),e.px(31-t,31-t,"#5c6878");e.rect(13,13,6,6,"#4d5866"),e.box(13,13,6,6,"#242a33"),e.px(15,15,"#a4b2c4")}function Sr(a,e,t=!1){t&&Ga(a);let i=we(a),n=e?"rgba(110, 210, 245, 0.52)":"rgba(130, 224, 252, 0.44)";i.rect(2,2,28,28,n),i.box(3,3,26,26,"rgba(165, 238, 255, 0.55)");for(let r=0;r<9;r++)i.px(6+r,14-r,"rgba(245, 253, 255, 0.78)"),i.px(7+r,14-r,"rgba(245, 253, 255, 0.42)");for(let r=0;r<6;r++)i.px(16+r,24-r,"rgba(235, 250, 255, 0.62)");for(let r=0;r<4;r++)i.px(11+r,20-r,"rgba(255, 255, 255, 0.48)");if(e){i.box(0,0,32,32,"#242c38"),i.box(1,1,30,30,"#68778a"),i.hline(1,1,30,"#97a6b8"),i.vline(1,1,30,"#8c9bad"),i.box(2,2,28,28,"#364150");for(let[r,o]of[[1,1],[27,1],[1,27],[27,27]])i.rect(r,o,4,4,"#586678"),i.box(r,o,4,4,"#242c38"),i.px(r+1,o+1,"#aebcc9")}else i.box(0,0,32,32,"#354556"),i.box(1,1,30,30,"#8ad6f2")}var za={airlock:{panel:"#7a8796",panelHi:"#9aa7b8",panelLo:"#566170",stripe:"#495463",led:"#3de678"},airlock_command:{panel:"#2d64b8",panelHi:"#4884de",panelLo:"#1e4582",stripe:"#e0b84c",led:"#3de678"},airlock_engineering:{panel:"#d49b28",panelHi:"#edb947",panelLo:"#966b14",stripe:"#2d333d",led:"#3de678"},airlock_medical:{panel:"#dce6ee",panelHi:"#f2f7fa",panelLo:"#b2c2d0",stripe:"#2ca6a4",led:"#3de678",medicalCross:!0},airlock_security:{panel:"#b83238",panelHi:"#da4d54",panelLo:"#7d1d22",stripe:"#2d333d",led:"#ffaa33"},airlock_external:{panel:"#3f4754",panelHi:"#5c6676",panelLo:"#2a303a",stripe:"#e6b32e",led:"#ff5c5c",hazard:!0}};function el(a,e,t){let i=e.endsWith("_glass"),n=i?e.slice(0,-6):e,r=za[n]??za.airlock,s=we(a,t===4||t===8?4:1);if(s.rect(0,0,32,32,"#222933"),s.rect(1,1,30,30,"#4b5564"),s.rect(1,1,4,30,"#626e7f"),s.vline(1,1,30,"#8391a3"),s.rect(27,1,4,30,"#4d5866"),s.vline(30,1,30,"#2f3742"),s.rect(5,1,22,3,"#363f4c"),s.rect(5,28,22,3,"#363f4c"),s.rect(5,4,10,24,r.panel),s.rect(17,4,10,24,r.panel),s.hline(5,4,10,r.panelHi),s.vline(5,4,24,r.panelHi),s.hline(17,4,10,r.panelHi),s.vline(17,4,24,r.panelHi),s.hline(5,27,10,r.panelLo),s.vline(14,4,24,r.panelLo),s.hline(17,27,10,r.panelLo),s.vline(26,4,24,r.panelLo),r.hazard)for(let c=5;c<=8;c++)for(let l=6;l<=25;l++){if(l===15||l===16)continue;let d=l+c>>2&1;s.px(l,c,d===0?"#e6b32e":"#1e232b"),s.px(l,31-c,d===0?"#e6b32e":"#1e232b")}else s.rect(6,6,8,3,r.stripe),s.rect(18,6,8,3,r.stripe),s.rect(6,23,8,3,r.stripe),s.rect(18,23,8,3,r.stripe);i?(s.rect(7,10,6,12,"rgba(110, 212, 245, 0.72)"),s.rect(19,10,6,12,"rgba(110, 212, 245, 0.72)"),s.box(6,9,8,14,"#2b3542"),s.box(18,9,8,14,"#2b3542"),s.px(8,12,"#e8faff"),s.px(9,11,"#e8faff"),s.px(20,12,"#e8faff"),s.px(21,11,"#e8faff")):r.medicalCross?(s.rect(11,14,10,4,"#2ca6a4"),s.rect(14,11,4,10,"#2ca6a4")):(s.box(7,11,6,10,r.panelLo),s.box(19,11,6,10,r.panelLo)),s.rect(15,3,2,26,"#1a2029"),s.rect(15,13,2,6,r.led),s.px(15,14,"#d6ffe4"),s.rect(2,14,2,4,r.led),s.rect(28,14,2,4,r.led)}function tl(a,e){let i=we(a,e===4||e===8?4:1);i.box(0,0,32,32,"#24191b"),i.rect(1,1,30,5,"#b83832"),i.rect(1,26,30,5,"#b83832"),i.rect(1,1,4,30,"#992c27"),i.rect(27,1,4,30,"#992c27"),i.rect(5,6,22,4,"#5d6672"),i.rect(5,22,22,4,"#5d6672"),i.hline(5,6,22,"#e6b32e"),i.hline(5,25,22,"#e6b32e"),i.rect(2,14,2,4,"#ff6b35"),i.rect(28,14,2,4,"#ff6b35")}var Ba={computer:{bg:"#10323c",fg:"#46d8d0",hi:"#a8fff8",led:"#3de678"},computer_comms:{bg:"#0e2f56",fg:"#48c9ff",hi:"#b8f0ff",led:"#48c9ff"},computer_crew:{bg:"#0d3824",fg:"#3df288",hi:"#b5ffd4",led:"#3df288"},computer_sec:{bg:"#42141a",fg:"#ff5c66",hi:"#ffb8bd",led:"#ff5c66"},computer_eng:{bg:"#3b290c",fg:"#ffc845",hi:"#fff0b3",led:"#ffc845"}};function il(a,e,t){let i=we(a),n=gt(t),r=Ba[e]??Ba.computer;if(i.rect(4,26,24,4,"rgba(8, 12, 20, 0.42)"),n===2){i.rect(4,3,24,25,"#1d232c"),i.rect(5,4,22,5,"#8390a1"),i.hline(5,4,22,"#a3b0c2"),i.rect(5,9,22,12,"#39424f"),i.rect(6,10,20,10,"#19202a"),i.rect(7,11,18,8,r.bg),e==="computer_crew"?(i.hline(8,15,3,r.fg),i.px(11,14,r.hi),i.px(12,12,r.hi),i.px(13,16,r.fg),i.px(14,15,r.fg),i.hline(15,15,4,r.fg),i.px(19,13,r.hi),i.px(20,16,r.fg),i.hline(21,15,3,r.fg),i.hline(8,12,4,"#24a85a"),i.hline(8,17,10,"#24a85a")):e==="computer_comms"?(i.hline(8,12,16,r.hi),i.hline(8,14,11,r.fg),i.hline(8,16,14,r.fg),i.rect(21,14,3,4,r.hi)):(i.hline(8,12,12,r.hi),i.hline(8,14,15,r.fg),i.hline(8,16,9,r.fg),i.hline(8,18,13,r.fg)),i.rect(5,21,22,6,"#677485"),i.hline(5,21,22,"#8794a6");for(let o=7;o<=21;o+=2)i.px(o,23,"#2b333f"),i.px(o,25,"#2b333f");i.px(24,23,r.led),i.px(24,25,"#ff5c5c")}else if(n===1){i.rect(4,3,24,25,"#1d232c"),i.rect(5,4,22,3,r.fg),i.rect(5,7,22,20,"#6c7888"),i.hline(5,7,22,"#92a0b2"),i.rect(7,10,18,13,"#546070");for(let o=12;o<=20;o+=2)i.hline(9,o,14,"#2b333f");i.rect(5,24,22,3,"#495463")}else if(n===4){i.rect(4,4,24,24,"#1d232c"),i.rect(5,5,13,22,"#738091"),i.hline(5,5,13,"#99a7b8"),i.vline(5,5,22,"#8c99ab");for(let o=9;o<=21;o+=3)i.hline(7,o,7,"#4b5666");i.rect(18,7,5,18,"#252d38"),i.rect(19,9,4,14,r.bg),i.vline(20,10,12,r.fg),i.vline(21,11,8,r.hi),i.rect(23,8,4,16,"#667384");for(let o=10;o<=21;o+=2)i.px(25,o,"#2b333f");i.px(25,23,r.led)}else{i.rect(4,4,24,24,"#1d232c"),i.rect(14,5,13,22,"#738091"),i.hline(14,5,13,"#99a7b8");for(let o=9;o<=21;o+=3)i.hline(18,o,7,"#4b5666");i.rect(9,7,5,18,"#252d38"),i.rect(9,9,4,14,r.bg),i.vline(11,10,12,r.fg),i.vline(10,11,8,r.hi),i.rect(5,8,4,16,"#667384");for(let o=10;o<=21;o+=2)i.px(6,o,"#2b333f");i.px(6,23,r.led)}}function nl(a,e,t){let i=we(a),n=gt(t),r=e?"#35537a":"#515f70",o=e?"#4b71a3":"#6c7c91",s=e?"#233956":"#3a4554",c=e?"#2a313c":"#8896a8",l="#1a2029";i.rect(8,24,16,4,"rgba(8, 12, 20, 0.38)"),e?(i.rect(8,22,3,3,"#272e38"),i.rect(21,22,3,3,"#272e38"),i.rect(14,24,4,3,"#272e38"),i.rect(10,21,12,2,"#4b5563")):(i.rect(9,21,2,6,"#626e7e"),i.rect(21,21,2,6,"#626e7e"),i.px(9,26,l),i.px(21,26,l)),i.rect(8,11,16,12,l),i.rect(9,12,14,10,r),i.hline(9,12,14,o),i.hline(9,21,14,s),e&&(n===1||n===2?(i.rect(6,12,3,10,l),i.rect(7,13,1,8,"#4b5769"),i.rect(23,12,3,10,l),i.rect(24,13,1,8,"#4b5769")):(i.rect(10,9,12,3,l),i.rect(11,10,10,1,"#4b5769"),i.rect(10,21,12,3,l),i.rect(11,22,10,1,"#4b5769"))),n===1?(i.rect(8,18,16,6,l),i.rect(9,19,14,4,s),i.hline(9,19,14,o),i.hline(10,22,12,c)):n===2?(i.rect(8,5,16,8,l),i.rect(9,6,14,6,r),i.hline(9,6,14,o),i.hline(9,11,14,s),e&&i.rect(12,4,8,3,o)):n===4?(i.rect(6,7,6,16,l),i.rect(7,8,4,14,r),i.vline(7,8,14,o),i.vline(10,8,14,s)):(i.rect(20,7,6,16,l),i.rect(21,8,4,14,r),i.vline(21,8,14,o),i.vline(24,8,14,s))}function rl(a,e){let t=we(a),i=(e&1)!==0,n=(e&2)!==0,r=(e&4)!==0,o=(e&8)!==0,s=o?0:2,c=r?32:30,l=i?0:3,d=n?32:25;n||(t.rect(s+1,28,c-s-2,3,"rgba(8, 12, 20, 0.36)"),o||(t.rect(s+1,25,3,5,"#242c36"),t.vline(s+2,25,4,"#6f7d8f")),r||(t.rect(c-4,25,3,5,"#242c36"),t.vline(c-3,25,4,"#6f7d8f"))),t.rect(s,l,c-s,d-l,"#99a7b7"),t.hline(s+3,Math.min(d-4,l+5),Math.max(0,c-s-6),"#a6b4c4"),t.hline(s+4,Math.min(d-3,l+11),Math.max(0,c-s-9),"#8f9dad"),i||(t.hline(s,l,c-s,"#242c36"),t.hline(o?0:s+1,l+1,(r?32:c-1)-(o?0:s+1),"#c4d0de")),o||(t.vline(s,l,d-l,"#242c36"),t.vline(s+1,i?0:l+1,(n?32:d-1)-(i?0:l+1),"#b5c2d1")),r||(t.vline(c-1,l,d-l,"#242c36"),t.vline(c-2,i?0:l+1,(n?32:d-1)-(i?0:l+1),"#758394")),n||(t.hline(s+(o?0:1),d-3,c-s-(o?0:1)-(r?0:1),"#728091"),t.rect(s,d-2,c-s,2,"#596575"),t.hline(s,d,c-s,"#242c36"),o||t.vline(s,d-2,3,"#242c36"),r||t.vline(c-1,d-2,3,"#242c36"))}function al(a,e){let t=we(a,gt(e));t.rect(6,2,20,8,"rgba(255, 244, 184, 0.22)"),t.rect(8,3,16,5,"rgba(255, 248, 204, 0.34)"),t.rect(7,0,18,5,"#252c36"),t.rect(8,0,3,4,"#677586"),t.rect(21,0,3,4,"#677586"),t.rect(10,1,12,3,"#fff4b8"),t.hline(11,2,10,"#ffffff")}function sl(a,e){let t=we(a,gt(e));t.rect(7,1,18,14,"#1d232c"),t.rect(8,2,16,12,"#808d9e"),t.hline(8,2,16,"#a6b3c4"),t.hline(8,13,16,"#576373"),t.rect(10,4,12,5,"#1d2733"),t.rect(11,5,2,2,"#3de678"),t.rect(15,5,2,2,"#4ab8ff"),t.rect(19,5,2,2,"#ffd24a"),t.rect(10,10,8,2,"#394452"),t.rect(19,10,3,2,"#3de678")}function ol(a,e){let t=we(a,gt(e));t.rect(9,1,14,11,"#1d232c"),t.rect(10,2,12,9,"#9aa8b8"),t.rect(11,4,10,4,"#153242"),t.hline(12,5,8,"#4cc9f0"),t.px(12,9,"#3de678"),t.px(15,9,"#4cc9f0")}function ll(a,e){let t=we(a,gt(e));t.rect(10,1,12,11,"#261518"),t.rect(11,2,10,9,"#c4353c"),t.rect(13,4,6,5,"#e6eef5"),t.hline(14,6,4,"#c4353c"),t.px(18,3,"#ffd24a")}function cl(a,e){let t=we(a),i="#7b8899",n="#9aa7b8",r="#556170",o="#475261",s="#3de678";e==="closet_medical"?(i="#dce6ee",n="#f2f7fa",r="#adbcc9",o="#2ca6a4"):e==="closet_command"?(i="#2f5da8",n="#487ed1",r="#1f3f75",o="#e0b84c"):e==="closet_engineering"?(i="#c99224",n="#e8b446",r="#8c6211",o="#2f3540"):e==="closet_security"&&(i="#ad3036",n="#d44a50",r="#731c20",o="#2d333d",s="#ffaa33"),t.rect(5,27,22,3,"rgba(8, 12, 20, 0.42)"),t.rect(6,3,20,26,"#1b212a"),t.rect(7,4,18,24,i),t.hline(7,4,18,n),t.vline(7,4,24,n),t.hline(7,27,18,r),t.vline(24,4,24,r),t.hline(10,7,12,r),t.hline(10,9,12,r),t.hline(10,11,12,r),t.rect(7,14,18,3,o),t.vline(21,5,22,r),t.rect(19,18,2,5,"#dce6f2"),t.px(19,18,"#ffffff"),t.rect(10,19,2,2,s)}function dl(a){let e=we(a);e.rect(4,26,24,3,"rgba(8, 12, 20, 0.42)"),e.rect(4,6,24,22,"#1c222b"),e.rect(5,7,22,20,"#6d7a8a"),e.hline(5,7,22,"#92a0b2"),e.rect(7,10,18,14,"#546070"),e.hline(7,14,18,"#3e4856"),e.hline(7,19,18,"#3e4856"),e.rect(13,12,6,3,"#d9a226")}function ul(a){let e=we(a);e.rect(4,27,24,3,"rgba(8, 12, 20, 0.42)"),e.rect(5,2,22,27,"#1a2029"),e.rect(6,3,20,25,"#3b5678"),e.hline(6,3,20,"#5e82ad"),e.rect(8,5,16,3,"#4cc9f0"),e.hline(9,6,14,"#d4f7ff"),e.rect(7,9,13,12,"#152536"),e.box(7,9,13,12,"#24364a");let t=[["#ff5c66","#ffd24a","#4cc9f0","#3de678"],["#4cc9f0","#ff9442","#e8eef5","#ff5c66"],["#3de678","#ffd24a","#a66cff","#4cc9f0"]];for(let i=0;i<3;i++){let n=10+i*4;e.hline(8,n+2,11,"#4e6278");for(let r=0;r<4;r++)e.rect(8+r*3,n,2,2,t[i][r])}e.rect(21,9,4,12,"#263447"),e.px(22,11,"#3de678"),e.px(22,13,"#ffd24a"),e.rect(22,16,2,3,"#8a99ad"),e.rect(8,23,12,4,"#1c2430"),e.hline(9,24,10,"#4e5d70")}function pl(a){let e=we(a);e.rect(5,27,22,3,"rgba(8, 12, 20, 0.36)"),e.rect(5,3,22,25,"#1e252e"),e.rect(6,4,20,23,"#8a96a6"),e.hline(6,4,20,"#aebbc9"),e.rect(7,6,18,20,"#e6eef5"),e.rect(9,7,14,5,"#ffffff"),e.hline(9,11,14,"#c0cedb"),e.box(8,6,16,6,"#c8d5e2"),e.rect(7,13,18,13,"#2f7e9c"),e.hline(7,13,18,"#d4e2ec"),e.hline(7,14,18,"#47a3c4"),e.hline(7,24,18,"#215c73"),e.vline(24,14,12,"#215c73"),e.rect(6,25,20,2,"#6c7888")}function hl(a){let e=we(a);e.rect(3,27,26,3,"rgba(8, 12, 20, 0.44)"),e.rect(3,3,26,25,"#1a2029"),e.rect(4,4,24,23,"#546070"),e.hline(4,4,24,"#7a8899");for(let t=6;t<=14;t+=3)e.rect(t,7,2,16,"#c97a2b"),e.vline(t,7,16,"#eb9d49");e.rect(18,7,8,16,"#1a222c"),e.rect(20,9,4,3,"#3de678"),e.rect(20,13,4,3,"#ffd24a"),e.rect(20,17,4,3,"#ff9442"),e.rect(6,24,20,2,"#d9a226")}function fl(a,e){let t=we(a,gt(e));t.rect(9,10,14,14,"#1c222b"),t.rect(10,11,12,12,"#6a7686"),t.rect(12,13,8,8,"#c97a2b"),t.rect(14,15,4,4,"#f2c94c"),t.rect(14,4,4,7,"#8a96a6")}function $a(a,e){let t=we(a),i=e?"#ef476f":"#4cc9f0",n=e?"#8c1d38":"#1d6e8a";t.rect(7,7,18,18,"#1e252e"),t.rect(8,8,16,16,"#788596"),t.box(8,8,16,16,i),t.rect(10,10,12,12,"#242c38");for(let r=11;r<=20;r+=3)t.hline(11,r,10,"#5e6b7c"),t.hline(11,r+1,10,n);t.px(9,9,"#e8f8ff")}function bl(a){let e=we(a);e.rect(5,26,22,3,"rgba(8, 12, 20, 0.4)"),e.rect(6,5,20,22,"#1c222b"),e.rect(7,6,18,20,"#687a8c"),e.hline(7,6,18,"#8da2b8"),e.rect(9,9,14,7,"#1e2630"),e.hline(10,10,12,"#3a4859"),e.rect(10,19,12,4,"#d9a226"),e.hline(11,21,10,"#242930"),e.rect(20,7,2,2,"#3de678")}function ml(a,e,t){let i=we(a),n=e.split("-").map(d=>Number(d.trim())).filter(d=>Number.isInteger(d)&&d>=0&&d<=10),r=n.length>0?n:[4,8],o="#1b2029",s=Ua(t,.68),c=Xa(t,.45),l=(d,p)=>{let f=Math.floor(d/2),g=15-f;i.rect(g,g,d,d,p);for(let y=0;y<r.length;y++){let x=r[y];if(x===0)i.rect(g-1,g-1,d+2,d+2,p);else if(x===1)i.rect(g,0,d,15+f+1,p);else if(x===2)i.rect(g,g,d,32-g,p);else if(x===4)i.rect(g,g,32-g,d,p);else if(x===8)i.rect(0,g,15+f+1,d,p);else{let M=x&4?1:-1,m=x&2?1:-1;for(let P=0;P<=16;P++)i.rect(15+M*P-f,15+m*P-f,d,d,p)}}};l(5,o),l(3,s),l(2,t),l(1,c)}function gl(a){if(a.startsWith("#"))return a;switch(a){case"supply":return"#4cc9f0";case"scrubbers":return"#ef476f";case"orange":return"#f59e0b";case"yellow":return"#f2c94c";case"cyan":return"#38d9e8";case"blue":return"#4a9eff";case"red":return"#e85454";case"green":return"#4ad982";case"purple":return"#a66cff";default:return"#74b88a"}}function vl(a,e){return a==="manifold4w"?15:a==="manifold"?15&~gt(e):e===5||e===6||e===9||e===10?e:e===4||e===8?12:3}function yl(a,e,t,i,n){let r=we(a),o=gl(e),s="#18202b",c=Ua(o,.58),l=Xa(o,.48),p=(Math.max(1,Math.min(5,i))-3)*6,f=15+p,g=15+p,y=vl(t,n),x=(y&1)!==0,M=(y&2)!==0,m=(y&4)!==0,P=(y&8)!==0,S=(w,T,_=0)=>{let k=f-Math.floor(w/2)+_,C=g-Math.floor(w/2)+_;r.rect(k,C,w,w,T),x&&r.rect(k,0,w,C+w,T),M&&r.rect(k,C,w,32-C,T),P&&r.rect(0,C,k+w,w,T),m&&r.rect(k,C,32-k,w,T)};S(6,s),S(4,c),S(3,o),S(1,l,0),x&&g>4&&r.rect(f-3,2,6,2,c),M&&g<27&&r.rect(f-3,28,6,2,c),P&&f>4&&r.rect(2,g-3,2,6,c),m&&f<27&&r.rect(28,g-3,2,6,c)}function xl(a,e){if(a==="junction")switch(gt(e)){case 1:return 7;case 2:return 11;case 4:return 14;case 8:return 13}return e===5||e===6||e===9||e===10?e:e===4||e===8?12:3}function wl(a,e,t){let i=we(a),n=xl(e,t),r=(n&1)!==0,o=(n&2)!==0,s=(n&4)!==0,c=(n&8)!==0,l=(f,g,y=0)=>{let x=16-Math.floor(f/2)+y;i.rect(x,x,f,f,g),r&&i.rect(x,0,f,x+f,g),o&&i.rect(x,x,f,32-x,g),c&&i.rect(0,x,x+f,f,g),s&&i.rect(x,x,32-x,f,g)};l(9,"#22272f"),l(7,"#505863"),l(5,"#6f7885"),l(2,"#929cab",-1);let d=f=>{i.rect(11,f,10,3,"#252a33"),i.rect(12,f+1,8,1,"#9a7254"),i.px(12,f+1,"#c49c7c"),i.px(19,f+1,"#634834")},p=f=>{i.rect(f,11,3,10,"#252a33"),i.rect(f+1,12,1,8,"#9a7254"),i.px(f+1,12,"#c49c7c"),i.px(f+1,19,"#634834")};r&&d(3),o&&d(26),c&&p(3),s&&p(26),e==="trunk"&&(i.rect(10,10,12,12,"#22272f"),i.rect(11,11,10,10,"#8a664b"),i.rect(13,13,6,6,"#363e4a"),i.px(12,12,"#c49c7c"),i.px(19,12,"#c49c7c"),i.px(12,19,"#c49c7c"),i.px(19,19,"#c49c7c"))}function kl(a,e,t){let i=we(a),n=gt(t),r="#7e8c9c",o="#9aa8ba",s="#566270";e==="human_command"?(r="#2c5aa0",o="#4478c9",s="#1c3b6b"):e==="human_medical"?(r="#d8e4ed",o="#f0f7fc",s="#a8b8c7"):e==="human_eng"?(r="#d49b28",o="#f0bc4d",s="#8f6514"):e==="human_sec"&&(r="#b33036",o="#d94c52",s="#751b1f");let c="#f0c4a0",l="#d4a17d",d="#4a3222",p="#694934",f="#181d26";i.rect(10,27,12,3,"rgba(8, 12, 20, 0.42)"),i.rect(11,3,10,9,f),i.rect(12,4,8,7,c),i.hline(12,10,8,l),n===2?(i.rect(12,4,8,3,d),i.hline(13,4,5,p),i.px(12,7,d),i.px(19,7,d),i.px(14,8,"#1b2430"),i.px(17,8,"#1b2430")):n===1?(i.rect(12,4,8,6,d),i.hline(13,4,6,p)):n===4?(i.rect(12,4,8,3,d),i.rect(12,6,3,4,d),i.px(18,8,"#1b2430")):(i.rect(12,4,8,3,d),i.rect(17,6,3,4,d),i.px(13,8,"#1b2430")),i.rect(10,11,12,10,f),i.rect(11,12,10,8,r),i.hline(11,12,10,o),i.vline(11,12,8,o),i.vline(20,12,8,s),i.rect(14,12,4,2,"#dbe6f2"),n===2&&i.rect(17,14,2,2,"#ffd24a"),i.rect(8,12,3,8,f),i.rect(9,13,1,5,r),i.px(9,18,c),i.rect(21,12,3,8,f),i.rect(22,13,1,5,s),i.px(22,18,c),i.rect(11,19,10,2,"#2c333f"),i.rect(15,19,2,2,"#e0b84c"),i.rect(11,21,10,5,f),i.rect(12,21,3,4,r),i.rect(17,21,3,4,s),i.vline(15,21,5,f),i.vline(16,21,5,f),i.rect(11,25,5,4,f),i.rect(12,26,3,2,"#2f3745"),i.px(12,26,"#546072"),i.rect(16,25,5,4,f),i.rect(17,26,3,2,"#2f3745"),i.px(17,26,"#546072")}function Sl(a,e,t){let i=we(a,gt(t));if(e==="decal_hazard"){for(let r=1;r<=5;r++)for(let o=0;o<32;o++){let s=o+r>>2&1;i.px(o,r,s===0?"rgba(230, 179, 46, 0.90)":"rgba(28, 32, 40, 0.85)")}i.hline(0,6,32,"rgba(20, 24, 30, 0.72)");return}let n="rgba(230, 179, 46, 0.85)";e==="decal_blue"?n="rgba(64, 140, 232, 0.85)":e==="decal_teal"?n="rgba(44, 178, 176, 0.85)":e==="decal_red"&&(n="rgba(218, 66, 74, 0.85)"),i.rect(0,1,32,4,n),i.hline(0,5,32,"rgba(20, 26, 36, 0.45)")}function Ml(a,e){let t=we(a),i=e==="landmark_start",n=i?"#3df288":e==="spawner"?"#c078ff":"#4cc9f0";t.rect(4,4,24,24,"rgba(14, 24, 40, 0.74)"),t.box(4,4,24,24,n),t.rect(2,2,4,1,n),t.rect(2,2,1,4,n),t.rect(26,2,4,1,n),t.rect(29,2,1,4,n),t.rect(2,29,4,1,n),t.rect(2,26,1,4,n),t.rect(26,29,4,1,n),t.rect(29,26,1,4,n),i?(t.hline(12,10,8,"#e6fff0"),t.rect(11,11,2,4,"#e6fff0"),t.hline(12,15,8,"#e6fff0"),t.rect(19,16,2,4,"#e6fff0"),t.hline(12,20,8,"#e6fff0")):(t.hline(9,16,4,n),t.hline(19,16,4,n),t.vline(16,9,4,n),t.vline(16,19,4,n),t.rect(14,14,4,4,"#eef6ff"))}function be(a){if(typeof document>"u"||typeof document.createElement!="function")return;let e=document.createElement("canvas");e.width=32,e.height=32;let t=null;try{t=e.getContext("2d")}catch{return}if(t)return t.imageSmoothingEnabled=!1,a(t),{source:e,sx:0,sy:0,sw:32,sh:32,width:32,height:32,u0:0,v0:0,u1:1,v1:1}}function Pl(a,e,t){if(a===ut){if(e==="space"||e.startsWith("space:"))return be(n=>Fo(n,e));if(e==="floor_iron")return be(Uo);if(e==="floor_dark")return be(Xo);if(e==="floor_white")return be(Yo);if(e==="floor_plating")return be(Go);if(e==="floor_hazard")return be(qo);if(e==="floor_engine")return be(Ko);if(e==="floor_catwalk")return be(n=>Da(n,!1));let i=/^(r?wall)-(\d+)$/.exec(e);if(i){let n=i[1]==="rwall",r=Number(i[2])&15;return be(o=>Jo(o,r,n))}return}if(a===Pe){if(e==="grille")return be(Ga);if(e==="lattice")return be(Qo);if(e==="catwalk")return be(n=>Da(n,!0));if(e==="window")return be(n=>Sr(n,!1,!1));if(e==="window_reinforced")return be(n=>Sr(n,!0,!1));if(e==="window_spawner")return be(n=>Sr(n,!0,!0));if(e==="firedoor")return be(n=>tl(n,t));if(e.startsWith("airlock"))return be(n=>el(n,e,t));if(e.startsWith("computer"))return be(n=>il(n,e,t));if(e==="chair"||e==="chair_office")return be(n=>nl(n,e==="chair_office",t));let i=/^table-(\d+)$/.exec(e);if(i){let n=Number(i[1])&15;return be(r=>rl(r,n))}return e==="light"?be(n=>al(n,t)):e==="apc"?be(n=>sl(n,t)):e==="airalarm"?be(n=>ol(n,t)):e==="firealarm"?be(n=>ll(n,t)):e==="crate"?be(dl):e.startsWith("closet")?be(n=>cl(n,e)):e==="vending"?be(ul):e==="bed"?be(pl):e==="smes"?be(hl):e==="power_terminal"?be(n=>fl(n,t)):e==="vent_pump"?be(n=>$a(n,!1)):e==="vent_scrubber"?be(n=>$a(n,!0)):e==="disposal_bin"?be(bl):e.startsWith("decal_")?be(n=>Sl(n,e,t)):e==="landmark"||e==="landmark_start"||e==="spawner"?be(n=>Ml(n,e)):void 0}if(a===si){if(e.startsWith("cable:")){let i=e.slice(6),n=i.lastIndexOf(":"),r=n>=0?i.slice(0,n):i,o=n>=0?i.slice(n+1):"#f2c94c";return be(s=>ml(s,r,o))}if(e.startsWith("pipe:")){let i=e.split(":"),n=i[1]||"general",r=i[2]||"smart",o=Number(i[3])||2;return be(s=>yl(s,n,r,o,t))}if(e.startsWith("disposal:")){let i=e.slice(9)||"segment";return be(n=>wl(n,i,t))}return}if(a===qi)return e.startsWith("human")?be(i=>kl(i,e,t)):void 0}function Tl(a,e){return a===ut?!1:a===qi?!0:a===si?!e.startsWith("cable:"):a===Pe?e.startsWith("airlock")||e==="firedoor"||e.startsWith("computer")||e==="chair"||e==="chair_office"||e==="light"||e==="apc"||e==="airalarm"||e==="firealarm"||e==="power_terminal"||e.startsWith("decal_"):!1}function qa(a){if(!It(a.icon))return;let e=Tl(a.icon,a.state)?a.dir:2,t=`${a.icon}\0${a.state}\0${e}`;if(Mi.has(t))return Mi.get(t)??void 0;let i=Pl(a.icon,a.state,e);if(i){if(Mi.size>=1024){let n=Mi.keys().next().value;n!==void 0&&Mi.delete(n)}Mi.set(t,i)}return i}var Cl=typeof document<"u"?document.currentScript?.services?.api:void 0,Pr=512,ns=48*1024*1024,Ll=8*1024*1024,_l=2048,Tr=2048,Ka=6,Ja=16384,Rn=1024,El=25,Al=32,Il={black:[0,0,0],white:[255,255,255],red:[255,0,0],green:[0,128,0],blue:[0,0,255],cyan:[0,255,255],aqua:[0,255,255],yellow:[255,255,0],orange:[255,165,0],purple:[128,0,128],pink:[255,192,203],gray:[128,128,128],grey:[128,128,128],silver:[192,192,192],gold:[255,215,0],teal:[0,128,128],lime:[0,255,0],maroon:[128,0,0],navy:[0,0,128],olive:[128,128,0],fuchsia:[255,0,255],magenta:[255,0,255],brown:[165,42,42],darkred:[139,0,0],darkgreen:[0,100,0],darkblue:[0,0,139],darkgray:[169,169,169],darkgrey:[169,169,169],lightgray:[211,211,211],lightgrey:[211,211,211],lightblue:[173,216,230],lightgreen:[144,238,144],indigo:[75,0,130],violet:[238,130,238],coral:[255,127,80],crimson:[220,20,60],turquoise:[64,224,208],tan:[210,180,140],beige:[245,245,220]},Qa={NORTH:1,SOUTH:2,EAST:4,WEST:8,NORTHEAST:5,SOUTHEAST:6,NORTHWEST:9,SOUTHWEST:10},rs=new Set(kr);function Rt(a){return a<0?0:a>1?1:a}function Ji(a){let e=a.trim();return!e||e==="null"?null:e.length>=2&&(e.startsWith('"')&&e.endsWith('"')||e.startsWith("'")&&e.endsWith("'"))?e.slice(1,-1).replace(/\\(["'\\])/g,"$1"):e}function En(a){if(!a)return"";let e=Ji(a)??"";return e=e.trim().replace(/\\/g,"/").replace(/^\.\//,"").replace(/^\/+/,""),!e||e.length>512||/[\0-\x1f\x7f:%?#]/.test(e)||e.split("/").some(i=>!i||i==="."||i==="..")?"":e}function Ut(a){let e=a.trim();if(!e||e==="null")return;let t=Number(e);return Number.isFinite(t)?t:void 0}function Rl(a){let e=a.trim();if(!e)return;let t=e.toUpperCase();if(t in Qa)return Qa[t];let i=Number(e);if(Number.isInteger(i)&&rs.has(i))return i}function Dl(a){let e=a.path||"";return a.kind==="area"||e.startsWith("/area")?1:a.kind==="turf"||e.startsWith("/turf")?2:a.kind==="mob"||e.startsWith("/mob")?4:/\/(effect\/decal|effect\/turf_decal)(\/|$)/i.test(e)?2.04:/\/(disposalpipe|disposal_pipe|disposal_pipes|disposals?\/pipe)/i.test(e)?2.35:/\/(atmospherics\/pipe|atmospherics\/components|pipe|pipes)(\/|$)/i.test(e)?2.4:/\/(cable|wire|wiring)(\/|$)/i.test(e)?2.44:/\/(effect\/mapping_helpers|effect\/spawner|effect\/abstract|effect\/landmark|effect\/trigger|effect\/light_emitter)(\/|$)/i.test(e)?10:3}function es(a,e){let t=e!==void 0&&Number.isFinite(e)?Rt(e/255):1;if(a==null)return[1,1,1,t];let i=Ji(String(a));if(!i)return[1,1,1,t];let n=i.trim().toLowerCase();if(!n||n==="null"||n==="none")return[1,1,1,t];if(n.startsWith("#")){let s=n.slice(1);if(s.length===3&&/^[0-9a-f]{3}$/.test(s)){let c=parseInt(s[0],16)/15,l=parseInt(s[1],16)/15,d=parseInt(s[2],16)/15;return[c,l,d,t]}if(s.length===4&&/^[0-9a-f]{4}$/.test(s)){let c=parseInt(s[0],16)/15,l=parseInt(s[1],16)/15,d=parseInt(s[2],16)/15,p=parseInt(s[3],16)/15;return[c,l,d,Rt(p*t)]}if(s.length===6&&/^[0-9a-f]{6}$/.test(s)){let c=parseInt(s.slice(0,2),16)/255,l=parseInt(s.slice(2,4),16)/255,d=parseInt(s.slice(4,6),16)/255;return[c,l,d,t]}if(s.length===8&&/^[0-9a-f]{8}$/.test(s)){let c=parseInt(s.slice(0,2),16)/255,l=parseInt(s.slice(2,4),16)/255,d=parseInt(s.slice(4,6),16)/255,p=parseInt(s.slice(6,8),16)/255;return[c,l,d,Rt(p*t)]}return[1,1,1,t]}let r=Il[n];if(r)return[r[0]/255,r[1]/255,r[2]/255,t];let o=/^rgba?\(\s*([+-]?\d+(?:\.\d+)?)\s*,\s*([+-]?\d+(?:\.\d+)?)\s*,\s*([+-]?\d+(?:\.\d+)?)(?:\s*,\s*([+-]?\d+(?:\.\d+)?))?\s*\)$/.exec(n);if(o){let s=Rt(Number(o[1])/255),c=Rt(Number(o[2])/255),l=Rt(Number(o[3])/255),d=1;if(o[4]!==void 0){let p=Number(o[4]);d=p>1?Rt(p/255):Rt(p)}return[s,c,l,Rt(d*t)]}return[1,1,1,t]}function Pi(a,e){if(!a||!e)return;let t=a.types;if(!t)return;let i=e.trim();if(!i)return;let n=t[i];if(n)return n;for(;;){let r=i.lastIndexOf("/");if(r<=0)break;i=i.slice(0,r);let o=t[i];if(o)return o}}function zl(a){return typeof ImageBitmap<"u"&&a instanceof ImageBitmap}function kt(a){if(zl(a))try{a.close()}catch{}else typeof HTMLImageElement<"u"&&a instanceof HTMLImageElement&&a.removeAttribute("src")}function Cr(a,e="image/png"){let t=a.includes(",")?a.slice(a.indexOf(",")+1):a,i=atob(t),n=new Uint8Array(i.length);for(let r=0;r<i.length;r++)n[r]=i.charCodeAt(r);return new Blob([n],{type:e})}async function An(a,e){if(e.throwIfAborted(),typeof createImageBitmap=="function"){let n=await createImageBitmap(a);return e.aborted&&(n.close(),e.throwIfAborted()),n}let t=URL.createObjectURL(a),i=new Image;try{return i.src=t,await i.decode(),e.throwIfAborted(),i}finally{URL.revokeObjectURL(t)}}function In(a){return typeof HTMLImageElement<"u"&&a instanceof HTMLImageElement?{w:a.naturalWidth||a.width,h:a.naturalHeight||a.height}:{w:a.width,h:a.height}}function Bl(a,e){if(a===1)return 0;if(a===4){let t=La.indexOf(e);return t>=0?t:e&2?0:e&1?1:e&4?2:e&8?3:0}if(a===8){let t=kr.indexOf(e);return t>=0?t:0}return 0}function ts(a){if(!a||!Array.isArray(a.states))return!1;let{width:e,height:t,cols:i,rows:n,sheet_width:r,sheet_height:o}=a;return!(![e,t,i,n,r,o].every(s=>Number.isSafeInteger(s)&&s>0)||e>Rn||t>Rn||r>Ja||o>Ja||r*o>ns||i*e>r||n*t>o)}function is(a){let e=new Map,t=[],i=new Set;for(let n of a){i.has(n.name)||(i.add(n.name),t.push(n.name));let r=e.get(n.name);(!r||r.movement&&!n.movement)&&e.set(n.name,n)}return{map:e,names:t}}var Dn=class{constructor(e,t){this._onInvalidate=e;this.apiClient=t??Cl}_onInvalidate;index;controller=new AbortController;apiClient;spritesCached=0;gagsCached=0;sheetPixels=0;gagsPixels=0;lastSheet;sheets=new Map;failedSheets=new Set;queuedSheets=new Set;viewportKey="";evictedSheets=new Set;evictedGags=new Set;sheetQueue=[];activeSheetLoads=0;bundleEndpointUnsupported=!1;gagsCache=new Map;gagsQueued=new Map;gagsInFlight=new Set;gagsFlushTimer;spriteResolveUnsupported=!1;watchers=new Set;evictionListeners=new Set;notifyScheduled=!1;setIndex(e){this.index=e,this.evictedSheets.clear(),this.evictedGags.clear(),this.scheduleNotify()}beginViewport(e){this.viewportKey!==e&&(this.viewportKey=e,this.evictedSheets.clear(),this.evictedGags.clear())}getIndex(){return this.index}resolveVisual(e){let t=Pi(this.index,e.path),i=En(t?.icon),n=t?.icon_state??"",r=t?.icon_state!==void 0&&t?.icon_state!==null,o=t?.dir&&rs.has(t.dir)?t.dir:2,s=t?.color,c=t?.alpha,l=t?.layer??Dl(e),d=t?.plane??0,p=t?.pixel_x??0,f=t?.pixel_y??0,g=t?.pixel_w??0,y=t?.pixel_z??0,x=t?.invisibility??0,M=t?.greyscale_config,m=t?.greyscale_colors;if(e.vars&&e.vars.length>0)for(let _ of e.vars){let k=_.key,C=_.value;switch(k){case"icon":i=En(C);break;case"icon_state":{n=Ji(C)??"",r=!0;break}case"dir":{let A=Rl(C);A!==void 0&&(o=A);break}case"color":s=C.trim()==="null"?null:C;break;case"alpha":{let A=Ut(C);A!==void 0&&(c=A);break}case"layer":{let A=Ut(C);A!==void 0&&(l=A);break}case"plane":{let A=Ut(C);A!==void 0&&(d=A);break}case"pixel_x":{let A=Ut(C);A!==void 0&&(p=A);break}case"pixel_y":{let A=Ut(C);A!==void 0&&(f=A);break}case"pixel_w":{let A=Ut(C);A!==void 0&&(g=A);break}case"pixel_z":{let A=Ut(C);A!==void 0&&(y=A);break}case"invisibility":{let A=Ut(C);A!==void 0&&(x=A);break}case"greyscale_config":M=Ji(C);break;case"greyscale_colors":m=Ji(C);break;default:break}}!r&&t?.base_icon_state&&(n=t.base_icon_state);let P=M&&M.trim()&&M.trim()!=="null"?M.trim():null,S=m&&m.trim()&&m.trim()!=="null"?m.trim():null,w=Ta(s),T=!!(i&&!It(i)&&this.failedSheets.has(i));if((!i||T)&&!P){let _=Ya(e);if(!_)return;_.plane=d,t?.layer!=null&&(_.layer=l),_.pixelX=p+g,_.pixelY=f+y,_.matrix=w;let k=es(s,c);return t?.color&&!e.vars?.some(C=>C.key==="color")?_.color=k:_.color[3]=k[3],_}return{icon:i,state:n,dir:o,color:es(s,c),matrix:w,layer:l,plane:d,pixelX:p+g,pixelY:f+y,invisibility:x,gagsConfig:P,gagsColors:S}}getSprite(e){if(this.controller.signal.aborted)return;if(It(e.icon))return qa(e);if(e.gagsConfig){let n=`${e.icon}\0${e.gagsConfig}\0${e.gagsColors??""}\0${e.state}\0${e.dir}`;if(this.gagsCache.has(n)){let r=this.gagsCache.get(n);if(r)return this.touchGagsLru(n,r),r}else this.enqueueGags({key:n,config:e.gagsConfig,colors:e.gagsColors??"",icon:e.icon,state:e.state,dir:e.dir})}let t=e.icon;if(!t)return;let i=this.sheets.get(t);if(!i){this.enqueueSheet(t);return}return i!==this.lastSheet&&(this.sheets.delete(t),this.sheets.set(t,i),this.lastSheet=i),this.extractSpriteFromSheet(i,e.state,e.dir)}hasSheetState(e,t){if(It(e))return Ha(e,t);let i=En(e);if(!i)return!1;let n=this.sheets.get(i);if(!n){this.enqueueSheet(i);return}return n.stateMap.has(t)}getTypeThumbnail(e,t=2){let r={kind:Pi(this.index,e)?.kind??(e.startsWith("/turf")?"turf":e.startsWith("/area")?"area":e.startsWith("/mob")?"mob":"obj"),path:e,vars:t!==2?[{key:"dir",value:String(t)}]:[]},o=this.resolveVisual(r);if(o)return this.getSprite(o)}getSheetStates(e){if(It(e))return Na(e);let t=En(e);if(!t)return;let i=this.sheets.get(t);if(!i){this.enqueueSheet(t);return}return i.stateNames}getStats(){return{sheetsLoaded:this.sheets.size,spritesCached:this.spritesCached,gagsCached:this.gagsCached,pending:this.activeSheetLoads+this.sheetQueue.length+this.gagsQueued.size+this.gagsInFlight.size}}watch(e){return this.watchers.add(e),()=>{this.watchers.delete(e)}}onEvict(e){return this.evictionListeners.add(e),()=>{this.evictionListeners.delete(e)}}dispose(){this.controller.abort(),this.gagsFlushTimer!==void 0&&(clearTimeout(this.gagsFlushTimer),this.gagsFlushTimer=void 0),this.sheetQueue.length=0,this.queuedSheets.clear(),this.evictedSheets.clear(),this.evictedGags.clear(),this.failedSheets.clear(),this.gagsQueued.clear(),this.gagsInFlight.clear();for(let e of this.sheets.values())this.notifyEvict(e.image),kt(e.image);this.sheets.clear(),this.lastSheet=void 0,this.sheetPixels=this.gagsPixels=this.spritesCached=this.gagsCached=0;for(let e of this.gagsCache.values())e&&(this.notifyEvict(e.source),kt(e.source));this.gagsCache.clear(),this.watchers.clear(),this.evictionListeners.clear()}notifyEvict(e){for(let t of this.evictionListeners)try{t(e)}catch{}}scheduleNotify(){this.notifyScheduled||this.controller.signal.aborted||(this.notifyScheduled=!0,queueMicrotask(()=>{if(this.notifyScheduled=!1,!this.controller.signal.aborted){this._onInvalidate();for(let e of this.watchers)try{e()}catch{}}}))}extractSpriteFromSheet(e,t,i){let n=`${t}\0${i}`;if(e.sprites.has(n))return e.sprites.get(n)??void 0;e.sprites.size>=_l&&(e.sprites.delete(e.sprites.keys().next().value),this.spritesCached--),this.spritesCached++;let r=e.stateMap.get(t);if(!r&&t&&(r=e.stateMap.get(`${t}-0`)),!r&&t){let y=t.toLowerCase();for(let[x,M]of e.stateMap)if(x.toLowerCase()===y){r=M;break}}if(!r&&t===""&&e.meta.states.length===1&&(r=e.meta.states[0]),!r||r.frames<1){e.sprites.set(n,null);return}let o=r.dirs===8||r.dirs===4?r.dirs:1,s=Bl(o,i),c=_a(r.first_slot,o,s,0),l=e.meta.cols*e.meta.rows;if(!Number.isSafeInteger(c)||c<0||c>=l){e.sprites.set(n,null);return}let d=Ea(c,e.meta.cols,e.meta.width,e.meta.height),p=e.meta.sheet_width,f=e.meta.sheet_height,g={source:e.image,sx:d.x,sy:d.y,sw:d.width,sh:d.height,width:e.meta.width,height:e.meta.height,u0:d.x/p,v0:d.y/f,u1:(d.x+d.width)/p,v1:(d.y+d.height)/f};return e.sprites.set(n,g),g}enqueueSheet(e){this.controller.signal.aborted||this.sheets.has(e)||this.failedSheets.has(e)||this.queuedSheets.has(e)||this.queuedSheets.size>=Pr||this.evictedSheets.size>=Pr||this.evictedSheets.has(e)||(this.queuedSheets.add(e),this.activeSheetLoads<Ka?this.loadSheet(e):this.sheetQueue.push(e))}async loadSheet(e){this.activeSheetLoads++;let{signal:t}=this.controller;try{let i=await this.fetchSheetMetaAndImage(e,t);if(t.throwIfAborted(),!i){this.failedSheets.add(e),this.scheduleNotify();return}this.insertSheetLru(i),this.scheduleNotify()}catch{t.aborted||(this.failedSheets.add(e),this.scheduleNotify())}finally{if(this.queuedSheets.delete(e),this.activeSheetLoads--,!t.aborted&&this.sheetQueue.length>0&&this.activeSheetLoads<Ka){let i=this.sheetQueue.shift();this.loadSheet(i)}}}insertSheetLru(e){this.lastSheet=e;let t=e.meta.sheet_width*e.meta.sheet_height,i=this.sheets.get(e.path);for(i&&(this.sheets.delete(e.path),this.spritesCached-=i.sprites.size,this.sheetPixels-=i.meta.sheet_width*i.meta.sheet_height,this.notifyEvict(i.image),kt(i.image));this.sheets.size>=Pr||this.sheetPixels+t>ns;){let n=this.sheets.keys().next().value;if(n===void 0)break;let r=this.sheets.get(n);this.sheets.delete(n),this.evictedSheets.add(n),r&&(this.spritesCached-=r.sprites.size,this.sheetPixels-=r.meta.sheet_width*r.meta.sheet_height,this.notifyEvict(r.image),kt(r.image))}this.sheetPixels+=t,this.sheets.set(e.path,e)}async fetchSheetMetaAndImage(e,t){if(!this.bundleEndpointUnsupported)try{let l=await this.apiRequest("atelier/dmi/bundle",{query:{path:e},signal:t});t.throwIfAborted();let d=l.meta??(l.states?{path:l.path??e,width:l.width??32,height:l.height??32,sheet_width:l.sheet_width??32,sheet_height:l.sheet_height??32,cols:l.cols??1,rows:l.rows??1,states:l.states}:void 0),p=l.png_base64??l.image_base64??l.data_url;if(ts(d)&&typeof p=="string"&&p.length>0){let f=Cr(p,"image/png"),g=await An(f,t),y=In(g);if(y.w===d.sheet_width&&y.h===d.sheet_height){let{map:x,names:M}=is(d.states);return{path:e,meta:d,image:g,stateMap:x,stateNames:M,sprites:new Map}}kt(g)}}catch(l){if(t.aborted)throw l;let d=l?.status;(d===404||d===405||d===501)&&(this.bundleEndpointUnsupported=!0)}let[i,n]=await Promise.all([this.apiRequest("atelier/dmi/meta",{query:{path:e},signal:t,wrap:"meta"}),this.fetchImageBlob(e,t)]);if(t.throwIfAborted(),!ts(i))return;let r=await An(n,t),o=In(r);if(o.w!==i.sheet_width||o.h!==i.sheet_height){kt(r);return}let{map:s,names:c}=is(i.states);return{path:e,meta:i,image:r,stateMap:s,stateNames:c,sprites:new Map}}async apiRequest(e,t={}){if(this.apiClient)return this.apiClient.request(e,t);let i=new URLSearchParams;if(t.query)for(let[l,d]of Object.entries(t.query))d!==void 0&&i.set(l,String(d));let n=e.startsWith("/api/v1/")?e:`/api/v1/${e.replace(/^\/+/,"")}`,r=i.toString()?`${n}?${i.toString()}`:n,o=await fetch(r,{method:t.method??"GET",signal:t.signal,cache:"no-store",credentials:"same-origin",headers:{Accept:"application/json",...t.body?{"Content-Type":"application/json"}:{}},body:t.body?JSON.stringify(t.body):void 0});if(!o.ok){let l=new Error(`HTTP ${o.status}`);throw l.status=o.status,l}let s=await o.json(),c=s?.data??s;return t.wrap&&c&&typeof c=="object"&&t.wrap in c?c[t.wrap]:c}async fetchImageBlob(e,t){let i=this.apiClient?.token??"",n=this.apiClient?.bridgeToken??"",r=await fetch("/api/v1/atelier/dmi/image?path="+encodeURIComponent(e),{signal:t,cache:"no-store",redirect:"error",credentials:"same-origin",headers:{Accept:"image/png",...i?{Authorization:"Bearer "+i}:{},...n?{"X-DMRun-Token":n}:{}}});if(t.throwIfAborted(),r.status===401&&this.apiClient?.onUnauthorized(),!r.ok){let s=new Error(`HTTP ${r.status}`);throw s.status=r.status,s}let o=r.headers.get("content-type")??"";if(o&&!o.startsWith("image/png"))throw new Error("unexpected content-type for dmi/image");return r.blob()}touchGagsLru(e,t){this.gagsCache.delete(e),this.gagsCache.set(e,t)}insertGagsLru(e,t){if(this.controller.signal.aborted){t&&kt(t.source);return}t&&(t.sw>Rn||t.sh>Rn)&&(kt(t.source),t=null);let i=t?t.sw*t.sh:0,n=this.gagsCache.get(e);for(n&&(this.gagsCache.delete(e),this.gagsCached--,this.gagsPixels-=n.sw*n.sh,this.notifyEvict(n.source),kt(n.source));this.gagsCache.size>=Tr||this.gagsPixels+i>Ll;){let r=this.gagsCache.keys().next().value;if(r===void 0)break;let o=this.gagsCache.get(r);this.gagsCache.delete(r),this.evictedGags.add(r),o&&(this.gagsCached--,this.gagsPixels-=o.sw*o.sh,this.notifyEvict(o.source),kt(o.source))}t&&this.gagsCached++,this.gagsPixels+=i,this.gagsCache.set(e,t)}enqueueGags(e){this.controller.signal.aborted||this.spriteResolveUnsupported||this.gagsCache.has(e.key)||this.gagsQueued.has(e.key)||this.gagsInFlight.has(e.key)||this.gagsQueued.size>=Tr||this.evictedGags.size>=Tr||this.evictedGags.has(e.key)||(this.gagsQueued.set(e.key,e),this.scheduleGags())}scheduleGags(){!this.controller.signal.aborted&&this.gagsQueued.size&&!this.gagsInFlight.size&&this.gagsFlushTimer===void 0&&(this.gagsFlushTimer=setTimeout(()=>{this.gagsFlushTimer=void 0,this.flushGagsQueue()},El))}async flushGagsQueue(){if(this.controller.signal.aborted||this.gagsQueued.size===0)return;let e=[];for(let[i,n]of this.gagsQueued)if(e.push(n),this.gagsQueued.delete(i),this.gagsInFlight.add(i),e.length>=Al)break;let{signal:t}=this.controller;try{let i=await this.apiRequest("atelier/sprite/resolve",{method:"POST",body:{items:e.map(s=>({id:s.key,greyscale_config:s.config,greyscale_colors:s.colors||void 0,icon:s.icon||void 0,icon_state:s.state,dir:s.dir}))},signal:t});t.throwIfAborted();let n=Array.isArray(i)?i:i.results??i.items??i.sprites??[],r=new Map;for(let s=0;s<n.length;s++){let c=n[s],l=c.id??c.key??e[s]?.key;l&&r.set(l,c)}let o=!1;await Promise.all(e.map(async s=>{let c=r.get(s.key),l=c?.png_base64??c?.image_base64??c?.data_url;if(!l){this.insertGagsLru(s.key,null);return}try{let d=Cr(l,"image/png"),p=await An(d,t),f=In(p),g=c?.width||f.w,y=c?.height||f.h,x={source:p,sx:0,sy:0,sw:f.w,sh:f.h,width:g,height:y,u0:0,v0:0,u1:1,v1:1};this.insertGagsLru(s.key,x),o=!0}catch{this.insertGagsLru(s.key,null)}})),o&&this.scheduleNotify()}catch(i){if(!t.aborted){let n=i?.status;if(n===404||n===405||n===501){this.spriteResolveUnsupported=!0,this.gagsQueued.clear();let r=!1;for(let o of e){if(t.aborted)break;if(!o.config.toLowerCase().endsWith(".json")){this.insertGagsLru(o.key,null);continue}try{let s=o.colors.match(/#[0-9a-fA-F]{3,8}/g)??[],c=await this.apiRequest("atelier/gags/render",{method:"POST",body:{config_path:o.config,icon_state:o.state||void 0,icon_path:o.icon||void 0,colors:s,dir:o.dir,frame:0},signal:t});if(c?.png_base64){let l=Cr(c.png_base64,"image/png"),d=await An(l,t),p=In(d);this.insertGagsLru(o.key,{source:d,sx:0,sy:0,sw:p.w,sh:p.h,width:c.width||p.w,height:c.height||p.h,u0:0,v0:0,u1:1,v1:1}),r=!0;continue}}catch{}this.insertGagsLru(o.key,null)}r&&this.scheduleNotify()}else for(let r of e)this.insertGagsLru(r.key,null)}}finally{for(let i of e)this.gagsInFlight.delete(i.key);this.scheduleGags()}}};var as=["area","turf","cables","pipes","disposals","decals","objects","mobs","helpers"],$l=/\/(effect\/mapping_helpers|effect\/spawner|effect\/abstract|effect\/landmark|effect\/trigger|effect\/light_emitter)(\/|$)/i,Vl=/\/(effect\/decal|effect\/turf_decal)(\/|$)/i,Ol=/\/(cable|wire|wiring)(\/|$)/i,jl=/\/(disposalpipe|disposal_pipe|disposal_pipes|disposals?\/pipe)/i,Hl=/\/(atmospherics\/pipe|atmospherics\/components|pipe|pipes)(\/|$)/i,Nl=/(?:\/layer_?|[_-]l)([1-5])(?=\/|$)/i;function oi(a={}){return{area:!0,turf:!0,cables:!0,pipes:!0,disposals:!0,decals:!0,objects:!0,mobs:!0,helpers:!1,...a}}function li(a={}){return{area:!1,turf:!1,cables:!1,pipes:!1,disposals:!1,decals:!1,objects:!1,mobs:!1,helpers:!1,...a}}function ci(){return{1:!0,2:!0,3:!0,4:!0,5:!0}}function ss(){return{visible:oi(),locked:li(),pipeLayers:ci(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]}}var Zl={all:{visible:oi({helpers:!0}),locked:li(),pipeLayers:ci(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]},structure:{visible:oi({area:!1,turf:!0,cables:!1,pipes:!1,disposals:!1,decals:!1,objects:!0,mobs:!1,helpers:!1}),locked:li(),pipeLayers:ci(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]},atmos:{visible:oi({area:!1,turf:!0,cables:!1,pipes:!0,disposals:!0,decals:!1,objects:!1,mobs:!1,helpers:!1}),locked:li(),pipeLayers:ci(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]},power:{visible:oi({area:!1,turf:!0,cables:!0,pipes:!1,disposals:!1,decals:!1,objects:!1,mobs:!1,helpers:!1}),locked:li(),pipeLayers:ci(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]},areas:{visible:oi({area:!0,turf:!0,cables:!1,pipes:!1,disposals:!1,decals:!1,objects:!1,mobs:!1,helpers:!1}),locked:li(),pipeLayers:ci(),areaTint:!0,areaLabels:!0,includePaths:[],excludePaths:[]},playview:{visible:oi({area:!1,turf:!0,cables:!0,pipes:!0,disposals:!0,decals:!0,objects:!0,mobs:!0,helpers:!1}),locked:li(),pipeLayers:ci(),areaTint:!1,areaLabels:!1,includePaths:[],excludePaths:[]}};function Wl(a){return{visible:{...a.visible},locked:{...a.locked},pipeLayers:{...a.pipeLayers},areaTint:a.areaTint,areaLabels:a.areaLabels,includePaths:[...a.includePaths],excludePaths:[...a.excludePaths]}}function os(a,e){let t=Wl(Zl[a]);return e&&(t.locked={...e.locked}),t}function ls(a,e){if(a.vars?.length)for(let t=a.vars.length-1;t>=0;t--){let i=a.vars[t];if(i.key===e){let n=Number(i.value.trim());return Number.isFinite(n)?n:void 0}}}function Dt(a,e){let t=a.path||"";return a.kind==="area"||t==="/area"||t.startsWith("/area/")?"area":a.kind==="turf"||t==="/turf"||t.startsWith("/turf/")?"turf":a.kind==="mob"||t==="/mob"||t.startsWith("/mob/")?"mobs":$l.test(t)?"helpers":Vl.test(t)?"decals":Ol.test(t)?"cables":jl.test(t)?"disposals":Hl.test(t)?"pipes":(ls(a,"invisibility")??e?.invisibility??0)>=100?"helpers":"objects"}function Qi(a,e){let t=ls(a,"piping_layer");if(t!==void 0&&Number.isInteger(t)&&t>=1&&t<=5)return t;let i=e?.piping_layer;if(typeof i=="number"&&Number.isInteger(i)&&i>=1&&i<=5)return i;let n=Nl.exec(a.path||"");if(n){let r=Number(n[1]);if(r>=1&&r<=5)return r}}function zt(a,e,t){let i=Dt(a,t);if(!e.visible[i])return!1;if(i==="pipes"){let o=Qi(a,t);if(o!==void 0&&o>=1&&o<=5&&e.pipeLayers[o]===!1)return!1}let n=e.includePaths&&e.includePaths.length>0,r=e.excludePaths&&e.excludePaths.length>0;if(n||r){let o=(a.path||"").toLowerCase();if(n){let s=!1,c=!1;for(let l of e.includePaths){let d=l.trim().toLowerCase();if(d&&(s=!0,o.includes(d))){c=!0;break}}if(s&&!c)return!1}if(r)for(let s of e.excludePaths){let c=s.trim().toLowerCase();if(c&&o.includes(c))return!1}}return!0}function Xt(a,e,t){let i=Dt(a,t);return!!e.locked[i]}function cs(a){let e=2166136261;for(let t=0;t<a.length;t++)e=Math.imul(e^a.charCodeAt(t),16777619);return(e>>>0)%360}function en(a,e=.35){return`hsla(${cs(a)}, 78%, 55%, ${e})`}function Ti(a,e=.35){let t=cs(a)/60,i=.78,n=.55,r=(1-Math.abs(2*n-1))*i,o=r*(1-Math.abs(t%2-1)),s=n-r/2,c=0,l=0,d=0;return t<1?(c=r,l=o):t<2?(c=o,l=r):t<3?(l=r,d=o):t<4?(l=o,d=r):t<5?(c=o,d=r):(c=r,d=o),[c+s,l+s,d+s,e]}function zn(a,e=""){let t=e.toLowerCase();switch(a){case"turf":return t.includes("space")||t.includes("openspace")||t.includes("open_space")?[.05,.08,.14,.35]:t.includes("wall")?[.36,.42,.52,1]:t.includes("plating")?[.28,.32,.38,1]:t.includes("floor")||t.includes("carpet")?[.46,.5,.56,1]:t.includes("lava")?[.85,.32,.12,1]:t.includes("water")||t.includes("chasm")?[.14,.3,.52,1]:[.3,.35,.42,1];case"cables":return[.98,.75,.25,.85];case"pipes":return[.25,.82,.96,.85];case"disposals":return[.68,.52,.38,.85];case"decals":return[.55,.62,.7,.45];case"mobs":return[.42,.92,.58,.92];case"helpers":return[.86,.45,.96,.68];case"area":return Ti(e,.28);default:return t.includes("window")||t.includes("grille")?[.42,.76,.94,.78]:t.includes("door")||t.includes("airlock")?[.74,.66,.44,.92]:t.includes("table")||t.includes("rack")||t.includes("chair")?[.56,.64,.72,.88]:t.includes("machinery")||t.includes("computer")?[.34,.68,.88,.9]:[.64,.7,.78,.82]}}function Fl(a){return a==="/area"||a.startsWith("/area/")?"area":a==="/turf"||a.startsWith("/turf/")?"turf":a==="/obj"||a.startsWith("/obj/")?"obj":a==="/mob"||a.startsWith("/mob/")?"mob":"unknown"}var Ul=9,Ar=10,Xl=13,Yl=32,di=34,Gl=39,Lr=40,_r=41,tn=42,ds=44,Yt=47,ql=59,us=61,Kl=92,nn=123,Er=125;function ps(a){return a===Yl||a===Ul||a===Ar||a===Xl||a===12||a===11}function Bt(a,e){let t=a.length;for(;e<t;){let i=a.charCodeAt(e);if(ps(i)){e++;continue}if(i===Yt&&e+1<t){let n=a.charCodeAt(e+1);if(n===Yt){for(e+=2;e<t&&a.charCodeAt(e)!==Ar;)e++;continue}if(n===tn){for(e+=2;e+1<t&&!(a.charCodeAt(e)===tn&&a.charCodeAt(e+1)===Yt);)e++;e=Math.min(t,e+2);continue}}break}return e}function hs(a,e,t){let i=a.length,n=e+1;for(;n<i;){let r=a.charCodeAt(n);if(r===Kl){n+=2;continue}if(r===t)return n+1;n++}return i}function Jl(a,e){let t=a.length,i=[],n=e,r=n,o=0,s=0;for(;n<t;){let l=a.charCodeAt(n);if(l===nn&&n+1<t&&a.charCodeAt(n+1)===di){for(n+=2;n+1<t&&!(a.charCodeAt(n)===di&&a.charCodeAt(n+1)===Er);)n++;n=Math.min(t,n+2);continue}if(l===di||l===Gl){n=hs(a,n,l);continue}if(l===Yt&&n+1<t){let d=a.charCodeAt(n+1);if(d===Yt){for(n+=2;n<t&&a.charCodeAt(n)!==Ar;)n++;continue}if(d===tn){for(n+=2;n+1<t&&!(a.charCodeAt(n)===tn&&a.charCodeAt(n+1)===Yt);)n++;n=Math.min(t,n+2);continue}}if(l===Lr){o++,n++;continue}if(l===_r){o>0&&o--,n++;continue}if(l===nn){s++,n++;continue}if(l===Er){if(s===0&&o===0){i.push(a.slice(r,n)),n++;break}s>0&&s--,n++;continue}if(l===ql&&o===0&&s===0){i.push(a.slice(r,n)),n++,r=n;continue}n++}let c=[];for(let l of i){let d=l.trim();if(!d)continue;let p=d.indexOf("=");if(p<0)continue;let f=d.slice(0,p).trim(),g=d.slice(p+1).trim();f&&c.push({key:f,value:g})}return{vars:c,end:n}}function Ql(a,e){let t=a.length,i=[],n=e;for(;n<t;){for(n=Bt(a,n);n<t&&a.charCodeAt(n)===ds;)n++,n=Bt(a,n);if(n>=t)break;if(a.charCodeAt(n)===_r){n++;break}let r=n;for(;n<t;){let c=a.charCodeAt(n);if(ps(c)||c===nn||c===ds||c===_r)break;if(c===Yt&&n+1<t){let l=a.charCodeAt(n+1);if(l===Yt||l===tn)break}n++}let o=a.slice(r,n).trim(),s=[];if(n=Bt(a,n),n<t&&a.charCodeAt(n)===nn){let c=Jl(a,n+1);s=c.vars,n=c.end}o?i.push({kind:Fl(o),path:o,vars:s}):n===r&&n++}return{stack:i,end:n}}function ec(a){let e=a.length,t=a.charCodeAt(0)===65279?1:0,i=new Map,n=[],r=new Set,o=0,s=!1;for(;t<e&&(t=Bt(a,t),!(t>=e));){let l=a.charCodeAt(t);if(l===di){let d=hs(a,t,di),p=a.slice(t+1,Math.max(t+1,d-1));if(p.length>0&&o===0&&(o=p.length),t=Bt(a,d),t<e&&a.charCodeAt(t)===us&&(t=Bt(a,t+1)),t<e&&a.charCodeAt(t)===Lr){let f=t,g=Ql(a,t+1);t=g.end,!s&&a.slice(f,t).includes(`
`)&&(s=!0),p.length>0&&i.set(p,g.stack)}continue}if(l===Lr){let d=t+1,p=a.indexOf(")",d);if(p<0)break;let f=a.slice(d,p).split(","),g=Number.parseInt(f[0]?.trim()??"",10),y=Number.parseInt(f[1]?.trim()??"",10),x=Number.parseInt(f[2]?.trim()??"",10);if(t=Bt(a,p+1),t<e&&a.charCodeAt(t)===us&&(t=Bt(a,t+1)),t<e&&a.charCodeAt(t)===nn&&(t=Bt(a,t+1)),t>=e||a.charCodeAt(t)!==di){t++;continue}let M=t+1,m=M;for(;m<e&&!(a.charCodeAt(m)===di&&(m+1>=e||a.charCodeAt(m+1)===Er));)m++;let P=a.slice(M,m);if(t=Math.min(e,m+2),Number.isFinite(g)&&Number.isFinite(y)&&Number.isFinite(x)&&g>=1&&y>=1&&x>=1){let S=[];for(let w of P.split(/\r?\n/)){let T=w.trim();T.length>0&&S.push(T)}S.length>0&&(n.push({x0:g,y0:y,z0:x,rows:S}),r.add(x))}continue}t++}if(i.size===0||n.length===0||o===0)throw new Error("Invalid or empty .dmm file");let c=Array.from(r).sort((l,d)=>l-d);return{dict:i,blocks:n,zLevels:c,keyLen:o,tgm:s}}var rn=4096*4096;function Ci(a,e,t){if(![a,e,t].every(i=>Number.isSafeInteger(i)&&i>0)||a>4096||e>4096||a*e*t>rn)throw new Error(`DMM dimensions ${a}x${e}x${t} exceed browser limit`)}function tc(a,e,t,i=rn){let{dict:n,blocks:r,zLevels:o,keyLen:s,tgm:c}=a,l=1,d=1;for(let g of r)if(g.z0===t){d=Math.max(d,g.y0+g.rows.length-1);for(let y of g.rows){let x=Math.floor(y.length/s);x>0&&(l=Math.max(l,g.x0+x-1))}}if(Ci(l,d,1),l*d>i)throw new Error("DMM exceeds browser tile budget");let p=new Array(l*d).fill(null),f=Object.create(null);for(let g of r){if(g.z0!==t)continue;let y=g.rows.length;for(let x=0;x<y;x++){let M=g.rows[x],m=g.y0+(y-1-x);if(m<1||m>d)continue;let P=Math.floor(M.length/s),S=(m-1)*l;for(let w=0;w<P;w++){let T=g.x0+w;if(T<1||T>l)continue;let _=M.slice(w*s,(w+1)*s),k=n.get(_);k&&(p[S+(T-1)]=_,_ in f||(f[_]=k))}}}return{path:e,sha256:"",tgm:c,width:l,height:d,z:t,z_levels:o,x:1,y:1,keys:p,dictionary:f}}function Bn(a,e,t=rn){let i=ec(a),n=new Map;for(let r of i.blocks){let o=n.get(r.z0);o?o.push(r):n.set(r.z0,[r])}return i.zLevels.map(r=>{let o=tc({...i,blocks:n.get(r)},e,r,t);return t-=o.keys.length,o})}var ic=200,nc={1:4,4:2,2:8,8:1,5:6,6:10,10:9,9:5};var rc={1:1,2:2,4:8,8:4,5:9,9:5,6:10,10:6},ac={1:2,2:1,4:4,8:8,5:6,6:5,9:10,10:9};function Ke(a){return a==="/area"||a.startsWith("/area/")?"area":a==="/turf"||a.startsWith("/turf/")?"turf":a==="/obj"||a.startsWith("/obj/")?"obj":a==="/mob"||a.startsWith("/mob/")?"mob":"unknown"}function D(a,e=[]){return{kind:Ke(a),path:a,vars:e.map(t=>({key:t.key,value:t.value}))}}function ue(a){return{kind:a.kind||Ke(a.path),path:a.path,vars:a.vars.length?a.vars.map(e=>({key:e.key,value:e.value})):[]}}function ot(a){return a===null?null:a.map(ue)}function Vn(a,e){for(let t=0;t<a.vars.length;t++)if(a.vars[t].key===e)return a.vars[t].value}function tt(a,e,t){let i=ue(a),n=i.vars.findIndex(r=>r.key===e);return t===null?n>=0&&i.vars.splice(n,1):n>=0?i.vars[n].value=t:i.vars.push({key:e,value:t}),i}function qe(a,e){let t=Vn(a,e);if(t===void 0)return;let i=t.trim();if(!/^-?\d+(?:\.\d+)?$/.test(i))return;let n=Number(i);return Number.isFinite(n)?n:void 0}function $n(a){let e=Object.is(a,-0)?0:a;return Number.isInteger(e),String(e)}function $t(a,e){return a?.types[e]}function Rr(a,e,t,i){let n=ue(a),r=qe(n,"dir");if(r!==void 0&&e[r]!==void 0)n=tt(n,"dir",String(e[r]));else if(r===void 0&&i&&(n.kind==="obj"||n.kind==="mob")){let d=$t(i,n.path)?.dir;if(d!==void 0&&e[d]!==void 0){let p=e[d];p!==d&&(n=tt(n,"dir",String(p)))}}let o=qe(n,"pixel_x"),s=qe(n,"pixel_y");if(o!==void 0||s!==void 0){let[d,p]=t(o??0,s??0);n=tt(n,"pixel_x",d===0?null:$n(d)),n=tt(n,"pixel_y",p===0?null:$n(p))}let c=qe(n,"pixel_w"),l=qe(n,"pixel_z");if(c!==void 0||l!==void 0){let[d,p]=t(c??0,l??0);n=tt(n,"pixel_w",d===0?null:$n(d)),n=tt(n,"pixel_z",p===0?null:$n(p))}return n}function Dr(a,e){return Rr(a,nc,(t,i)=>[i,-t],e)}function On(a,e){return Rr(a,rc,(t,i)=>[-t,i],e)}function jn(a,e){return Rr(a,ac,(t,i)=>[t,-i],e)}function gs(a,e){let t=a.height,i=a.width,n=new Array(t*i).fill(null);for(let r=0;r<a.height;r++)for(let o=0;o<a.width;o++){let s=a.tiles[r*a.width+o],c=r,l=a.width-1-o;n[l*t+c]=s?s.map(d=>Dr(d,e)):null}return{width:t,height:i,tiles:n,label:a.label}}function vs(a,e){let t=new Array(a.width*a.height).fill(null);for(let i=0;i<a.height;i++)for(let n=0;n<a.width;n++){let r=a.tiles[i*a.width+n],o=a.width-1-n;t[i*a.width+o]=r?r.map(s=>On(s,e)):null}return{width:a.width,height:a.height,tiles:t,label:a.label}}function ys(a,e){let t=new Array(a.width*a.height).fill(null);for(let i=0;i<a.height;i++)for(let n=0;n<a.width;n++){let r=a.tiles[i*a.width+n],o=a.height-1-i;t[o*a.width+n]=r?r.map(s=>jn(s,e)):null}return{width:a.width,height:a.height,tiles:t,label:a.label}}function ui(a){if(a===null)return"NULL";let e="";for(let t=0;t<a.length;t++){let i=a[t];if(t>0&&(e+=""),e+=i.kind+""+i.path,i.vars.length)for(let n=0;n<i.vars.length;n++)e+=""+i.vars[n].key+"="+i.vars[n].value}return e}function Ir(a,e){if(a===e)return!0;if(a===null||e===null||a.length!==e.length)return!1;for(let t=0;t<a.length;t++){let i=a[t],n=e[t];if(i.path!==n.path||i.kind!==n.kind||i.vars.length!==n.vars.length)return!1;for(let r=0;r<i.vars.length;r++)if(i.vars[r].key!==n.vars[r].key||i.vars[r].value!==n.vars[r].value)return!1}return!0}function fs(a,e){let t=a.path,i=$t(e,t),n=qe(a,"dir")??i?.dir??2;return a.kind==="turf"?"turf":a.kind==="area"?"area":/^\/obj\/structure\/cable(?:\/|$)/.test(t)?"cable":/^\/obj\/machinery\/atmospherics\/(?:pipe|components|unary|binary|trinary)(?:\/|$)/.test(t)?`pipe:${Qi(a,i)??qe(a,"piping_layer")??i?.piping_layer??2}`:/^\/obj\/structure\/disposalpipe(?:\/|$)/.test(t)?"disposalpipe":/^\/obj\/machinery\/door\/firedoor(?:\/|$)/.test(t)?"firedoor":/^\/obj\/machinery\/door(?:\/|$)/.test(t)?"door":/^\/obj\/(?:structure\/window|effect\/spawner\/structure\/window)(?:\/|$)/.test(t)?/fulltile|reinforced\/full|spawner\/structure\/window/.test(t)?"window:full":`window:${n}`:/^\/obj\/structure\/grille(?:\/|$)/.test(t)?"grille":/^\/obj\/structure\/lattice(?:\/|$)/.test(t)?"lattice":/^\/obj\/machinery\/light(?:\/|$)/.test(t)?`light:${n}`:/^\/obj\/machinery\/power\/apc(?:\/|$)/.test(t)?"apc":/^\/obj\/structure\/table(?:\/|$)/.test(t)?"table":/^\/obj\/structure\/chair(?:\/|$)/.test(t)?"chair":/^\/obj\/machinery\/computer(?:\/|$)/.test(t)?"computer":/^\/obj\/structure\/closet(?:\/|$)/.test(t)?"closet":/^\/obj\/effect\/turf_decal(?:\/|$)/.test(t)?`decal:${t}:${n}`:`exact:${t}:${n}`}function an(a,e,t,i){let n=[],r=a,o=e,s=Math.abs(t-a),c=Math.abs(i-e),l=a<t?1:-1,d=e<i?1:-1,p=s-c;for(;n.push({x:r,y:o}),!(r===t&&o===i);){let f=2*p;f>-c&&(p-=c,r+=l),f<s&&(p+=s,o+=d)}return n}function Hn(a,e,t,i,n){let r=Math.min(a,t),o=Math.max(a,t),s=Math.min(e,i),c=Math.max(e,i),l=[];for(let d=s;d<=c;d++)for(let p=r;p<=o;p++)(n||p===r||p===o||d===s||d===c)&&l.push({x:p,y:d});return l}function xs(a,e,t,i,n=65536){if(!a.contains(e,t))return[];if(!i(a.getStack(e,t)))return[];let r=a.width*a.height,o=new Uint8Array(r),s=new Int32Array(Math.min(r,n+1)),c=new Int32Array(Math.min(r,n+1)),l=[],d=0,p=0,f=a.tileIndex(e,t);for(o[f]=1,s[p]=e,c[p]=t,p++;d<p&&l.length<n;){let g=s[d],y=c[d];d++,l.push({x:g,y});let x=[[g+1,y],[g-1,y],[g,y+1],[g,y-1]];for(let M=0;M<4;M++){let m=x[M][0],P=x[M][1];if(!a.contains(m,P))continue;let S=a.tileIndex(m,P);o[S]||i(a.getStack(m,P))&&(o[S]=1,p<s.length&&(s[p]=m,c[p]=P,p++))}}return l}function ws(a){return a.replace(/(?:[._-]?z\d+|_level\d+)$/i,"")||a}function bs(a){let t=(a[0]??"merged").split(/[\\/]/).at(-1)?.replace(/\.dmm$/i,"")??"merged",i=ws(t);return a.length>1?`${i} (${a.length} files)`:t}function ms(a,e){let t=(a[0]??"").replace(/\\/g,"/"),i=t.lastIndexOf("/"),n=i>=0?t.slice(0,i):"_maps",o=(e?e.trim().replace(/[^\w.-]+/g,"_").replace(/^_+|_+$/g,""):ws((i>=0?t.slice(i+1):t).replace(/\.dmm$/i,"")||"station"))||"station",s=o.endsWith("_merged")?"":"_merged";return`${n}/${o}${s}.dmm`}var lt=class a{path=null;sha256=null;tgm=!0;width;height;z;zLevels;zSources;zNames;displayTitle;suggestedSavePath;isLiveSnapshot=!1;liveZ;liveOriginX=1;liveOriginY=1;revision=1;savedRevision=1;diffTiles;lintHighlights=new Map;searchHighlights=new Set;player;layers=new Map;originals=new Map;diffByZ=new Map;dirtyIndices=new Set;dirtyAll=!0;undoStack=[];redoStack=[];activeBatch=null;constructor(e,t,i=1,n=[i]){this.width=Math.max(1,Math.floor(e)),this.height=Math.max(1,Math.floor(t)),this.z=i,this.zLevels=n.length?[...n]:[i],this.diffTiles=new Set,this.diffByZ.set(i,this.diffTiles)}static createBlank(e=32,t=32,i=1,n="/turf/open/floor/iron",r="/area/space"){let o=Array.from({length:Math.max(1,Math.min(32,i))},(p,f)=>f+1),s=new a(e,t,1,o),c=[D(n),D(r)],l=s.width*s.height;Ci(s.width,s.height,o.length);let d=new Array(l).fill(c);for(let p of o)s.layers.set(p,d),s.originals.set(p,d),s.diffByZ.set(p,new Set);return s.diffTiles=s.diffByZ.get(1),s.dirtyAll=!0,s}static createLiveSnapshot(e){let t=Math.max(1,Math.floor(e.width)),i=Math.max(1,Math.floor(e.height));Ci(t,i,1);let n=new a(t,i,1,[1]);n.path=null,n.sha256=null,n.isLiveSnapshot=!0,n.liveZ=Math.max(1,Math.floor(e.liveZ)),n.liveOriginX=Math.max(1,Math.floor(e.liveOriginX??1)),n.liveOriginY=Math.max(1,Math.floor(e.liveOriginY??1)),n.displayTitle=e.title,n.zNames=new Map([[1,e.zLabel||`Live Z${n.liveZ}`]]);let r=t*i,o=[D("/turf/open/space"),D("/area/space")],s=new Array(r),c=new Array(r);for(let l=0;l<r;l++){let d=e.tiles[l],p=d&&d.length>0?d.map(ue):o;s[l]=p,c[l]=p}return n.layers.set(1,s),n.originals.set(1,c),n.diffByZ.set(1,new Set),n.diffTiles=n.diffByZ.get(1),n.dirtyAll=!0,n}static createStarterStation(){let i=new a(32,24,1,[1]),n=768,r=[D("/turf/open/space"),D("/area/space")],o=[D("/turf/open/floor/iron"),D("/area/station/hallway/primary")],s=[D("/turf/closed/wall"),D("/area/station/hallway/primary")],c=[D("/turf/open/floor/iron/white"),D("/area/station/medical/medbay")],l=[D("/turf/closed/wall"),D("/area/station/medical/medbay")],d=[D("/turf/open/floor/plating"),D("/area/station/engineering")],p=[D("/turf/open/floor/hazard"),D("/area/station/engineering")],f=[D("/turf/closed/wall"),D("/area/station/engineering")],g=[D("/turf/closed/wall/r_wall"),D("/area/station/command/bridge")],y=[D("/turf/open/floor/iron/dark"),D("/area/station/command/bridge")],x=k=>[D("/obj/structure/grille"),D("/obj/structure/window/reinforced/fulltile"),D("/turf/open/floor/plating"),D(k)],M=x("/area/station/hallway/primary"),m=x("/area/station/medical/medbay"),P=x("/area/station/command/bridge"),S=new Array(n).fill(r),w=(k,C,A)=>{S[(C-1)*32+(k-1)]=A},T=(k,C,...A)=>{let F=(C-1)*32+(k-1),R=S[F]??r;S[F]=[...A,...R]};for(let k=4;k<=21;k++)for(let C=4;C<=29;C++){if(C>=21){C===21||C===29||k===4||k===21?(k===4||k===21)&&C>=24&&C<=26||C===29&&k>=10&&k<=14?w(C,k,P):w(C,k,g):w(C,k,y);continue}if(C<=11&&k>=15){C===4||C===11||k===15||k===21?k===21&&(C===6||C===7)?w(C,k,m):w(C,k,l):w(C,k,c);continue}if(C<=11&&k<=10){w(C,k,C===4||C===11||k===4||k===10?f:d);continue}C===4||k===4||k===21?(k===4||k===21)&&C>=14&&C<=17?w(C,k,M):w(C,k,s):w(C,k,o)}w(8,9,p),w(6,7,p),w(4,12,[D("/obj/machinery/door/airlock/external",[{key:"dir",value:"4"}]),D("/turf/open/floor/plating"),D("/area/station/hallway/primary")]),w(8,15,[D("/obj/machinery/door/airlock/medical",[{key:"dir",value:"2"}]),...c]),w(8,10,[D("/obj/machinery/door/airlock/engineering",[{key:"dir",value:"2"}]),...d]),w(21,12,[D("/obj/machinery/door/airlock/command",[{key:"dir",value:"4"}]),...y]);let _=(k,C,A,F,R="segment")=>{T(k,C,D("/obj/structure/cable",[{key:"icon_state",value:A}]),D("/obj/machinery/atmospherics/pipe/smart/manifold4w/supply/hidden/layer4",[{key:"piping_layer",value:"4"},{key:"dir",value:String(F)}]),D("/obj/machinery/atmospherics/pipe/smart/manifold4w/scrubbers/hidden/layer2",[{key:"piping_layer",value:"2"},{key:"dir",value:String(F)}]),D(`/obj/structure/disposalpipe/${R}`,[{key:"dir",value:String(F)}]))};T(6,6,D("/obj/machinery/power/terminal",[{key:"dir",value:"8"}]),D("/obj/structure/cable",[{key:"icon_state",value:"0-4"}])),_(7,6,"4-8",4),_(8,6,"1-8",9);for(let k=7;k<=11;k++)_(8,k,"1-2",2);_(8,12,"2-4",6);for(let k=9;k<=25;k++)_(k,12,"4-8",4);return _(26,12,"0-8",4,"trunk"),T(5,19,D("/obj/structure/bed")),T(5,17,D("/obj/structure/bed")),T(9,20,D("/obj/machinery/computer/med_data",[{key:"dir",value:"2"}])),T(9,19,D("/obj/structure/chair/office",[{key:"dir",value:"1"}])),T(10,20,D("/obj/structure/closet/medical")),T(7,20,D("/obj/machinery/light",[{key:"dir",value:"1"}])),T(6,16,D("/obj/machinery/atmospherics/components/unary/vent_pump/on/layer4",[{key:"dir",value:"2"}])),T(5,9,D("/obj/machinery/power/apc",[{key:"dir",value:"1"}])),T(6,9,D("/obj/structure/closet/engineering")),T(9,9,D("/obj/machinery/light",[{key:"dir",value:"1"}])),T(5,8,D("/obj/machinery/computer/power",[{key:"dir",value:"4"}])),T(6,8,D("/obj/structure/chair",[{key:"dir",value:"8"}])),T(5,6,D("/obj/machinery/power/smes/engineering")),T(10,6,D("/obj/structure/closet/crate")),T(5,12,D("/obj/effect/turf_decal",[{key:"dir",value:"8"}])),T(20,12,D("/obj/effect/turf_decal/tile/blue",[{key:"dir",value:"4"}])),T(15,12,D("/obj/effect/landmark/start")),T(6,14,D("/obj/machinery/light",[{key:"dir",value:"1"}])),T(12,20,D("/obj/machinery/vending")),T(13,20,D("/obj/machinery/disposal/bin")),T(15,20,D("/obj/machinery/light",[{key:"dir",value:"1"}])),T(18,20,D("/obj/machinery/power/apc",[{key:"dir",value:"1"}])),T(19,20,D("/obj/machinery/light",[{key:"dir",value:"1"}])),T(14,16,D("/obj/structure/table")),T(15,16,D("/obj/structure/table")),T(16,16,D("/obj/structure/table")),T(14,15,D("/obj/structure/chair",[{key:"dir",value:"1"}])),T(16,15,D("/obj/structure/chair",[{key:"dir",value:"1"}])),T(15,17,D("/obj/structure/chair",[{key:"dir",value:"2"}])),T(15,7,D("/obj/structure/table")),T(16,7,D("/obj/structure/table")),T(15,6,D("/obj/structure/chair",[{key:"dir",value:"1"}])),T(12,5,D("/obj/structure/closet")),T(13,5,D("/obj/structure/closet")),T(15,5,D("/obj/machinery/light",[{key:"dir",value:"2"}])),T(19,5,D("/obj/machinery/light",[{key:"dir",value:"2"}])),T(24,16,D("/obj/machinery/computer/communications",[{key:"dir",value:"2"}])),T(25,16,D("/obj/machinery/computer/crew",[{key:"dir",value:"2"}])),T(26,16,D("/obj/machinery/computer/security",[{key:"dir",value:"2"}])),T(24,15,D("/obj/structure/chair/office",[{key:"dir",value:"1"}])),T(25,15,D("/obj/structure/chair/office",[{key:"dir",value:"1"}])),T(26,15,D("/obj/structure/chair/office",[{key:"dir",value:"1"}])),T(25,13,D("/mob/living/carbon/human",[{key:"dir",value:"2"}])),T(24,8,D("/obj/structure/table")),T(25,8,D("/obj/structure/table")),T(26,8,D("/obj/structure/table")),T(25,9,D("/obj/structure/chair/office",[{key:"dir",value:"2"}])),T(22,19,D("/obj/structure/closet/command")),T(22,18,D("/obj/structure/closet")),T(22,6,D("/obj/structure/closet/security")),T(23,20,D("/obj/machinery/power/apc",[{key:"dir",value:"1"}])),T(25,20,D("/obj/machinery/light",[{key:"dir",value:"1"}])),T(25,5,D("/obj/machinery/light",[{key:"dir",value:"2"}])),T(26,10,D("/obj/machinery/atmospherics/components/unary/vent_scrubber/on/layer2",[{key:"dir",value:"1"}])),i.layers.set(1,S),i.originals.set(1,S),i.diffByZ.set(1,new Set),i.diffTiles=i.diffByZ.get(1),i.savedRevision=i.revision,i.dirtyAll=!0,i}static fromFullMap(e){let t=e.z_levels?.length?[...e.z_levels]:[e.z||1],i=new a(e.width,e.height,e.z||t[0],t);return i.path=e.path,i.sha256=e.sha256,i.tgm=e.tgm,i.loadZLevel(e),i.savedRevision=i.revision,i}static fromMergedMap(e,t,i){let n=e.z_levels?.length?[...e.z_levels]:[1],r=new a(e.width,e.height,1,n);if(r.tgm=!0,r.loadZLevelPadded(e.first_layer,1,!0),i&&i.length>0&&(r.zNames=new Map,i.forEach((o,s)=>{o&&o.trim()&&r.zNames.set(s+1,o.trim())})),e.saved_path&&e.sha256)r.path=e.saved_path,r.sha256=e.sha256,r.zSources=void 0,r.displayTitle=void 0,r.suggestedSavePath=e.saved_path;else{r.path=null,r.sha256=null,r.zSources=new Map;for(let s of e.sources)r.zSources.set(s.z,{path:s.path,sourceZ:s.source_z});let o=Array.from(new Set(e.sources.map(s=>s.path)));r.displayTitle=t?.trim()||bs(o),r.suggestedSavePath=ms(o,t)}return r.savedRevision=r.revision,r.dirtyAll=!0,r}static mergeParsedMaps(e){if(!e.length)throw new Error("mergeParsedMaps requires at least one .dmm map");let t=[],i=1,n=1,r=rn;for(let c of e){let l=Bn(c.text,c.name,r);for(let d of l)i=Math.max(i,d.width),n=Math.max(n,d.height),Ci(i,n,t.length+1),r-=d.keys.length,t.push(d)}let o=t.map((c,l)=>l+1),s=new a(i,n,1,o);s.path=null,s.sha256=null,s.tgm=!0,s.displayTitle=bs(e.map(c=>c.name)),s.suggestedSavePath=ms(e.map(c=>c.name));for(let c=0;c<t.length;c++)s.loadZLevelPadded(t[c],c+1,c===0);return s.switchZ(1),s.savedRevision=s.revision,s.dirtyAll=!0,s}get isMerged(){return!!(this.zSources&&this.zSources.size>0)}loadZLevel(e,t){let i=t?.switchTo??!0,n=t?.targetZ??(e.z||1);this.layers.size===0?(this.path=e.path,this.sha256=e.sha256,this.tgm=e.tgm,this.width=e.width,this.height=e.height,e.z_levels?.length&&(this.zLevels=[...e.z_levels])):e.z_levels?.length&&!this.zSources&&(this.zLevels=[...e.z_levels]),this.installLayer(e,n,i,null)}loadZLevelPadded(e,t,i=!0){this.installLayer(e,t,i,[D("/turf/open/space"),D("/area/space")])}installLayer(e,t,i,n){Ci(this.width,this.height,this.layers.size+ +!this.layers.has(t));let r=new Map;for(let[d,p]of Object.entries(e.dictionary))r.set(d,p.map(f=>({kind:f.kind||Ke(f.path),path:f.path,vars:f.vars?.map(g=>({key:g.key,value:g.value}))??[]})));let o=new Array(this.width*this.height).fill(n),s=Math.min(this.width,e.width),c=Math.min(this.height,e.height);for(let d=0;d<c;d++)for(let p=0;p<s;p++){let f=e.keys[d*e.width+p];f!=null&&(o[d*this.width+p]=r.get(f)??n)}this.layers.set(t,o),this.originals.set(t,o),this.zLevels.includes(t)||(this.zLevels=[...this.zLevels,t].sort((d,p)=>d-p));let l=new Set;this.diffByZ.set(t,l),i&&(this.z=t),this.z===t&&(this.diffTiles=l),this.markAllDirty(),this.revision++}hasZLoaded(e){return this.layers.has(e)}hasOpenspaceTurf(e=this.z){let t=this.layers.get(e);if(!t)return!1;let i=new Set;for(let n=0;n<t.length;n++){let r=t[n];if(!(!r||i.has(r))){i.add(r);for(let o=0;o<r.length;o++){let s=r[o];if((s.kind==="turf"||s.path.startsWith("/turf"))&&(s.path==="/turf/open/openspace"||s.path.startsWith("/turf/open/openspace/")))return!0}}}return!1}switchZ(e){if(!this.layers.has(e))return!1;if(this.z===e)return!0;this.z=e;let t=this.diffByZ.get(e);return t||(t=new Set,this.diffByZ.set(e,t)),this.diffTiles=t,this.dirtyAll=!0,this.dirtyIndices.clear(),this.revision++,!0}contains(e,t){return e>=1&&e<=this.width&&t>=1&&t<=this.height}tileIndex(e,t){return(t-1)*this.width+(e-1)}tileCoords(e){return{x:e%this.width+1,y:Math.floor(e/this.width)+1}}getStack(e,t,i=this.z){if(!this.contains(e,t))return null;let n=this.layers.get(i);return n?n[(t-1)*this.width+(e-1)]??null:null}getOriginalStack(e,t,i=this.z){if(!this.contains(e,t))return null;let n=this.originals.get(i);return n?n[(t-1)*this.width+(e-1)]??null:null}consumeDirty(){if(this.dirtyAll)return this.dirtyAll=!1,this.dirtyIndices.clear(),"all";if(this.dirtyIndices.size===0)return this.dirtyIndices;let e=new Set(this.dirtyIndices);return this.dirtyIndices.clear(),e}markAllDirty(){this.dirtyAll=!0,this.dirtyIndices.clear()}get totalChangedTiles(){let e=0;for(let t of this.diffByZ.values())e+=t.size;return e}get dirty(){return this.totalChangedTiles>0}get canUndo(){return this.undoStack.length>0}get canRedo(){return this.redoStack.length>0}beginBatch(e){if(this.activeBatch){this.activeBatch.depth++;return}this.activeBatch={label:e,depth:1,byKey:new Map}}commitBatch(){if(!this.activeBatch||(this.activeBatch.depth--,this.activeBatch.depth>0))return;let e=this.activeBatch;this.activeBatch=null;let t=[];for(let i of e.byKey.values())Ir(i.before,i.after)||t.push(i);t.length&&(this.undoStack.push({label:e.label,entries:t}),this.undoStack.length>ic&&this.undoStack.shift(),this.redoStack.length=0)}abortBatch(){if(!this.activeBatch)return;let e=this.activeBatch;this.activeBatch=null;for(let t of e.byKey.values())this.applyDirect(t.z,t.idx,t.before)}applyDirect(e,t,i){let n=this.layers.get(e);if(!n)return;n===this.originals.get(e)&&(n=n.slice(),this.layers.set(e,n)),n[t]=i;let r=this.originals.get(e)?.[t]??null,o=this.diffByZ.get(e);o||(o=new Set,this.diffByZ.set(e,o)),Ir(i,r)?o.delete(t):o.add(t),e===this.z&&(this.diffTiles=o,this.dirtyAll||this.dirtyIndices.add(t)),this.revision++}setTileStack(e,t,i,n=this.z){if(!this.contains(e,t))return!1;let r=this.layers.get(n);if(!r)return!1;let o=this.tileIndex(e,t),s=r[o]??null,c=ot(i);if(Ir(s,c))return!1;let l=!this.activeBatch;l&&this.beginBatch("edit");let d=`${n}:${o}`,p=this.activeBatch.byKey.get(d);return p?p.after=c:this.activeBatch.byKey.set(d,{z:n,idx:o,before:ot(s),after:c}),this.applyDirect(n,o,c),l&&this.commitBatch(),!0}paintPrefab(e,t,i,n="replace_same",r,o){if(!this.contains(e,t))return!1;let s=this.getStack(e,t);if(s===null)return!1;let c=ue(i);c.kind=c.kind||Ke(c.path);let l=$t(r,c.path);if(o&&Xt(c,o,l))return!1;let d=s.map(ue);if(c.kind==="area"){let f=d.findIndex(g=>g.kind==="area");return f>=0?d[f]=c:d.push(c),this.setTileStack(e,t,d)}if(c.kind==="turf"){let f=d.findIndex(g=>g.kind==="turf");if(f>=0)d[f]=c;else{let g=d.findIndex(y=>y.kind==="area");g>=0?d.splice(g,0,c):d.push(c)}return this.setTileStack(e,t,d)}if(n==="replace_layer"){let f=Dt(c,l);for(let g=d.length-1;g>=0;g--){if(d[g].kind==="turf"||d[g].kind==="area")continue;let y=$t(r,d[g].path);Dt(d[g],y)===f&&(!o||!Xt(d[g],o,y))&&d.splice(g,1)}}else if(n==="replace_same"){let f=fs(c,r),g=!1;for(let y=d.length-1;y>=0;y--){if(d[y].kind==="turf"||d[y].kind==="area")continue;let x=$t(r,d[y].path);if(!(o&&Xt(d[y],o,x))&&fs(d[y],r)===f){d[y]=c,g=!0;break}}if(g)return this.setTileStack(e,t,d)}let p=d.findIndex(f=>f.kind==="turf"||f.kind==="area");return p>=0?d.splice(p,0,c):d.push(c),this.setTileStack(e,t,d)}eraseTopVisible(e,t,i,n,r="/turf/open/space"){let o=this.getStack(e,t);if(!o||o.length===0)return!1;let s=o.map(ue);for(let l=s.length-1;l>=0;l--){let d=s[l];if(d.kind==="turf"||d.kind==="area")continue;let p=$t(n,d.path);if(zt(d,i,p)&&!Xt(d,i,p))return s.splice(l,1),this.setTileStack(e,t,s)}let c=s.findIndex(l=>l.kind==="turf");if(c>=0){let l=s[c],d=$t(n,l.path);if(zt(l,i,d)&&!Xt(l,i,d)&&l.path!==r)return s[c]=D(r),this.setTileStack(e,t,s)}return!1}eraseCategory(e,t,i,n,r="/turf/open/space"){let o=this.getStack(e,t);if(!o)return!1;let s=o.map(ue),c=!1;if(i==="turf"){let l=s.findIndex(d=>d.kind==="turf");l>=0&&s[l].path!==r&&(s[l]=D(r),c=!0)}else if(i==="area"){let l=s.findIndex(d=>d.kind==="area");l>=0&&s[l].path!=="/area/space"&&(s[l]=D("/area/space"),c=!0)}else for(let l=s.length-1;l>=0;l--){let d=s[l];d.kind==="turf"||d.kind==="area"||Dt(d,$t(n,d.path))===i&&(s.splice(l,1),c=!0)}return c?this.setTileStack(e,t,s):!1}eraseRect(e,t,i,n,r,o){let s=Math.max(1,Math.min(e,i)),c=Math.min(this.width,Math.max(e,i)),l=Math.max(1,Math.min(t,n)),d=Math.min(this.height,Math.max(t,n)),p=0;this.beginBatch("erase_rect");for(let f=l;f<=d;f++)for(let g=s;g<=c;g++)this.eraseTopVisible(g,f,r,o)&&p++;return this.commitBatch(),p}mutateVar(e,t,i,n,r){let o=this.getStack(e,t);if(!o||i<0||i>=o.length)return!1;let s=o.map(ue);return s[i]=tt(s[i],n,r),this.setTileStack(e,t,s)}replaceStackItemPath(e,t,i,n){let r=this.getStack(e,t);if(!r||i<0||i>=r.length)return!1;let o=r.map(ue);return o[i]={...o[i],kind:Ke(n),path:n},this.setTileStack(e,t,o)}reorderStack(e,t,i,n){let r=this.getStack(e,t);if(!r||i<0||i>=r.length||n<0||n>=r.length||i===n)return!1;let o=r.map(ue),[s]=o.splice(i,1);return o.splice(n,0,s),this.setTileStack(e,t,o)}deleteStackItem(e,t,i){let n=this.getStack(e,t);if(!n||i<0||i>=n.length)return!1;let r=n[i];if(r.kind==="turf"&&n.filter(s=>s.kind==="turf").length<=1||r.kind==="area"&&n.filter(s=>s.kind==="area").length<=1)return!1;let o=n.map(ue);return o.splice(i,1),this.setTileStack(e,t,o)}duplicateStackItem(e,t,i){let n=this.getStack(e,t);if(!n||i<0||i>=n.length)return!1;let r=n[i];if(r.kind==="turf"||r.kind==="area")return!1;let o=n.map(ue);return o.splice(i+1,0,ue(r)),this.setTileStack(e,t,o)}addStackItem(e,t,i){return this.paintPrefab(e,t,i,"add")}sanitizePrefab(e,t,i,n){let r=this.getStack(e,t);if(!r||i<0||i>=r.length)return 0;let o=r[i],s=o.vars.filter(d=>{let p=n[d.key];return p===void 0?!0:d.value.trim()!==p.trim()}),c=o.vars.length-s.length;if(c<=0)return 0;let l=r.map(ue);return l[i].vars=s.map(d=>({key:d.key,value:d.value})),this.setTileStack(e,t,l),c}sanitizeTile(e,t,i){let n=this.getStack(e,t);if(!n)return 0;let r=0,o=n.map(s=>{let c=i(s.path);if(!c||!s.vars.length)return ue(s);let l=s.vars.filter(d=>{let p=c[d.key];return p===void 0||d.value.trim()!==p.trim()});return r+=s.vars.length-l.length,{kind:s.kind,path:s.path,vars:l.map(d=>({key:d.key,value:d.value}))}});return r>0&&this.setTileStack(e,t,o),r}undo(){this.activeBatch&&this.commitBatch();let e=this.undoStack.pop();if(!e)return!1;for(let t=e.entries.length-1;t>=0;t--){let i=e.entries[t];this.applyDirect(i.z,i.idx,ot(i.before))}return this.redoStack.push(e),!0}redo(){this.activeBatch&&this.commitBatch();let e=this.redoStack.pop();if(!e)return!1;for(let t=0;t<e.entries.length;t++){let i=e.entries[t];this.applyDirect(i.z,i.idx,ot(i.after))}return this.undoStack.push(e),!0}copyRegion(e,t,i,n){let r=Math.max(1,Math.min(e,i)),o=Math.min(this.width,Math.max(e,i)),s=Math.max(1,Math.min(t,n)),c=Math.min(this.height,Math.max(t,n)),l=Math.max(1,o-r+1),d=Math.max(1,c-s+1),p=new Array(l*d).fill(null);for(let f=0;f<d;f++)for(let g=0;g<l;g++)p[f*l+g]=ot(this.getStack(r+g,s+f));return{width:l,height:d,tiles:p,label:`${l}×${d} (${r},${s})`}}pasteBlock(e,t,i,n="replace",r){let o=0;this.beginBatch("paste");for(let s=0;s<i.height;s++)for(let c=0;c<i.width;c++){let l=e+c,d=t+s;if(!this.contains(l,d))continue;let p=i.tiles[s*i.width+c];if(p)if(n==="replace")this.setTileStack(l,d,p)&&o++;else{let f=!1;for(let g of p)g.kind!=="area"&&(g.kind==="turf"&&g.path.includes("/space")||this.paintPrefab(l,d,g,"replace_same",r)&&(f=!0));f&&o++}}return this.commitBatch(),o}pickTopVisible(e,t,i,n){let r=this.getStack(e,t);if(!r)return null;for(let s=r.length-1;s>=0;s--){let c=r[s];if(c.kind!=="area"&&zt(c,i,$t(n,c.path)))return ue(c)}let o=r.find(s=>s.kind==="turf");return o?ue(o):r[0]?ue(r[0]):null}buildDiffEdits(e=!0){let t=new Map,i=[];for(let[n,r]of this.diffByZ.entries()){let o=this.layers.get(n);if(!(!o||r.size===0))for(let s of r){let c=o[s];if(!c)continue;let{x:l,y:d}=this.tileCoords(s);if(!e){i.push({x:l,y:d,z:n,stack:c.map(ue)});continue}let p=ui(c),f=t.get(p);f?(f.repeat??=[],f.repeat.push([l,d,n])):t.set(p,{x:l,y:d,z:n,stack:c.map(ue)})}}return e?Array.from(t.values()):i}buildAllEdits(){let e=new Map;for(let[t,i]of this.layers.entries())for(let n=0;n<i.length;n++){let r=i[n];if(!r)continue;let{x:o,y:s}=this.tileCoords(n),c=ui(r),l=e.get(c);l?(l.repeat??=[],l.repeat.push([o,s,t])):e.set(c,{x:o,y:s,z:t,stack:r.map(ue)})}return Array.from(e.values())}buildSavePayload(e){if(!this.path||!this.sha256)throw new Error("Cannot save in-place: map has no workspace path or sha256");return{path:this.path,sha256:this.sha256,edits:this.buildDiffEdits(e?.groupRepeats??!0),...e?.sanitize!==void 0&&{sanitize:e.sanitize},...e?.pruneUnusedKeys!==void 0&&{prune_unused_keys:e.pruneUnusedKeys},...e?.dme&&{dme:e.dme}}}buildExportFullPayload(e){return this.path&&this.sha256?this.buildSavePayload(e):{width:this.width,height:this.height,edits:this.buildAllEdits(),...e?.sanitize!==void 0&&{sanitize:e.sanitize},...e?.pruneUnusedKeys!==void 0&&{prune_unused_keys:e.pruneUnusedKeys},...e?.dme&&{dme:e.dme}}}serializeTgm(){return this.exportToTgmString()}exportToTgmString(){let e="abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ",t=e.length,i=P=>{if(!P.vars||P.vars.length===0)return P.path;let S=P.vars.map(w=>`	${w.key} = ${w.value}`).join(`;
`);return`${P.path}{
${S}
	}`},n=[D("/turf/open/space"),D("/area/space")],r=new Map,o=[],s=this.getLoadedZLevels(),c=[],l=new Set,d=!1;for(let P of s){let S=this.layers.get(P);if(S)for(let w=0;w<S.length;w++){let T=S[w];if(!T){d=!0;continue}let _=ui(T);l.has(_)||(l.add(_),c.push({canonical:_,stack:T}))}}if(d||c.length===0){let P=ui(n);l.has(P)||(l.add(P),c.push({canonical:P,stack:n}))}let p=1,f=t;for(;f<Math.max(1,c.length);)p++,f*=t;let g=P=>{let S=P,w="";for(let T=0;T<p;T++)w=e[S%t]+w,S=Math.floor(S/t);return w};c.forEach(({canonical:P,stack:S},w)=>{let T=g(w);r.set(P,T),o.push({key:T,stack:S})});let y=["//MAP CONVERTED BY dmm2tgm.py THIS HEADER COMMENT PREVENTS RECONVERSION, DO NOT REMOVE"];for(let P of o)y.push(`"${P.key}" = (`),P.stack.forEach((S,w)=>{let T=w<P.stack.length-1?",":")";y.push(`${i(S)}${T}`)});y.push("");let x=r.get(ui(n))??o[0]?.key??g(0),m=this.width*this.height*s.length<=2e6;for(let P of s){let S=this.layers.get(P);if(S)if(m)for(let w=1;w<=this.width;w++){y.push(`(${w},1,${P}) = {"`);for(let T=this.height;T>=1;T--){let _=S[this.tileIndex(w,T)],k=_?r.get(ui(_))??x:x;y.push(k)}y.push('"}')}else{y.push(`(1,1,${P}) = {"`);for(let w=this.height;w>=1;w--){let T="";for(let _=1;_<=this.width;_++){let k=S[this.tileIndex(_,w)];T+=k?r.get(ui(k))??x:x}y.push(T)}y.push('"}')}}return y.join(`
`)+`
`}markSaved(e){e&&(this.sha256=e);for(let[t,i]of this.diffByZ.entries()){let n=this.layers.get(t);n&&this.originals.set(t,n),i.clear()}this.savedRevision=this.revision,this.dirtyAll=!0}collectAllPaths(){let e=new Set,t=new Set;for(let i of this.layers.values())for(let n=0;n<i.length;n++){let r=i[n];if(!(!r||e.has(r))){e.add(r);for(let o=0;o<r.length;o++)t.add(r[o].path)}}return t}getLoadedZLevels(){return Array.from(this.layers.keys()).sort((e,t)=>e-t)}toDraftSnapshot(){return{format:"dmrun-world-doc-v2",path:this.path,sha256:this.sha256,width:this.width,height:this.height,z:this.z,z_levels:[...this.zLevels],edits:this.path&&this.sha256&&!this.zSources?this.buildDiffEdits(!0):this.buildAllEdits(),updated_at:Date.now()}}applyDraftSnapshot(e){if(e.format!=="dmrun-world-doc-v2")throw new Error("Unsupported draft format");let t=0;this.beginBatch("restore_draft");for(let i of e.edits)if(this.hasZLoaded(i.z)&&this.setTileStack(i.x,i.y,i.stack,i.z)&&t++,i.repeat)for(let[n,r,o]of i.repeat)this.hasZLoaded(o)&&this.setTileStack(n,r,i.stack,o)&&t++;return this.commitBatch(),t}};var Nn=1,sc=2,Ss=4,oc=8,lc=16,Ms=1,Ps=2,Ts=4,Cs=8,Ls=16,_s=32,Es=64,As=128,cc=/\/(wall|r_wall|table|window|grille|carpet|catwalk|shuttle|mineral|sandstone|cult|wood|titanium|plastitanium|abductor|clockwork|lattice|railing)(\/|$)/i,dc=/^(.+)-(\d+)$/,uc=/^\/turf\/closed\/wall(\/|$)/i,pc=/^\/obj\/(machinery\/door\/airlock|structure\/window\/(reinforced\/)?fulltile|effect\/spawner\/structure\/window)(\/|$)/i;function Is(a,e){let t=Pi(a,e);if(t)return t;if(!a||a.type_count===0)return Za(e)}function zr(a,e){if(a.vars?.length)for(let t=a.vars.length-1;t>=0;t--){let i=a.vars[t];if(i.key===e){let n=i.value.trim();return!n||n==="null"?"":n.length>=2&&(n.startsWith('"')&&n.endsWith('"')||n.startsWith("'")&&n.endsWith("'"))?n.slice(1,-1):n}}}function ks(a,e){if(a.vars?.length)for(let t=a.vars.length-1;t>=0;t--){let i=a.vars[t];if(i.key===e){let n=Number(i.value.trim());return Number.isFinite(n)?n:void 0}}}function hc(a,e){let t=ks(a,"smoothing_flags");if(t!==void 0)return t|0;if(e?.smoothing_flags)return e.smoothing_flags|0;let i=ks(a,"smooth");if(i&&i>0){let r=Nn;return i&4&&(r|=sc),i&8&&(r|=Ss),r}let n=zr(a,"icon_state")??e?.icon_state??"";return e?.base_icon_state&&n===`${e.base_icon_state}-0`||n.endsWith("-0")&&cc.test(a.path||"")?Nn:0}function fc(a,e){let t=zr(a,"base_icon_state");if(t)return t;if(e?.base_icon_state)return e.base_icon_state;let i=zr(a,"icon_state")??e?.icon_state??"";if(!i)return"";let n=dc.exec(i);return n?n[1]:i}function Br(a){let t=(a.startsWith("/")?a.slice(1):a).split("/");return t.length>=4&&t[0]==="turf"&&t[1]==="open"&&t[2]==="floor"?"/"+t.slice(0,4).join("/"):"/"+t.slice(0,Math.min(3,t.length)).join("/")}function bc(a,e,t){let i=t?.smoothing_groups,n=e.path||"";for(let r=0;r<a.length;r++){let o=a[r];if(o&&(i&&i.length>0&&i.includes(o)||o.charCodeAt(0)===47&&(n===o||n.startsWith(o+"/"))))return!0}return!1}function mc(a,e,t,i,n,r,o){if(r.kind==="area"||r.path.startsWith("/area"))return!1;let s=e?.can_smooth_with,c=e?.smoothing_groups;if(s&&s.length>0)return!!(bc(s,r,o)||!o&&r.path===a.path);if(c&&c.length>0){let l=o?.smoothing_groups;if(l&&l.length>0){for(let d=0;d<c.length;d++)if(l.includes(c[d]))return!0;return!1}if(o)return!1}return!!(r.path===a.path||r.kind===a.kind&&Br(r.path)===t||(n&oc)!==0&&Br(r.path)===t||i&&pc.test(r.path))}function gc(a,e,t,i,n,r,o){let s=(r&Ss)!==0,c=Br(i.path||""),l=uc.test(i.path||""),d=(M,m)=>{if(M<1||M>a.width||m<1||m>a.height)return s;let P=a.getStack(M,m);if(!P||P.length===0)return!1;for(let S=0;S<P.length;S++){let w=P[S];if(w.kind==="area")continue;let T=Is(o,w.path);if(mc(i,n,c,l,r,w,T))return!0}return!1},p=d(e,t+1),f=d(e,t-1),g=d(e+1,t),y=d(e-1,t),x=(p?Ms:0)|(f?Ps:0)|(g?Ts:0)|(y?Cs:0);return p&&g&&d(e+1,t+1)&&(x|=Ls),p&&y&&d(e-1,t+1)&&(x|=_s),f&&g&&d(e+1,t-1)&&(x|=Es),f&&y&&d(e-1,t-1)&&(x|=As),x}function vc(a){let e=(a&Ms)!==0,t=(a&Ps)!==0,i=(a&Ts)!==0,n=(a&Cs)!==0,r=(a&Ls)!==0,o=(a&_s)!==0,s=(a&Es)!==0,c=(a&As)!==0;return[{state:e&&n?o?"1-f":"1-nw":e?"1-n":n?"1-w":"1-i",dir:2},{state:e&&i?r?"2-f":"2-ne":e?"2-n":i?"2-e":"2-i",dir:2},{state:t&&n?c?"3-f":"3-sw":t?"3-s":n?"3-w":"3-i",dir:2},{state:t&&i?s?"4-f":"4-se":t?"4-s":i?"4-e":"4-i",dir:2}]}function Rs(a,e,t,i,n){if(i.kind==="area"||i.kind==="mob")return;let r=Is(n,i.path),o=hc(i,r);if(o===0)return;let s=gc(a,e,t,i,r,o,n);if((o&lc)!==0&&(o&Nn)===0)return vc(s);let c=fc(i,r);if(c)return[{state:`${c}-${s}`,dir:2}]}var on=8,sn=16,$r=8192,yc=/^(.+)-(\d+)$/,xc=`#version 300 es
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
`,wc=`#version 300 es
precision highp float;
precision highp int;
precision highp sampler2D;

in vec2 v_uv;
in vec4 v_color;
flat in int v_texSlot;

uniform sampler2D u_tex[${on}];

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
`;function Ds(a){let e=Math.round(Math.max(0,Math.min(1,a[0]))*255),t=Math.round(Math.max(0,Math.min(1,a[1]))*255),i=Math.round(Math.max(0,Math.min(1,a[2]))*255),n=Math.max(0,Math.min(1,a[3]));return`rgba(${e},${t},${i},${n})`}function kc(a){return typeof HTMLImageElement<"u"&&a instanceof HTMLImageElement?{w:a.naturalWidth||a.width||1,h:a.naturalHeight||a.height||1}:{w:a.width||1,h:a.height||1}}function Sc(a){let e=a.replace(/^\/area\/?/,"");if(!e)return"area";let t=e.split("/");return t.length<=2?t.join("/"):t.slice(-2).join("/")}function jr(a){return a==="/area/space"||a.startsWith("/area/space/")||a==="/area/template_noop"}function Vs(a){return a==="/turf/open/openspace"||a.startsWith("/turf/open/openspace/")}function zs(a){if(!a)return!1;for(let e=0;e<a.length;e++){let t=a[e];if((t.kind==="turf"||t.path.startsWith("/turf"))&&Vs(t.path))return!0}return!1}function Vr(a,e){return[a[0]*e[0],a[1]*e[1],a[2]*e[2],a[3]]}var Mc=[.68,.72,.8],Pc=[.48,.52,.62];function Bs(a){switch(a){case"area":return 1;case"turf":return 2;case"decals":return 2.04;case"disposals":return 2.35;case"pipes":return 2.4;case"cables":return 2.44;case"objects":return 3;case"mobs":return 4;case"helpers":return 10}}function Or(a){switch(a){case"turf":return{w:32,h:32,ox:0,oy:0};case"decals":return{w:28,h:28,ox:2,oy:2};case"cables":return{w:12,h:12,ox:4,oy:10};case"pipes":return{w:12,h:12,ox:16,oy:10};case"disposals":return{w:14,h:14,ox:9,oy:9};case"helpers":return{w:12,h:12,ox:18,oy:18};case"mobs":return{w:20,h:24,ox:6,oy:4};default:return{w:22,h:22,ox:5,oy:5}}}function Tc(a){switch(a){case"pick":return[.24,.96,.52,.96];case"delete":return[1,.3,.36,.96];case"select":return[1,.78,.26,.96];default:return[1,1,1,.62]}}function Cc(a){switch(a){case"error":return[.96,.24,.3,.95];case"warning":return[.98,.72,.16,.95];case"info":return[.24,.84,.98,.92]}}function $s(a){if(!a||a.length===0)return[8,15,28,255];let e="",t="",i=!1,n=!1,r=!1,o=!1,s=!1,c=!1,l=!1,d=!1,p=!1,f=!1;for(let M=0;M<a.length;M++){let m=a[M],P=m.path||"",S=P.toLowerCase();if(m.kind==="area"||S.startsWith("/area")){e=P;continue}if(m.kind==="turf"||S.startsWith("/turf")){t=S,S.includes("space")||S.includes("openspace")||S.includes("open_space")?l=!0:S.includes("r_wall")||S.includes("reinforced")?(n=!0,i=!0):S.includes("wall")||S.includes("/closed/")?i=!0:S.includes("lava")?d=!0:S.includes("water")||S.includes("chasm")?p=!0:S.includes("plating")&&(f=!0);continue}if(m.kind==="mob"){c=!0;continue}S.includes("window")||S.includes("grille")?r=!0:S.includes("door")||S.includes("airlock")?o=!0:!S.includes("effect/")&&!S.includes("cable")&&!S.includes("pipe")&&(s=!0)}let g=52,y=66,x=86;if(n?(g=182,y=198,x=216):i?(g=142,y=162,x=186):o?(g=222,y=172,x=74):r?(g=88,y=192,x=236):d?(g=228,y=78,x=34):p?(g=34,y=82,x=138):l||!t?(g=10,y=18,x=34):f?(g=44,y=52,x=64):c?(g=96,y=220,x=140):s&&(g=84,y=108,x=134),e&&!l&&!i&&!o&&!r&&!jr(e)){let M=Ti(e,1),m=.24;g=Math.round(g*(1-m)+M[0]*255*m),y=Math.round(y*(1-m)+M[1]*255*m),x=Math.round(x*(1-m)+M[2]*255*m)}return[g,y,x,255]}var Zn=class{constructor(e,t){this._canvas=e;this._atlas=t;this.initWebGL2()?this.backend="webgl2":(this.backend="canvas2d",this.ctx2d=this._canvas.getContext("2d")),this.unwatch=t.watch?.(()=>{this.sceneCache=void 0}),typeof t?.onEvict=="function"&&(this.unsubscribeEvict=t.onEvict(i=>{this.sceneCache=void 0,this.deleteTextureForSource(i)})),this.backend==="webgl2"&&typeof e.addEventListener=="function"&&(this.onContextLostBound=i=>{i.preventDefault(),this.contextLost=!0},this.onContextRestoredBound=()=>{this.contextLost=!1,this.textures.clear(),this.initWebGL2()},e.addEventListener("webglcontextlost",this.onContextLostBound),e.addEventListener("webglcontextrestored",this.onContextRestoredBound))}_canvas;_atlas;backend;gl=null;ctx2d=null;program=null;vao=null;quadVbo=null;instanceVbo=null;uCamera=null;uViewport=null;uTex=null;whiteTex=null;textures=new Map;instanceData=new Float32Array($r*sn);instanceCount=0;batchTextures=[];currentLinearFilter=!1;contextLost=!1;drawList=[];areaLabels=new Map;spriteIds=new WeakMap;nextSpriteId=0;lastTint;variants=new Map;variantPixels=0;sceneCache;unwatch;lastMinimap;minimapCache=null;disposed=!1;unsubscribeEvict;onContextLostBound;onContextRestoredBound;initWebGL2(){let e=null;try{e=this._canvas.getContext("webgl2",{alpha:!1,antialias:!1,depth:!1,stencil:!1,powerPreference:"high-performance",preserveDrawingBuffer:!1})}catch{e=null}if(!e)return!1;let t=(f,g)=>{let y=e.createShader(f);return y?(e.shaderSource(y,g),e.compileShader(y),e.getShaderParameter(y,e.COMPILE_STATUS)?y:(e.deleteShader(y),null)):null},i=t(e.VERTEX_SHADER,xc),n=t(e.FRAGMENT_SHADER,wc);if(!i||!n)return i&&e.deleteShader(i),n&&e.deleteShader(n),!1;let r=e.createProgram();if(!r)return e.deleteShader(i),e.deleteShader(n),!1;if(e.attachShader(r,i),e.attachShader(r,n),e.linkProgram(r),e.deleteShader(i),e.deleteShader(n),!e.getProgramParameter(r,e.LINK_STATUS))return e.deleteProgram(r),!1;let o=e.createVertexArray(),s=e.createBuffer(),c=e.createBuffer();if(!o||!s||!c)return o&&e.deleteVertexArray(o),s&&e.deleteBuffer(s),c&&e.deleteBuffer(c),e.deleteProgram(r),!1;e.bindVertexArray(o),e.bindBuffer(e.ARRAY_BUFFER,s),e.bufferData(e.ARRAY_BUFFER,new Float32Array([0,0,1,0,0,1,1,1]),e.STATIC_DRAW),e.enableVertexAttribArray(0),e.vertexAttribPointer(0,2,e.FLOAT,!1,0,0),e.vertexAttribDivisor(0,0),e.bindBuffer(e.ARRAY_BUFFER,c),e.bufferData(e.ARRAY_BUFFER,this.instanceData.byteLength,e.STREAM_DRAW);let l=sn*4;for(let f=1;f<=4;f++)e.enableVertexAttribArray(f),e.vertexAttribPointer(f,4,e.FLOAT,!1,l,(f-1)*16),e.vertexAttribDivisor(f,1);e.bindVertexArray(null),e.bindBuffer(e.ARRAY_BUFFER,null),e.useProgram(r),this.uCamera=e.getUniformLocation(r,"u_camera"),this.uViewport=e.getUniformLocation(r,"u_viewport"),this.uTex=e.getUniformLocation(r,"u_tex[0]");let d=new Int32Array(on);for(let f=0;f<on;f++)d[f]=f;e.uniform1iv(this.uTex,d);let p=e.createTexture();return p&&(e.activeTexture(e.TEXTURE0),e.bindTexture(e.TEXTURE_2D,p),e.texParameteri(e.TEXTURE_2D,e.TEXTURE_MIN_FILTER,e.NEAREST),e.texParameteri(e.TEXTURE_2D,e.TEXTURE_MAG_FILTER,e.NEAREST),e.texParameteri(e.TEXTURE_2D,e.TEXTURE_WRAP_S,e.CLAMP_TO_EDGE),e.texParameteri(e.TEXTURE_2D,e.TEXTURE_WRAP_T,e.CLAMP_TO_EDGE),e.texImage2D(e.TEXTURE_2D,0,e.RGBA,1,1,0,e.RGBA,e.UNSIGNED_BYTE,new Uint8Array([255,255,255,255]))),this.whiteTex=p,e.disable(e.DEPTH_TEST),e.disable(e.CULL_FACE),e.enable(e.BLEND),e.blendEquation(e.FUNC_ADD),e.blendFuncSeparate(e.SRC_ALPHA,e.ONE_MINUS_SRC_ALPHA,e.ONE,e.ONE_MINUS_SRC_ALPHA),this.gl=e,this.program=r,this.vao=o,this.quadVbo=s,this.instanceVbo=c,!0}cssSize(){if(typeof this._canvas.getBoundingClientRect=="function"){let i=this._canvas.getBoundingClientRect();if(i&&i.width>0&&i.height>0)return{left:i.left,top:i.top,width:i.width,height:i.height}}let e=this._canvas.clientWidth||this._canvas.width||1,t=this._canvas.clientHeight||this._canvas.height||1;return{left:0,top:0,width:e,height:t}}sizeCanvas(){let e=this.cssSize(),t=this._canvas.ownerDocument?.defaultView?.devicePixelRatio||(typeof window<"u"?window.devicePixelRatio:0)||1,i=Math.min(Math.max(1,t),8192/Math.max(1,e.width,e.height),Math.sqrt(16e6/Math.max(1,e.width*e.height))),n=Math.max(1,Math.round(e.width*i)),r=Math.max(1,Math.round(e.height*i));return this._canvas.width!==n&&(this._canvas.width=n),this._canvas.height!==r&&(this._canvas.height=r),{cssW:e.width,cssH:e.height,backingW:n,backingH:r,dpr:n/Math.max(1,e.width)}}screenToTile(e,t,i){let{left:n,top:r,width:o,height:s}=this.cssSize(),c=Math.max(1,i.zoom),l=e-n,d=t-r,p=i.x+(l-o*.5)/c,f=i.y-(d-s*.5)/c;return{x:Math.floor(p+.5)||0,y:Math.ceil(f-.5)||0}}tileToScreen(e,t,i){let{width:n,height:r}=this.cssSize(),o=Math.max(1,i.zoom),s=n*.5+(e-i.x-.5)*o,c=r*.5+(i.y-t-.5)*o;return{left:s,top:c,size:o}}invalidateAll(){this.sceneCache=void 0,this._atlas.beginViewport?.(""),this.drawList.length=0,this.lastMinimap=void 0,this.minimapCache=null}deleteTextureForSource(e){let t=this.textures.get(e);t&&(this.instanceCount&&this.batchTextures.includes(t.tex)&&this.flushGLBatch(),this.textures.delete(e),this.gl&&!this.gl.isContextLost()&&this.gl.deleteTexture(t.tex))}getOrUploadTexture(e,t){let i=this.gl;if(!i||this.contextLost)return null;let n=this.textures.get(e);if(n){if(n.filterLinear!==t){i.activeTexture(i.TEXTURE0),i.bindTexture(i.TEXTURE_2D,n.tex);let r=t?i.LINEAR:i.NEAREST;i.texParameteri(i.TEXTURE_2D,i.TEXTURE_MIN_FILTER,r),i.texParameteri(i.TEXTURE_2D,i.TEXTURE_MAG_FILTER,r),n.filterLinear=t}}else{this.textures.size>=2048&&this.deleteTextureForSource(this.textures.keys().next().value);let r=i.createTexture();if(!r)return null;let o=kc(e);i.activeTexture(i.TEXTURE0),i.bindTexture(i.TEXTURE_2D,r),i.pixelStorei(i.UNPACK_FLIP_Y_WEBGL,!1),i.pixelStorei(i.UNPACK_PREMULTIPLY_ALPHA_WEBGL,!1);let s=t?i.LINEAR:i.NEAREST;i.texParameteri(i.TEXTURE_2D,i.TEXTURE_MIN_FILTER,s),i.texParameteri(i.TEXTURE_2D,i.TEXTURE_MAG_FILTER,s),i.texParameteri(i.TEXTURE_2D,i.TEXTURE_WRAP_S,i.CLAMP_TO_EDGE),i.texParameteri(i.TEXTURE_2D,i.TEXTURE_WRAP_T,i.CLAMP_TO_EDGE),i.texImage2D(i.TEXTURE_2D,0,i.RGBA,i.RGBA,i.UNSIGNED_BYTE,e),n={tex:r,width:o.w,height:o.h,filterLinear:t},this.textures.set(e,n)}return n}flushGLBatch(){let e=this.gl;if(!(!e||this.instanceCount===0)){for(let t=0;t<on;t++)e.activeTexture(e.TEXTURE0+t),e.bindTexture(e.TEXTURE_2D,t<this.batchTextures.length?this.batchTextures[t]:this.whiteTex);e.bindBuffer(e.ARRAY_BUFFER,this.instanceVbo),e.bufferData(e.ARRAY_BUFFER,this.instanceData.byteLength,e.STREAM_DRAW),e.bufferSubData(e.ARRAY_BUFFER,0,this.instanceData,0,this.instanceCount*sn),e.drawArraysInstanced(e.TRIANGLE_STRIP,0,4,this.instanceCount),this.instanceCount=0,this.batchTextures.length=0}}pushGLSolid(e,t,i,n,r,o,s){this.instanceCount>=$r&&this.flushGLBatch();let c=this.instanceCount*sn,l=this.instanceData;l[c]=e,l[c+1]=t,l[c+2]=i,l[c+3]=n,l[c+4]=r,l[c+5]=o,l[c+6]=-1,l[c+7]=0,l[c+8]=0,l[c+9]=0,l[c+10]=1,l[c+11]=1,l[c+12]=s[0],l[c+13]=s[1],l[c+14]=s[2],l[c+15]=s[3],this.instanceCount++}pushGLSprite(e,t,i,n,r,o,s,c){let l=this.getOrUploadTexture(s.source,this.currentLinearFilter);if(!l)return;let d=this.batchTextures.indexOf(l.tex);d<0&&(this.batchTextures.length>=on&&this.flushGLBatch(),d=this.batchTextures.length,this.batchTextures.push(l.tex)),this.instanceCount>=$r&&(this.flushGLBatch(),d=0,this.batchTextures.push(l.tex));let p=s.u0??s.sx/l.width,f=s.v0??s.sy/l.height,g=s.u1??(s.sx+s.sw)/l.width,y=s.v1??(s.sy+s.sh)/l.height;if(this.currentLinearFilter&&(s.sw<l.width||s.sh<l.height)){let m=Math.min(.5/l.width,(g-p)*.25),P=Math.min(.5/l.height,(y-f)*.25);p+=m,g-=m,f+=P,y-=P}let x=this.instanceCount*sn,M=this.instanceData;M[x]=e,M[x+1]=t,M[x+2]=i,M[x+3]=n,M[x+4]=r,M[x+5]=o,M[x+6]=d,M[x+7]=0,M[x+8]=p,M[x+9]=f,M[x+10]=g,M[x+11]=y,M[x+12]=c[0],M[x+13]=c[1],M[x+14]=c[2],M[x+15]=c[3],this.instanceCount++}resolveSmoothedSprites(e,t,i,n,r){let o=It(r.icon)?void 0:this._atlas.getIndex();if(!r.gagsConfig&&r.icon){let s=Rs(e,t,i,n,o);if(s&&s.length>0){if(s.length===1){let c=s[0],l=this._atlas.hasSheetState(r.icon,c.state);if(l===!0)return[{sprite:this._atlas.getSprite({...r,state:c.state,dir:c.dir}),dx:c.dx??0,dy:c.dy??0}];if(l===!1){let d=yc.exec(c.state);if(d){let p=Number(d[2]),f=p&15;if(f!==p){let g=`${d[1]}-${f}`;if(this._atlas.hasSheetState(r.icon,g)===!0)return[{sprite:this._atlas.getSprite({...r,state:g,dir:c.dir}),dx:c.dx??0,dy:c.dy??0}]}}}}else if(this._atlas.hasSheetState(r.icon,s[0].state)===!0)return s.map(l=>({sprite:this._atlas.getSprite({...r,state:l.state,dir:l.dir}),dx:l.dx??0,dy:l.dy??0}))}}return[{sprite:this._atlas.getSprite(r),dx:0,dy:0}]}getAreaLabelTexture(e){let t=this.areaLabels.get(e);if(t)return t;let i=this._canvas.ownerDocument;if(!i||typeof i.createElement!="function")return null;let n=i.createElement("canvas"),r=n.getContext("2d");if(!r)return null;let o=Sc(e);r.font="600 11px ui-monospace, SFMono-Regular, Menlo, monospace";let s=Math.ceil(r.measureText(o).width),c=Math.min(220,Math.max(36,s+14)),l=18;if(n.width=c,n.height=l,r.fillStyle="rgba(8, 16, 28, 0.78)",r.fillRect(0,0,c,l),r.strokeStyle=Ds(Ti(e,.85)),r.lineWidth=1,r.strokeRect(.5,.5,c-1,l-1),r.font="600 11px ui-monospace, SFMono-Regular, Menlo, monospace",r.fillStyle="#eef6ff",r.textBaseline="middle",r.textAlign="center",r.fillText(o,c*.5,l*.5+.5,c-8),this.areaLabels.size>=256){let p=this.areaLabels.keys().next().value;this.deleteTextureForSource(this.areaLabels.get(p).canvas),this.areaLabels.delete(p)}let d={canvas:n,width:c,height:l};return this.areaLabels.set(e,d),d}render(e,t){if(this.disposed||this.contextLost)return;let i=e.consumeDirty?.(),{camera:n}=t;if(!(n.zoom>0))return;let r=this.sizeCanvas(),{cssW:o,cssH:s,backingW:c,backingH:l,dpr:d}=r,p=Math.max(1,n.zoom),f=p*d,g=f/32,y=o/p*.5,x=s/p*.5,M=Math.max(1,Math.floor(n.x-y)-2),m=Math.min(e.width,Math.ceil(n.x+y)+2),P=Math.max(1,Math.floor(n.y-x)-2),S=Math.min(e.height,Math.ceil(n.y+x)+2),w=JSON.stringify([e.revision,e.width,e.height,e.z,M,m,P,S,t.multiZPreview,n.zoom>=10,t.filter]);if(i==="all"||i?.size||this.sceneCache?.source!==e||this.sceneCache.key!==w){this._atlas.beginViewport?.(w);let A=this.buildDrawList(e,t,M,m,P,S);this.sceneCache={source:e,key:w,...A}}let{areaGrid:T,areaCentroids:_}=this.sceneCache,k=this.drawList,C={source:e,opts:t,minX:M,maxX:m,minY:P,maxY:S,tilePx:f,iconScale:g,dpr:d,backingW:c,backingH:l,areaGrid:T,areaCentroids:_};return this.backend==="webgl2"&&this.gl&&this.program&&this.vao?this.renderWebGL2(k,C):this.ctx2d&&this.renderCanvas2D(k,C),r}buildDrawList(e,t,i,n,r,o){let{filter:s,camera:c}=t,l=this._atlas.getIndex(),d=this.drawList,p=new Map;d.length=0;let f=(s.areaTint||s.areaLabels)&&s.visible.area,g=f?new Map:null,y=s.areaLabels&&s.visible.area&&c.zoom>=10?new Map:null,x=(k,C,A,F,R,Z,te,G)=>{for(let ie=0;ie<F.length;ie++){let ee=F[ie],ae=Pi(l,ee.path),Le=Dt(ee,ae);if(Le==="area"){if(G&&f&&zt(ee,s,ae)){let ne=(A-1)*e.width+(C-1);if(g.set(ne,ee.path),y&&!jr(ee.path)){let K=y.get(ee.path);K||(K={sx:0,sy:0,count:0},y.set(ee.path,K)),K.sx+=C,K.sy+=A,K.count++}}continue}if(te&&Le==="turf"&&Vs(ee.path)||!zt(ee,s,ae))continue;p.has(ee)||p.set(ee,this._atlas.resolveVisual(ee));let oe=p.get(ee);if(oe){if(oe.color[3]<=.002)continue;let ne=this.resolveSmoothedSprites(k,C,A,ee,oe),K=Z?Vr(oe.color,Z):oe.color,H=!1;for(let q=0;q<ne.length;q++){let $=ne[q];$.sprite&&(H=!0,d.push({zOffset:R,plane:oe.plane,layer:oe.layer,y:A,stackIndex:ie,x:C,widthPx:$.sprite.width,heightPx:$.sprite.height,pixelOffX:oe.pixelX+$.dx,pixelOffY:oe.pixelY+$.dy,sprite:$.sprite,matrix:oe.matrix,color:K}))}if(!H){let q=Or(Le),$=zn(Le,ee.path);d.push({zOffset:R,plane:oe.plane,layer:oe.layer,y:A,stackIndex:ie,x:C,widthPx:q.w,heightPx:q.h,pixelOffX:q.ox,pixelOffY:q.oy,color:Z?Vr($,Z):$})}}else{let ne=Or(Le),K=zn(Le,ee.path);d.push({zOffset:R,plane:ae?.plane??0,layer:ae?.layer??Bs(Le),y:A,stackIndex:ie,x:C,widthPx:ne.w,heightPx:ne.h,pixelOffX:ne.ox,pixelOffY:ne.oy,color:Z?Vr(K,Z):K})}}},M=!!(t.multiZPreview&&e.z>1&&typeof e.hasZLoaded=="function"),m=e.z-1,P=e.z-2,S=M&&e.hasZLoaded(m),w=M&&P>=1&&e.hasZLoaded(P),T=S?{width:e.width,height:e.height,z:m,revision:e.revision,getStack:(k,C)=>e.getStack(k,C,m)}:null,_=w?{width:e.width,height:e.height,z:P,revision:e.revision,getStack:(k,C)=>e.getStack(k,C,P)}:null;for(let k=r;k<=o;k++)for(let C=i;C<=n;C++){let A=e.getStack(C,k);if(!A||A.length===0)continue;let F=!1;if(S&&zs(A)){let R=e.getStack(C,k,m);if(R&&R.length>0){F=!0;let Z=!1;if(w&&zs(R)){let te=e.getStack(C,k,P);te&&te.length>0&&(Z=!0,x(_,C,k,te,-2,Pc,!1,!1))}x(T,C,k,R,-1,Mc,Z,!1)}}x(e,C,k,A,0,null,F,!0)}return d.sort((k,C)=>k.zOffset-C.zOffset||k.plane-C.plane||k.layer-C.layer||C.y-k.y||k.stackIndex-C.stackIndex),{areaGrid:g,areaCentroids:y}}renderWebGL2(e,t){let i=this.gl,{opts:n,tilePx:r,iconScale:o,backingW:s,backingH:c}=t,{camera:l}=n;i.viewport(0,0,s,c),n.lightTheme?i.clearColor(.84,.88,.93,1):i.clearColor(.03,.06,.11,1),i.clear(i.COLOR_BUFFER_BIT),i.useProgram(this.program),i.bindVertexArray(this.vao),i.uniform4f(this.uCamera,l.x,l.y,r,o),i.uniform2f(this.uViewport,s,c),this.currentLinearFilter=r<12,this.instanceCount=0,this.batchTextures.length=0;for(let d=0;d<e.length;d++){let p=e[d];if(p.sprite){let f=p.matrix?this.variant(p.sprite,p.matrix):p.sprite;this.pushGLSprite(p.x,p.y,p.widthPx,p.heightPx,p.pixelOffX,p.pixelOffY,f,p.color)}else this.pushGLSolid(p.x,p.y,p.widthPx,p.heightPx,p.pixelOffX,p.pixelOffY,p.color)}this.emitOverlays(t,{solid:(d,p,f,g,y,x,M)=>this.pushGLSolid(d,p,f,g,y,x,M),sprite:(d,p,f,g,y,x,M,m)=>this.pushGLSprite(d,p,f,g,y,x,M,m)}),this.flushGLBatch(),i.bindVertexArray(null)}variant(e,t){let i=this.spriteIds.get(e);i===void 0&&this.spriteIds.set(e,i=++this.nextSpriteId);let n=i+":"+t.join(","),r=this.variants.get(n);if(r)return r;let{sw:o,sh:s}=e,c=o*s,l=4*1024*1024;if(c<=0||c>l)return e;let d=this._canvas.ownerDocument?.createElement("canvas");if(!d)return e;d.width=o,d.height=s;let p=d.getContext("2d",{willReadFrequently:!0});if(!p)return e;p.drawImage(e.source,e.sx,e.sy,o,s,0,0,o,s);let f=p.getImageData(0,0,o,s);for(Ca(f.data,t),p.putImageData(f,0,0);this.variants.size>=512||this.variantPixels+c>l;){let y=this.variants.keys().next().value,x=this.variants.get(y);this.deleteTextureForSource(x.source),this.variants.delete(y),this.variantPixels-=x.sw*x.sh}let g={source:d,sx:0,sy:0,sw:o,sh:s,width:e.width,height:e.height};return this.variants.set(n,g),this.variantPixels+=c,g}drawTintedCanvas2D(e,t,i,n,r,o,s){let[c,l,d,p]=i;if(p<=.002)return;if(c!==1||l!==1||d!==1){let g=this.lastTint;if(g?.sprite===t&&g.r===c&&g.g===l&&g.b===d)t=g.result;else{let y=this.variant(t,[c,0,0,0,0,l,0,0,0,0,d,0,0,0,0,1,0,0,0,0]);this.lastTint={sprite:t,r:c,g:l,b:d,result:y},t=y}}let f=e.globalAlpha;e.globalAlpha=p,e.drawImage(t.source,t.sx,t.sy,t.sw,t.sh,n,r,o,s),e.globalAlpha=f}renderCanvas2D(e,t){let i=this.ctx2d,{opts:n,tilePx:r,iconScale:o,backingW:s,backingH:c}=t,{camera:l}=n;i.save(),i.imageSmoothingEnabled=r<12,i.fillStyle=n.lightTheme?"#d6e0ed":"#08101c",i.fillRect(0,0,s,c);let d=(f,g,y,x,M,m,P)=>{if(P[3]<=.002)return;let S=s*.5+(f-l.x-.5)*r,w=c*.5+(l.y-g+.5)*r,T=y*o,_=x*o,k=S+M*o,C=w-m*o-_;i.fillStyle=Ds(P),i.fillRect(k,C,T,_)},p=(f,g,y,x,M,m,P,S)=>{let w=s*.5+(f-l.x-.5)*r,T=c*.5+(l.y-g+.5)*r,_=y*o,k=x*o,C=w+M*o,A=T-m*o-k,F=Math.round(C),R=Math.round(A);this.drawTintedCanvas2D(i,P,S,F,R,Math.round(C+_)-F,Math.round(A+k)-R)};for(let f=0;f<e.length;f++){let g=e[f];if(g.sprite){let y=g.matrix?this.variant(g.sprite,g.matrix):g.sprite;p(g.x,g.y,g.widthPx,g.heightPx,g.pixelOffX,g.pixelOffY,y,g.color)}else d(g.x,g.y,g.widthPx,g.heightPx,g.pixelOffX,g.pixelOffY,g.color)}this.emitOverlays(t,{solid:d,sprite:p}),i.restore()}emitOverlays(e,t){let{source:i,opts:n,minX:r,maxX:o,minY:s,maxY:c,iconScale:l,dpr:d,areaGrid:p,areaCentroids:f}=e,{camera:g,filter:y}=n,x=d/Math.max(.01,l),M=1/Math.max(.01,l),m=(S,w,T,_,k,C)=>{let A=T*32,F=_*32,R=k;t.solid(S,w,A,R,0,0,C),t.solid(S,w,A,R,0,F-R,C),t.solid(S,w,R,F,0,0,C),t.solid(S,w,R,F,A-R,0,C)},P=(S,w,T,_,k,C,A)=>{let F=T*32,R=_*32,Z=k,te=C*2;for(let G=0;G<F;G+=te){let ie=Math.min(C,F-G);t.solid(S,w,ie,Z,G,0,A),t.solid(S,w,ie,Z,G,R-Z,A)}for(let G=0;G<R;G+=te){let ie=Math.min(C,R-G);t.solid(S,w,Z,ie,0,G,A),t.solid(S,w,Z,ie,F-Z,G,A)}};if(y.areaTint&&p&&p.size>0){let S=Math.max(1.5*x,1.5);for(let[w,T]of p){let _=w%i.width+1,k=Math.floor(w/i.width)+1,C=jr(T);if(t.solid(_,k,32,32,0,0,Ti(T,C?.08:.26)),!C){let A=Ti(T,.85),F=k<i.height&&p.get(w+i.width)===T,R=k>1&&p.get(w-i.width)===T,Z=_<i.width&&p.get(w+1)===T,te=_>1&&p.get(w-1)===T;F||t.solid(_,k,32,S,0,32-S,A),R||t.solid(_,k,32,S,0,0,A),Z||t.solid(_,k,S,32,32-S,0,A),te||t.solid(_,k,S,32,0,0,A)}}}if(n.grid&&g.zoom>=8&&r<=o&&s<=c){let S=n.lightTheme?[.12,.18,.28,.18]:[.62,.9,1,.16],w=M,T=(o-r+1)*32,_=(c-s+1)*32;for(let k=r;k<=o+1;k++)t.solid(k,s,w,_,0,0,S);for(let k=s;k<=c+1;k++)t.solid(r,k,T,w,0,0,S)}if(i.width>0&&i.height>0&&m(1,1,i.width,i.height,Math.max(1.5*x,1),[.36,.74,.94,.56]),i.diffTiles&&i.diffTiles.size>0){let S=Math.max(1.5*x,1.5);for(let w of i.diffTiles){let T=w%i.width+1,_=Math.floor(w/i.width)+1;T<r||T>o||_<s||_>c||(t.solid(T,_,32,32,0,0,[.14,.88,.78,.26]),m(T,_,1,1,S,[.32,.98,.88,.88]))}}if(i.searchHighlights&&i.searchHighlights.size>0){let S=Math.max(2*x,2);for(let w of i.searchHighlights){let T=w%i.width+1,_=Math.floor(w/i.width)+1;T<r||T>o||_<s||_>c||(t.solid(T,_,32,32,0,0,[.96,.28,.86,.28]),m(T,_,1,1,S,[1,.84,.24,.96]))}}if(i.lintHighlights&&i.lintHighlights.size>0){let S=Math.max(1.5*x,1.5);for(let[w,T]of i.lintHighlights){let _=w%i.width+1,k=Math.floor(w/i.width)+1;if(_<r||_>o||k<s||k>c)continue;let C=Cc(T);t.solid(_,k,32,32,0,0,[C[0],C[1],C[2],.2]),m(_,k,1,1,S,C),t.solid(_,k,9,9,22,22,[.04,.07,.12,.9]),t.solid(_,k,7,7,23,23,C)}}if(f&&f.size>0)for(let[S,w]of f){if(w.count===0)continue;let T=this.getAreaLabelTexture(S);if(!T)continue;let _=w.sx/w.count,k=w.sy/w.count,C=T.width*x,A=T.height*x,F={source:T.canvas,sx:0,sy:0,sw:T.width,sh:T.height,width:T.width,height:T.height,u0:0,v0:0,u1:1,v1:1};t.sprite(_,k,C,A,16-C*.5,16-A*.5,F,[1,1,1,.96])}if(n.ghost&&n.ghost.points.length>0&&this.emitGhostPreview(n.ghost,e,t,m),n.selection&&n.selection.width>0&&n.selection.height>0){let S=n.selection;t.solid(S.x,S.y,S.width*32,S.height*32,0,0,[.34,.8,1,.14]);let w=Math.max(3*x,2.5),T=Math.max(1.5*x,1.5);m(S.x,S.y,S.width,S.height,w,[.03,.08,.14,.85]),P(S.x,S.y,S.width,S.height,T,Math.max(6*x,4),[.46,.94,1,.98])}if(n.hover){let S=n.hover;if(S.x>=r&&S.x<=o&&S.y>=s&&S.y<=c){let w=Tc(S.color),T=Math.max(3*x,2.5),_=Math.max(1.5*x,1.5);m(S.x,S.y,1,1,T,[.03,.08,.14,.85]),m(S.x,S.y,1,1,_,w);let k=Math.max(4*x,4);t.solid(S.x,S.y,k,k,-k*.25,-k*.25,w),t.solid(S.x,S.y,k,k,32-k*.75,-k*.25,w),t.solid(S.x,S.y,k,k,-k*.25,32-k*.75,w),t.solid(S.x,S.y,k,k,32-k*.75,32-k*.75,w)}}i.player&&this.emitPlayerMarker(i.player,t)}emitGhostPreview(e,t,i,n){let{minX:r,maxX:o,minY:s,maxY:c,iconScale:l,dpr:d}=t,p=d/Math.max(.01,l),f=Math.max(1.5*p,1.5),g=e.valid?[.58,1,.72,.72]:[1,.44,.46,.72],y=e.valid?[.24,.94,.56,.2]:[.96,.24,.3,.26],x=e.valid?[.4,1,.66,.94]:[1,.44,.48,.96],M=(m,P,S)=>{if(m<r||m>o||P<s||P>c)return;let w=[];for(let T=0;T<S.length;T++){let _=S[T];if(_.kind==="area")continue;let k=this._atlas.resolveVisual(_);if(k){let R=this._atlas.getSprite(k);if(R){w.push({zOffset:0,plane:k.plane,layer:k.layer,y:P,stackIndex:T,x:m,widthPx:R.width,heightPx:R.height,pixelOffX:k.pixelX,pixelOffY:k.pixelY,sprite:R,matrix:k.matrix,color:[k.color[0]*g[0],k.color[1]*g[1],k.color[2]*g[2],k.color[3]*g[3]]});continue}}let C=Dt(_),A=Or(C),F=zn(C,_.path);w.push({zOffset:0,plane:k?.plane??0,layer:k?.layer??Bs(C),y:P,stackIndex:T,x:m,widthPx:A.w,heightPx:A.h,pixelOffX:A.ox,pixelOffY:A.oy,color:[F[0]*g[0],F[1]*g[1],F[2]*g[2],.65]})}w.sort((T,_)=>T.plane-_.plane||T.layer-_.layer||T.stackIndex-_.stackIndex);for(let T=0;T<w.length;T++){let _=w[T];if(_.sprite){let k=_.matrix?this.variant(_.sprite,_.matrix):_.sprite;i.sprite(_.x,_.y,_.widthPx,_.heightPx,_.pixelOffX,_.pixelOffY,k,_.color)}else i.solid(_.x,_.y,_.widthPx,_.heightPx,_.pixelOffX,_.pixelOffY,_.color)}};if(e.block&&e.block.width>0&&e.block.height>0){let{width:m,height:P,tiles:S}=e.block;for(let w of e.points){for(let T=0;T<P;T++)for(let _=0;_<m;_++){let k=S[T*m+_],C=w.x+_,A=w.y+T;C<r||C>o||A<s||A>c||(k&&k.length>0&&M(C,A,k),i.solid(C,A,32,32,0,0,y))}n(w.x,w.y,m,P,f*1.4,x)}return}for(let m of e.points)if(!(m.x<r||m.x>o||m.y<s||m.y>c)){if(e.mode==="erase"){i.solid(m.x,m.y,32,32,0,0,[.95,.24,.34,.34]);for(let P=0;P<6;P++){let S=6+P*3.2;i.solid(m.x,m.y,4,4,S,S,[1,.78,.74,.92]),i.solid(m.x,m.y,4,4,28-S,S,[1,.78,.74,.92])}n(m.x,m.y,1,1,f,[1,.45,.52,.95]);continue}e.prefabs&&e.prefabs.length>0&&M(m.x,m.y,e.prefabs),i.solid(m.x,m.y,32,32,0,0,y),n(m.x,m.y,1,1,f,x)}}emitPlayerMarker(e,t){let{x:i,y:n,dir:r}=e;t.solid(i,n,18,18,7,7,[.03,.09,.16,.92]),t.solid(i,n,12,12,10,10,[.24,.95,.88,.98]),t.solid(i,n,6,6,13,13,[1,.9,.42,1]);let o=0,s=0;r&1&&(s+=1),r&2&&(s-=1),r&4&&(o+=1),r&8&&(o-=1),o===0&&s===0&&(s=-1),t.solid(i,n,8,8,12+o*10,12+s*10,[.03,.09,.16,.95]),t.solid(i,n,6,6,13+o*10,13+s*10,[1,.86,.3,1])}renderMinimap(e,t,i,n,r){if(this.disposed||t.width<=0||t.height<=0)return;let o=e.getContext("2d");if(!o)return;let s=e.width||e.clientWidth||180,c=e.height||e.clientHeight||180;e.width!==s&&(e.width=s),e.height!==c&&(e.height=c);let l=!this.minimapCache||this.minimapCache.source!==t||this.minimapCache.width!==t.width||this.minimapCache.height!==t.height||this.minimapCache.z!==t.z||this.minimapCache.revision!==t.revision,d=[s,c,n,r,i.x,i.y,i.zoom,t.player?.x,t.player?.y].join(":");if(!l&&this.lastMinimap?.target===e&&this.lastMinimap.key===d)return;if(this.lastMinimap={target:e,key:d},l){let k=e.ownerDocument??this._canvas.ownerDocument,C=this.minimapCache?.canvas;if(!C&&k&&typeof k.createElement=="function"&&(C=k.createElement("canvas")),C){C.width=t.width,C.height=t.height;let A=C.getContext("2d");if(A&&typeof A.createImageData=="function"){let F=A.createImageData(t.width,t.height),R=F.data;for(let Z=1;Z<=t.height;Z++){let G=(t.height-Z)*t.width;for(let ie=1;ie<=t.width;ie++){let ee=$s(t.getStack(ie,Z)),ae=(G+(ie-1))*4;R[ae]=ee[0],R[ae+1]=ee[1],R[ae+2]=ee[2],R[ae+3]=ee[3]}}A.putImageData(F,0,0),this.minimapCache={source:t,canvas:C,width:t.width,height:t.height,z:t.z,revision:t.revision}}}}o.save(),o.fillStyle="#050b14",o.fillRect(0,0,s,c);let p=Math.min(s/t.width,c/t.height),f=t.width*p,g=t.height*p,y=(s-f)*.5,x=(c-g)*.5;if(o.imageSmoothingEnabled=!1,this.minimapCache)o.drawImage(this.minimapCache.canvas,y,x,f,g);else for(let k=1;k<=t.height;k++){let C=t.height-k;for(let A=1;A<=t.width;A++){let F=$s(t.getStack(A,k));o.fillStyle=`rgb(${F[0]},${F[1]},${F[2]})`,o.fillRect(y+(A-1)*p,x+C*p,Math.ceil(p),Math.ceil(p))}}if(o.strokeStyle="rgba(110, 199, 232, 0.35)",o.lineWidth=1,o.strokeRect(y+.5,x+.5,f-1,g-1),t.player){let k=y+(t.player.x-.5)*p,C=x+(t.height-t.player.y+.5)*p;o.fillStyle="#ffe066",o.fillRect(k-2,C-2,4,4)}let M=Math.max(1,i.zoom),m=Math.max(1,n/M),P=Math.max(1,r/M),S=y+(i.x-.5-m*.5)*p,w=x+(t.height-i.y+.5-P*.5)*p,T=m*p,_=P*p;o.fillStyle="rgba(92, 242, 255, 0.14)",o.fillRect(S,w,T,_),o.strokeStyle="#5cf2ff",o.lineWidth=1.5,o.strokeRect(S,w,T,_),o.restore()}dispose(){if(this.disposed)return;this.disposed=!0,this.unsubscribeEvict&&(this.unsubscribeEvict(),this.unsubscribeEvict=void 0),this.onContextLostBound&&typeof this._canvas.removeEventListener=="function"&&this._canvas.removeEventListener("webglcontextlost",this.onContextLostBound),this.onContextRestoredBound&&typeof this._canvas.removeEventListener=="function"&&this._canvas.removeEventListener("webglcontextrestored",this.onContextRestoredBound);let e=this.gl;if(e&&!e.isContextLost()){for(let t of this.textures.values())e.deleteTexture(t.tex);this.whiteTex&&e.deleteTexture(this.whiteTex),this.quadVbo&&e.deleteBuffer(this.quadVbo),this.instanceVbo&&e.deleteBuffer(this.instanceVbo),this.vao&&e.deleteVertexArray(this.vao),this.program&&e.deleteProgram(this.program)}this.textures.clear(),this.batchTextures.length=0,this.drawList.length=0,this.areaLabels.clear(),this.minimapCache=null,this.lastMinimap=void 0,this.unwatch?.(),this.sceneCache=void 0,this.variants.clear(),this.lastTint=void 0,this.gl=null,this.ctx2d=null,this.program=null,this.vao=null,this.quadVbo=null,this.instanceVbo=null,this.whiteTex=null}};var Lc=`station|曙光站|Dawn Station|曙光站|暁ステーション|새벽 기지|Станция «Заря»|Estación Aurora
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
dragPanelTip|拖动移动位置，双击复位|Drag to move, double-click to reset|拖曳移動位置，雙擊復位|ドラッグで移動、ダブルクリックで位置をリセット|드래그하여 이동, 더블클릭으로 위치 초기화|Перетащите для перемещения, двойной щелчок — сброс|Arrastra para mover, doble clic para restablecer`,_c=new Map(Lc.split(`
`).map(a=>{let[e,...t]=a.split("|");return[e,t]}));function h(a){let e=["zh-Hans","en","zh-Hant","ja","ko","ru","es"].indexOf(document.documentElement.lang),t=_c.get(a);return t?.[e]||t?.[e===2?0:1]||t?.[0]||Cn(a)}var Ec=30,Os=8,js="dmrun.world2.favorites",Hs="dmrun.world2.recent",Ns=60,Wn=["/turf","/obj","/mob","/area"];function Li(a,e,t,i){let n=a.width||24,r=a.getContext("2d");if(!r)return;if(r.clearRect(0,0,n,n),r.imageSmoothingEnabled=!1,e&&e.sw>0&&e.sh>0){let l=Math.min(n/e.sw,n/e.sh),d=Math.max(1,Math.round(e.sw*l)),p=Math.max(1,Math.round(e.sh*l)),f=Math.floor((n-d)/2),g=Math.floor((n-p)/2);try{r.drawImage(e.source,e.sx,e.sy,e.sw,e.sh,f,g,d,p);return}catch{}}let o=i?.kind??Ke(t),s=o==="area"?en(t,.55):o==="turf"?t.includes("wall")||t.includes("closed")?"#4a5c72":t.includes("space")?"#0b1424":"#2f4a5c":o==="mob"?"#7b4e8d":t.includes("cable")?"#d9822b":t.includes("pipe")||t.includes("atmospherics")?"#3694c9":t.includes("door")||t.includes("airlock")?"#4ca89b":"#3d5e7a";r.fillStyle=s,r.fillRect(2,2,n-4,n-4),r.strokeStyle="rgba(255,255,255,0.22)",r.lineWidth=1,r.strokeRect(2.5,2.5,n-5,n-5);let c=o==="turf"?"T":o==="obj"?"O":o==="mob"?"M":o==="area"?"A":"?";r.fillStyle="rgba(255,255,255,0.85)",r.font=`600 ${Math.max(9,Math.round(n*.45))}px ui-monospace, monospace`,r.textAlign="center",r.textBaseline="middle",r.fillText(c,n/2,n/2+.5)}function Zs(a){try{let e=localStorage.getItem(a);if(!e)return[];let t=JSON.parse(e);return Array.isArray(t)?t.filter(i=>typeof i=="string"):[]}catch{return[]}}function Ws(a,e){try{localStorage.setItem(a,JSON.stringify(Array.from(e)))}catch{}}var Fn=class{constructor(e,t,i,n){this.atlas=e;this.callbacks=t;this.look=n;this.rowHeight=n?.rowHeight??Ec,this.searchInput=de("","search"),this.searchInput.className="wb-tree-search",this.searchInput.placeholder=h("treeSearchPlaceholder"),this.searchInput.setAttribute("aria-label",h("treeSearchPlaceholder")),this.searchInput.spellcheck=!1,this.countLabel=u("span","wb-tree-count mono","0"),this.pillsRow=u("div","wb-tree-pills"),this.buildPills(),this.spacer=u("div","wb-tree-spacer"),this.content=u("div","wb-tree-items"),this.spacer.append(this.content),this.viewport=u("div","wb-tree-viewport",this.spacer),this.viewport.setAttribute("role","tree");let r=u("div","wb-tree-search-wrap",this.searchInput,this.countLabel);this.root=u("div","wb-tree-panel",r,this.pillsRow,this.viewport),this.searchInput.addEventListener("input",()=>{clearTimeout(this.searchTimer),this.searchTimer=window.setTimeout(()=>{this.query=this.searchInput.value.trim().toLowerCase(),this.recomputeVisible(),this.viewport.scrollTop=0,this.renderVisible()},90)},{signal:i}),this.viewport.addEventListener("scroll",()=>{this.scrollRaf||(this.scrollRaf=requestAnimationFrame(()=>{this.scrollRaf=0,this.renderVisible()}))},{passive:!0,signal:i});let o=new ResizeObserver(()=>this.renderVisible());o.observe(this.viewport),this.unwatchAtlas=this.atlas.watch(()=>{this.thumbRaf||(this.thumbRaf=requestAnimationFrame(()=>{this.thumbRaf=0,this.refreshVisibleThumbs()}))}),i.addEventListener("abort",()=>{clearTimeout(this.searchTimer),cancelAnimationFrame(this.scrollRaf),cancelAnimationFrame(this.thumbRaf),o.disconnect(),this.unwatchAtlas()},{once:!0})}atlas;callbacks;look;root;searchInput;countLabel;pillsRow;viewport;spacer;content;index;fallbackPaths=new Set;nodeMap=new Map;rootNodes=[];expanded=new Set(Wn);favorites=new Set(Zs(js));recent=Zs(Hs);category="all";query="";activePath="";rows=[];rowHeight;below=new WeakMap;scrollRaf=0;thumbRaf=0;searchTimer=0;unwatchAtlas;buildPills(){let e=[["all",h("catAll")],["turf","Turf"],["obj","Obj"],["mob","Mob"],["area","Area"],["favorites",h("catFavorites")],["recent",h("catRecent")]];this.pillsRow.replaceChildren(...e.map(([t,i])=>{let n=this.look&&(t==="favorites"||t==="recent")?this.look.mark(t):i,r=u("button","wb-pill",n);return n!==i&&(r.title=i),r.type="button",r.dataset.cat=t,r.setAttribute("aria-pressed",String(this.category===t)),r.onclick=()=>{this.category=t;for(let o of this.pillsRow.querySelectorAll("button"))o.setAttribute("aria-pressed",String(o.dataset.cat===t));this.recomputeVisible(),this.viewport.scrollTop=0,this.renderVisible()},r}))}setData(e,t){this.index=e,this.fallbackPaths=new Set(t),this.rebuildTree(),this.refreshLocale(),this.recomputeVisible(),this.renderVisible()}refreshLocale(){this.look&&(this.buildPills(),this.searchInput.placeholder=this.look.placeholder(this.index?.type_count??this.nodeMap.size),this.searchInput.setAttribute("aria-label",this.searchInput.placeholder))}find(e,t){let i=e.toLowerCase().split(/\s+/).filter(Boolean),n=i.at(-1)??"";return[...this.nodeMap.values()].filter(r=>i.every(o=>r.searchHaystack.includes(o))).map(r=>({node:r,rank:r.segment===n?0:r.segment.startsWith(n)?1:2})).sort((r,o)=>r.rank-o.rank||r.node.path.length-o.node.path.length).slice(0,t).map(({node:r})=>({path:r.path,name:r.meta?.name}))}recentPaths(){return this.recent.filter(e=>this.nodeMap.has(e))}isFavorite(e){return this.favorites.has(e)}toggleFavorite(e){this.favorites.has(e)?this.favorites.delete(e):this.favorites.add(e),Ws(js,this.favorites),this.category==="favorites"&&this.recomputeVisible(),this.renderVisible()}setActivePath(e,t=!1){if(this.activePath=e,t&&e){let i=this.recent.indexOf(e);i>=0&&this.recent.splice(i,1),this.recent.unshift(e),this.recent.length>Ns&&(this.recent.length=Ns),Ws(Hs,this.recent),this.category==="recent"&&this.recomputeVisible()}this.renderVisible()}revealPath(e){this.activePath=e;let t=this.nodeMap.get(e);if(!t)return;let i=t.parentPath;for(;i;)this.expanded.add(i),i=this.nodeMap.get(i)?.parentPath??null;let n=()=>this.rows.findIndex(o=>o.node.path===e),r=n();if(r<0){this.query="",this.searchInput.value="",this.category="all";for(let o of this.pillsRow.querySelectorAll("button"))o.setAttribute("aria-pressed",String(o.dataset.cat==="all"));this.recomputeVisible(),r=n()}else this.recomputeVisible(),r=n();if(r>=0){let o=Math.max(0,r*this.rowHeight-this.viewport.clientHeight/2+this.rowHeight/2);this.viewport.scrollTop=o}this.renderVisible()}rebuildTree(){this.nodeMap.clear();let e=new Set(Wn);if(this.index?.types)for(let i of Object.keys(this.index.types))i.startsWith("/")&&e.add(i);for(let i of this.fallbackPaths)i.startsWith("/")&&e.add(i);let t=i=>{let n=this.nodeMap.get(i);if(n)return n;let r=this.index?.types[i],o=r?.kind??Ke(i),s=i.lastIndexOf("/"),c=s>=0?i.slice(s+1):i,l=null;Wn.includes(i)||(r?.parent&&r.parent.startsWith("/")&&r.parent!==i?l=r.parent:s>0&&(l=i.slice(0,s)));let d=(i+(r?.name?" "+r.name:"")+(r?.desc?" "+r.desc:"")).toLowerCase(),p={path:i,segment:c||i,kind:o,parentPath:l,meta:r,children:[],searchHaystack:d};return this.nodeMap.set(i,p),l&&t(l).children.push(p),p};for(let i of e)(i==="/turf"||i.startsWith("/turf/")||i==="/obj"||i.startsWith("/obj/")||i==="/mob"||i.startsWith("/mob/")||i==="/area"||i.startsWith("/area/"))&&t(i);for(let i of this.nodeMap.values())i.children.length>1&&i.children.sort((n,r)=>n.segment.localeCompare(r.segment));if(this.rootNodes=Wn.map(i=>this.nodeMap.get(i)).filter(i=>!!i),this.nodeMap.size<120)for(let i of this.rootNodes){this.expanded.add(i.path);for(let n of i.children)this.expanded.add(n.path)}}recomputeVisible(){let e=[],t=this.query;if(this.category==="favorites"){let i=Array.from(this.favorites).map(n=>this.nodeMap.get(n)).filter(n=>!!n&&(!t||n.searchHaystack.includes(t))).sort((n,r)=>n.path.localeCompare(r.path));for(let n of i)e.push({node:n,depth:0,hasChildren:!1,expanded:!1,flatMode:!0})}else if(this.category==="recent")for(let i of this.recent){let n=this.nodeMap.get(i);n&&(t&&!n.searchHaystack.includes(t)||e.push({node:n,depth:0,hasChildren:!1,expanded:!1,flatMode:!0}))}else if(t){let i=t.split(/\s+/).filter(Boolean),n=[];for(let r of this.nodeMap.values()){if(this.category!=="all"&&r.kind!==this.category)continue;let o=!0;for(let l=0;l<i.length;l++)if(!r.searchHaystack.includes(i[l])){o=!1;break}if(!o)continue;let s=0,c=r.segment.toLowerCase();c===t?s+=100:c.startsWith(t)?s+=60:c.includes(t)&&(s+=30),r.meta?.name?.toLowerCase().includes(t)&&(s+=20),this.favorites.has(r.path)&&(s+=15),n.push({node:r,score:s})}n.sort((r,o)=>o.score-r.score||r.node.path.length-o.node.path.length||r.node.path.localeCompare(o.node.path));for(let r=0;r<n.length;r++)e.push({node:n[r].node,depth:0,hasChildren:!1,expanded:!1,flatMode:!0})}else{let i=this.category==="all"?this.rootNodes:this.rootNodes.filter(r=>r.kind===this.category),n=(r,o)=>{let s=r.children.length>0,c=this.expanded.has(r.path);if(e.push({node:r,depth:o,hasChildren:s,expanded:c,flatMode:!1}),s&&c)for(let l=0;l<r.children.length;l++)n(r.children[l],o+1)};for(let r of i)n(r,0)}this.rows=e,this.countLabel.textContent=String(e.length),this.spacer.style.height=`${e.length*this.rowHeight}px`}renderVisible(){let e=this.rows.length;if(e===0){this.content.style.transform="translateY(0px)",this.content.replaceChildren(u("div","wb-tree-empty muted",h("noMatchingTypes")));return}let t=this.viewport.clientHeight||420,i=this.viewport.scrollTop,n=Math.max(0,Math.floor(i/this.rowHeight)-Os),r=Math.min(e,Math.ceil((i+t)/this.rowHeight)+Os);this.content.style.transform=`translateY(${n*this.rowHeight}px)`;let o=document.createDocumentFragment();for(let s=n;s<r;s++){let c=this.rows[s],{node:l}=c,d=u("div","wb-tree-row");if(d.setAttribute("role","treeitem"),d.dataset.path=l.path,d.dataset.kind=l.kind,l.path===this.activePath&&d.classList.add("is-selected"),d.style.height=`${this.rowHeight}px`,d.style.paddingInlineStart=`${c.flatMode?6:c.depth*13+4}px`,d.title=l.meta?.name?`${l.meta.name}
${l.path}${l.meta.desc?`
`+l.meta.desc:""}`:l.path,d.draggable=!0,d.addEventListener("dragstart",m=>{m.dataTransfer?.setData("application/x-dmrun-prefab",JSON.stringify({path:l.path})),m.dataTransfer?.setData("text/plain",l.path)}),!c.flatMode){let m=u("button","wb-tree-twisty",c.hasChildren?this.look?this.look.mark(c.expanded?"open":"closed"):c.expanded?"▾":"▸":"");m.type="button",m.tabIndex=-1,c.hasChildren||(m.style.visibility="hidden"),m.onclick=P=>{P.stopPropagation(),this.expanded.has(l.path)?this.expanded.delete(l.path):this.expanded.add(l.path),this.recomputeVisible(),this.renderVisible()},d.append(m)}let p=u("canvas","wb-tree-thumb");p.width=24,p.height=24,p.dataset.thumbPath=l.path,this.drawThumb(p,l.path,l.meta);let f=u("div","wb-tree-label"),g=u("span","wb-tree-name",(c.flatMode,l.segment));if(f.append(g),c.flatMode){let m=u("span","wb-tree-sub mono",l.path);f.append(m)}else if(l.meta?.name&&l.meta.name.toLowerCase()!==l.segment.toLowerCase()){let m=u("span","wb-tree-sub",l.meta.name);f.append(m)}let y=this.favorites.has(l.path),x=u("button","wb-tree-act"+(y?" is-fav":""),this.look?.mark("star")??(y?"★":"☆"));x.type="button",x.tabIndex=-1,x.title=h("toggleFavorite"),x.onclick=m=>{m.stopPropagation(),this.toggleFavorite(l.path)};let M=u("button","wb-tree-act",this.look?.mark("pin")??"+");M.type="button",M.tabIndex=-1,M.title=h("pinHotbar"),M.onclick=m=>{m.stopPropagation(),this.callbacks.onPinToHotbar(l.path)},d.onclick=()=>{this.setActivePath(l.path,!0),this.callbacks.onSelect(l.path)},d.ondblclick=()=>{!c.flatMode&&c.hasChildren&&(this.expanded.has(l.path)?this.expanded.delete(l.path):this.expanded.add(l.path),this.recomputeVisible(),this.renderVisible())},d.append(p,f),this.look&&!c.flatMode&&c.hasChildren&&!c.expanded&&d.append(u("span","dk-count",this.countBelow(l))),d.append(x,M),o.append(d)}this.content.replaceChildren(o)}refreshVisibleThumbs(){let e=this.content.querySelectorAll("canvas[data-thumb-path]");for(let t of e){let i=t.dataset.thumbPath;i&&this.drawThumb(t,i,this.index?.types[i])}}drawThumb(e,t,i){let n=this.atlas.getTypeThumbnail(t);this.look?this.look.thumb(e,n):Li(e,n,t,i)}countBelow(e){let t=this.below.get(e);return t===void 0&&(t=e.children.reduce((i,n)=>i+1+this.countBelow(n),0),this.below.set(e,t)),t}};var Ac=[[9,"↖","NW (9)"],[1,"↑","N (1)"],[5,"↗","NE (5)"],[8,"←","W (8)"],null,[4,"→","E (4)"],[10,"↙","SW (10)"],[2,"↓","S (2)"],[6,"↘","SE (6)"]];function Us(a){let e=a.trim();return e.length>=2&&e.startsWith('"')&&e.endsWith('"')?e.slice(1,-1):e}function ln(a){let e=a.trim();return e==="null"?"null":e.startsWith('"')&&e.endsWith('"')?e:`"${e.replace(/\\/g,"\\\\").replace(/"/g,'\\"')}"`}function Ic(a){if(!a)return"#ffffff";let e=Us(a).trim();return/^#[0-9a-fA-F]{6}$/.test(e)?e.toLowerCase():/^#[0-9a-fA-F]{3}$/.test(e)?("#"+e[1]+e[1]+e[2]+e[2]+e[3]+e[3]).toLowerCase():/^#[0-9a-fA-F]{8}$/.test(e)?e.slice(0,7).toLowerCase():"#ffffff"}function Fs(a,e){let t=[{name:"name",default:e?.name?ln(e.name):'""',declared_on:"/atom",val_type:"text"},{name:"desc",default:e?.desc?ln(e.desc):"null",declared_on:"/atom",val_type:"text"},{name:"icon",default:e?.icon?`'${e.icon}'`:"null",declared_on:"/atom",val_type:"resource"},{name:"icon_state",default:e?.icon_state?ln(e.icon_state):'""',declared_on:"/atom",val_type:"text"},{name:"dir",default:String(e?.dir??2),declared_on:"/atom",val_type:"dir"},{name:"color",default:e?.color?ln(e.color):"null",declared_on:"/atom",val_type:"color"},{name:"alpha",default:String(e?.alpha??255),declared_on:"/atom",val_type:"number"},{name:"layer",default:String(e?.layer??2),declared_on:"/atom",val_type:"number"},{name:"plane",default:String(e?.plane??0),declared_on:"/atom",val_type:"number"},{name:"pixel_x",default:String(e?.pixel_x??0),declared_on:"/atom",val_type:"number"},{name:"pixel_y",default:String(e?.pixel_y??0),declared_on:"/atom",val_type:"number"},{name:"density",default:e?.density?"1":"0",declared_on:"/atom",val_type:"bool"},{name:"opacity",default:e?.opacity?"1":"0",declared_on:"/atom",val_type:"bool"},{name:"invisibility",default:String(e?.invisibility??0),declared_on:"/atom",val_type:"number"}];return(a.includes("atmospherics")||e?.piping_layer!=null)&&t.push({name:"piping_layer",default:String(e?.piping_layer??2),declared_on:"/obj/machinery/atmospherics",val_type:"number"}),t}var Un=class{constructor(e,t,i){this.atlas=e;this.cb=t;this.signal=i;this.headerEl=u("div","wb-insp-head"),this.stackSection=u("div","wb-insp-stack"),this.varSection=u("div","wb-insp-vars"),this.root=u("div","wb-insp-panel",this.headerEl,this.stackSection,this.varSection),this.unwatchAtlas=this.atlas.watch(()=>{this.thumbRaf||(this.thumbRaf=requestAnimationFrame(()=>{this.thumbRaf=0,this.refreshThumbs()}))}),i.addEventListener("abort",()=>{cancelAnimationFrame(this.thumbRaf),this.unwatchAtlas()},{once:!0})}atlas;cb;signal;root;headerEl;stackSection;varSection;tile=null;selectedStackIdx=0;varFilter="";typeVarsCache=new Map;inflightVars=new Map;unwatchAtlas;thumbRaf=0;datalistSeq=0;clearTypeVarsCache(){this.typeVarsCache.clear(),this.inflightVars.clear()}setTile(e){let t=!this.tile||!e||this.tile.x!==e.x||this.tile.y!==e.y;this.tile=e?{x:e.x,y:e.y}:null,t&&(this.selectedStackIdx=0),this.render()}refresh(){this.render()}async ensureTypeVars(e){let t=this.typeVarsCache.get(e);if(t)return t;let i=this.inflightVars.get(e);if(i)return i;let n=this.cb.getIndex(),r=n?.types[e],o=(async()=>{if(!W.demo)try{let c=await W.request("atelier/project/types-vars",{method:"POST",body:{paths:[e],...n?.dme?{dme:n.dme}:{}},signal:this.signal}),l;if(c&&"vars"in c&&Array.isArray(c.vars)?l=c.vars:c&&"types"in c&&c.types&&c.types[e]?.vars&&(l=c.types[e].vars),l&&l.length>0)return this.typeVarsCache.set(e,l),l}catch{}let s=Fs(e,r);return this.typeVarsCache.set(e,s),s})();this.inflightVars.set(e,o);try{return await o}finally{this.inflightVars.delete(e)}}getDefaultsMap(e){let t=this.typeVarsCache.get(e);if(!t)return;let i={};for(let n of t)i[n.name]=n.default;return i}render(){let e=this.cb.getDoc();if(!this.tile||!e.contains(this.tile.x,this.tile.y)){this.headerEl.replaceChildren(u("div","wb-insp-title",u("strong","",h("tileInspector"))),Ie(h("selectTileHint"))),this.stackSection.replaceChildren(),this.varSection.replaceChildren();return}let{x:t,y:i}=this.tile,n=e.getStack(t,i),r=n?.find(d=>d.kind==="area"),o=e.diffTiles.has(e.tileIndex(t,i)),s=r?u("span","wb-area-badge mono",r.path.split("/").slice(-2).join("/")):null;s&&r&&(s.title=r.path,s.style.borderColor=en(r.path,.8),s.style.background=en(r.path,.2));let c=u("button","wb-mini-btn",h("stamp"));c.type="button",c.title=h("stamp")+" (Shift+Alt+Click)",c.onclick=()=>this.cb.onCopyTileStamp(t,i);let l=u("button","wb-mini-btn",h("sanitizeTile"));if(l.type="button",l.title=h("sanitizeTileTip"),l.onclick=async()=>{if(!n)return;await Promise.all(n.map(p=>this.ensureTypeVars(p.path)));let d=e.sanitizeTile(t,i,p=>this.getDefaultsMap(p));d>0?(this.cb.onMutated(),O(h("sanitizedCount").replace("{n}",String(d)))):O(h("sanitizeNone"))},this.headerEl.replaceChildren(u("div","wb-insp-head-top",u("strong","",h("tileInspector")),wt(`(${t}, ${i}, Z${e.z})`),o?u("span","wb-dirty-pill",h("editedBadge")):null),u("div","wb-insp-head-meta",s,c,l)),!n||n.length===0){this.stackSection.replaceChildren(Ie(h("hole"))),this.varSection.replaceChildren();return}this.selectedStackIdx>=n.length&&(this.selectedStackIdx=Math.max(0,n.length-1)),this.renderStackList(t,i,n),this.renderVarEditor(t,i,n,this.selectedStackIdx)}renderStackList(e,t,i){let n=this.cb.getDoc(),r=this.cb.getFilter(),o=this.cb.getIndex(),s=u("button","wb-mini-btn primary-ghost","+ "+h("addAtom"));s.type="button",s.title=h("addAtomTip"),s.onclick=()=>{let p=this.cb.getActiveBrush();if(n.addStackItem(e,t,p)){let f=n.getStack(e,t);if(f){let g=f.findIndex(y=>y.path===p.path);g>=0&&(this.selectedStackIdx=g)}this.cb.onMutated()}};let c=de("","text");c.className="wb-insp-add-input mono",c.placeholder="/obj/...",c.spellcheck=!1,c.onkeydown=p=>{if(p.key==="Enter"){let f=c.value.trim();f.startsWith("/")&&n.addStackItem(e,t,D(f))&&(c.value="",this.cb.onMutated())}};let l=u("div","wb-stack-list"),d=[];for(let p=i.length-1;p>=0;p--)i[p].kind!=="turf"&&i[p].kind!=="area"&&d.push(p);for(let p=0;p<i.length;p++)i[p].kind==="turf"&&d.push(p);for(let p=0;p<i.length;p++)i[p].kind==="area"&&d.push(p);for(let p of d){let f=i[p],g=o?.types[f.path],y=zt(f,r,g),x=Xt(f,r,g),M=p===this.selectedStackIdx,m=u("div","wb-stack-item"+(M?" is-selected":"")+(y?"":" is-hidden"));m.dataset.kind=f.kind;let P=u("canvas","wb-stack-thumb");P.width=24,P.height=24,P.dataset.stackIdx=String(p);let S=this.atlas.resolveVisual(f),w=S?this.atlas.getSprite(S):this.atlas.getTypeThumbnail(f.path);Li(P,w,f.path,g);let T=f.path.slice(f.path.lastIndexOf("/")+1)||f.path,_=f.vars.length,k=u("div","wb-stack-info",u("div","wb-stack-name",u("span","wb-kind-tag",f.kind.slice(0,1).toUpperCase()),u("span","",g?.name||T),_>0?u("span","wb-var-count mono",`${_}v`):null,y?null:u("span","wb-vis-tag",h("hiddenTag")),x?u("span","wb-vis-tag","🔒"):null),u("div","wb-stack-path mono",f.path));k.title=f.path;let C=u("div","wb-stack-acts"),A=u("button","wb-icon-mini","◎");A.type="button",A.title=h("pickAsBrush"),A.onclick=G=>{G.stopPropagation(),this.cb.onPickPrefab(f)};let F=u("button","wb-icon-mini","↑");F.type="button",F.title=h("moveUp"),F.disabled=p>=i.length-1||f.kind==="turf"||f.kind==="area",F.onclick=G=>{G.stopPropagation(),n.reorderStack(e,t,p,p+1)&&(this.selectedStackIdx=p+1,this.cb.onMutated())};let R=u("button","wb-icon-mini","↓");R.type="button",R.title=h("moveDown"),R.disabled=p<=0||f.kind==="turf"||f.kind==="area",R.onclick=G=>{G.stopPropagation(),n.reorderStack(e,t,p,p-1)&&(this.selectedStackIdx=p-1,this.cb.onMutated())};let Z=u("button","wb-icon-mini","⧉");Z.type="button",Z.title=h("duplicateAtom"),Z.disabled=f.kind==="turf"||f.kind==="area",Z.onclick=G=>{G.stopPropagation(),n.duplicateStackItem(e,t,p)&&(this.selectedStackIdx=p+1,this.cb.onMutated())};let te=u("button","wb-icon-mini danger","×");te.type="button",te.title=h("remove"),te.disabled=f.kind==="turf"&&i.filter(G=>G.kind==="turf").length<=1||f.kind==="area"&&i.filter(G=>G.kind==="area").length<=1,te.onclick=G=>{G.stopPropagation(),n.deleteStackItem(e,t,p)&&(this.selectedStackIdx=Math.max(0,Math.min(this.selectedStackIdx,i.length-2)),this.cb.onMutated())},C.append(A,F,R,Z,te),m.append(P,k,C),m.onclick=()=>{this.selectedStackIdx=p,this.render()},l.append(m)}this.stackSection.replaceChildren(u("div","wb-section-bar",u("h3","",`${h("tileStack")} (${i.length})`),s),l,u("div","wb-insp-quick-add",c))}renderVarEditor(e,t,i,n){let r=this.cb.getDoc(),o=i[n];if(!o){this.varSection.replaceChildren();return}let c=this.cb.getIndex()?.types[o.path],l=this.typeVarsCache.get(o.path);if(!l){let R=o.path;this.ensureTypeVars(R).then(()=>{if(this.signal.aborted)return;let Z=this.tile?r.getStack(this.tile.x,this.tile.y):null;Z?.[this.selectedStackIdx]?.path===R&&this.renderVarEditor(this.tile.x,this.tile.y,Z,this.selectedStackIdx)})}let d=l??Fs(o.path,c),p=new Map;for(let R of d)p.set(R.name,R);let f=new Map;for(let R of o.vars)f.set(R.key,R.value);let g=de(this.varFilter,"search");g.className="wb-var-filter",g.placeholder=h("filterVars"),g.oninput=()=>{this.varFilter=g.value,T()};let y=u("button","wb-mini-btn",h("sanitizePrefab"));y.type="button",y.disabled=o.vars.length===0,y.onclick=()=>{let R={};for(let te of d)R[te.name]=te.default;let Z=r.sanitizePrefab(e,t,n,R);Z>0?(this.cb.onMutated(),O(h("sanitizedCount").replace("{n}",String(Z)))):O(h("sanitizeNone"))};let x=u("div","wb-var-rows"),M=(R,Z)=>{r.mutateVar(e,t,n,R,Z)&&this.cb.onMutated()},m=f.get("icon"),P=m?m.trim().replace(/^['"]|['"]$/g,""):c?.icon??void 0,S=P?this.atlas.getSheetStates(P):void 0,w=(R,Z,te)=>{let G=Z!==void 0,ie=Z??te?.default??"",ee=u("div","wb-var-row"+(G?" is-edited":"")),ae=u("button","wb-var-reset","↺");ae.type="button",ae.title=h("resetDefault"),ae.hidden=!G,ae.onclick=()=>M(R,null);let Le=u("div","wb-var-head",u("span","wb-var-name mono",R),te?u("span","wb-var-def mono",`= ${te.default}`):null,ae);te?.declared_on&&(Le.title=`${R} (${te.val_type}) · ${te.declared_on}`);let oe=u("div","wb-var-ctrl");if(R==="dir"||te?.val_type==="dir"){let ne=Number(ie.trim()),K=u("div","wb-compass");for(let H of Ac){if(!H){K.append(u("span","wb-compass-mid mono",Number.isFinite(ne)?String(ne):"·"));continue}let[q,$,Te]=H,Re=u("button","wb-compass-btn"+(ne===q?" is-active":""),$);Re.type="button",Re.title=Te,Re.onclick=()=>M(R,String(q)),K.append(Re)}oe.append(K)}else if(R==="color"||te?.val_type==="color"){let ne=de(Ic(ie),"color");ne.className="wb-color-swatch";let K=de(ie,"text");K.className="mono",ne.oninput=()=>{K.value=`"${ne.value}"`},ne.onchange=()=>M(R,`"${ne.value}"`),K.onchange=()=>{let H=K.value.trim();M(R,H===""?null:H)},oe.append(u("div","wb-color-row",ne,K))}else if(R==="piping_layer"){let ne=Number(ie.trim()),K=u("div","wb-pipe-pills");for(let H of[1,2,3,4,5]){let q=u("button","wb-pipe-pill"+(ne===H?" is-active":""),`L${H}`);q.type="button",q.onclick=()=>M(R,String(H)),K.append(q)}oe.append(K)}else if(R==="alpha"){let ne=Math.max(0,Math.min(255,Number(ie.trim())||255)),K=de(String(ne),"range");K.min="0",K.max="255";let H=de(String(ne),"number");H.min="0",H.max="255",H.className="mono wb-alpha-num",K.oninput=()=>{H.value=K.value},K.onchange=()=>M(R,K.value),H.onchange=()=>{let q=Math.max(0,Math.min(255,Math.round(Number(H.value)||0)));M(R,String(q))},oe.append(u("div","wb-alpha-row",K,H))}else if(R==="icon_state"){let ne=`wb-icon-states-${++this.datalistSeq}`,K=de(Us(ie),"text");if(K.className="mono",K.spellcheck=!1,S&&S.length>0){let H=u("datalist");H.id=ne;for(let q of S.slice(0,300))H.append(new Option(q,q));K.setAttribute("list",ne),oe.append(H)}K.onchange=()=>{let H=K.value.trim();H?M(R,ln(H)):M(R,'""')},oe.append(K)}else if(te?.val_type==="bool"){let ne=ie.trim()==="1"||ie.trim().toLowerCase()==="true",K=u("button","wb-pipe-pill"+(ne?"":" is-active"),"0 (FALSE)"),H=u("button","wb-pipe-pill"+(ne?" is-active":""),"1 (TRUE)");K.type=H.type="button",K.onclick=()=>M(R,"0"),H.onclick=()=>M(R,"1"),oe.append(u("div","wb-pipe-pills",K,H))}else{let ne=de(ie,"text");ne.className="mono",ne.spellcheck=!1,ne.onchange=()=>{let K=ne.value.trim();M(R,K===""?null:K)},oe.append(ne)}return ee.append(Le,oe),ee},T=()=>{let R=this.varFilter.trim().toLowerCase(),Z=document.createDocumentFragment(),G=Array.from(f.keys()).filter(ee=>!R||ee.toLowerCase().includes(R));if(G.length>0){Z.append(u("div","wb-var-group-title",`${h("editedVars")} (${G.length})`));for(let ee of G)Z.append(w(ee,f.get(ee),p.get(ee)))}let ie=d.filter(ee=>!f.has(ee.name)&&(!R||ee.name.toLowerCase().includes(R)||ee.default.toLowerCase().includes(R)));if(ie.length>0){Z.append(u("div","wb-var-group-title",`${h("inheritedVars")} (${ie.length})`));let ee=ie.slice(0,120);for(let ae of ee)Z.append(w(ae.name,void 0,ae));ie.length>ee.length&&Z.append(Ie(h("moreVarsHint").replace("{n}",String(ie.length-ee.length))))}!G.length&&!ie.length&&Z.append(Ie(h("noMatchingVars"))),x.replaceChildren(Z)};T();let _=de("","text");_.placeholder=h("varKey"),_.className="mono",_.spellcheck=!1;let k=de("","text");k.placeholder=h("varValue"),k.className="mono",k.spellcheck=!1;let C=u("button","wb-mini-btn","+");C.type="button",C.title=h("addCustomVar");let A=()=>{let R=_.value.trim(),Z=k.value.trim();if(!/^[A-Za-z_]\w*$/.test(R)){O(h("invalidVarName"),!0);return}M(R,Z||"null"),_.value="",k.value=""};C.onclick=A,k.onkeydown=R=>{R.key==="Enter"&&A()};let F=u("div","wb-var-target mono",o.path);F.title=o.path,this.varSection.replaceChildren(u("div","wb-section-bar",u("h3","",h("varEditor")),y),F,g,x,u("div","wb-var-add-row",_,k,C))}refreshThumbs(){if(!this.tile)return;let t=this.cb.getDoc().getStack(this.tile.x,this.tile.y);if(!t)return;let i=this.cb.getIndex(),n=this.stackSection.querySelectorAll("canvas[data-stack-idx]");for(let r of n){let o=Number(r.dataset.stackIdx),s=t[o];if(!s)continue;let c=this.atlas.resolveVisual(s),l=c?this.atlas.getSprite(c):this.atlas.getTypeThumbnail(s.path);Li(r,l,s.path,i?.types[s.path])}}};var Xs="button, input, select, textarea, a, [role='button'], [data-no-drag]",Be=6;function Rc(a){try{let e=localStorage.getItem(a);if(!e)return null;let t=JSON.parse(e);return!t||typeof t!="object"?null:t}catch{return null}}function Xn(){let a=Si.services.svg,e=a("svg",{viewBox:"0 0 10 14",width:"10",height:"14",fill:"currentColor","aria-hidden":"true"},a("circle",{cx:"3",cy:"3",r:"1.15"}),a("circle",{cx:"7",cy:"3",r:"1.15"}),a("circle",{cx:"3",cy:"7",r:"1.15"}),a("circle",{cx:"7",cy:"7",r:"1.15"}),a("circle",{cx:"3",cy:"11",r:"1.15"}),a("circle",{cx:"7",cy:"11",r:"1.15"}));return u("span","wb-drag-grip",e)}function Hr(a,e,t,i,n,r){e.classList.add("wb-drag-handle");let o=!1,s=0,c=0,l=Rc(i),d=!1,p=!1,f=-1,g=0,y=0,x=0,M=0,m=(A,F)=>{let R=t.clientWidth,Z=t.clientHeight,te=a.offsetWidth,G=a.offsetHeight;if(R<=0||Z<=0||te<=0||G<=0)return!1;let ie=Math.max(Be,R-te-Be),ee=Math.max(Be,Z-G-Be);return s=Math.max(Be,Math.min(ie,Math.round(A))),c=Math.max(Be,Math.min(ee,Math.round(F))),a.style.left=`${s}px`,a.style.top=`${c}px`,a.style.right="auto",a.style.bottom="auto",a.style.transform="none",a.classList.add("is-custom-pos"),o=!0,!0},P=()=>{let A=t.clientWidth,F=t.clientHeight,R=a.offsetWidth,Z=a.offsetHeight,te=Math.max(Be,A-R-Be),G=Math.max(Be,F-Z-Be),ie=te>Be?(s-Be)/(te-Be):0,ee=G>Be?(c-Be)/(G-Be):0,ae={leftRatio:Number(Math.max(0,Math.min(1,ie)).toFixed(4)),topRatio:Number(Math.max(0,Math.min(1,ee)).toFixed(4)),x:s,y:c};try{localStorage.setItem(i,JSON.stringify(ae))}catch{}},S=()=>{if(!l)return;let A=t.clientWidth,F=t.clientHeight,R=a.offsetWidth,Z=a.offsetHeight;if(A<=0||F<=0||R<=0||Z<=0)return;let te=Math.max(Be,A-R-Be),G=Math.max(Be,F-Z-Be),ie=null,ee=null;if(typeof l.leftRatio=="number"&&Number.isFinite(l.leftRatio)){let ae=Math.max(0,Math.min(1,l.leftRatio));ie=Be+ae*Math.max(0,te-Be)}else typeof l.x=="number"&&Number.isFinite(l.x)&&(ie=l.x);if(typeof l.topRatio=="number"&&Number.isFinite(l.topRatio)){let ae=Math.max(0,Math.min(1,l.topRatio));ee=Be+ae*Math.max(0,G-Be)}else typeof l.y=="number"&&Number.isFinite(l.y)&&(ee=l.y);if(ie===null||ee===null){l=null;return}m(ie,ee)&&(l=null)},w=()=>{if(l){S();return}o&&m(s,c)},T=()=>{o=!1,l=null,a.style.left="",a.style.top="",a.style.right="",a.style.bottom="",a.style.transform="",a.classList.remove("is-custom-pos","is-dragging"),e.classList.remove("is-dragging");try{localStorage.removeItem(i)}catch{}r?.()};e.addEventListener("pointerdown",A=>{if(A.button!==0||A.target?.closest(Xs))return;let R=t.getBoundingClientRect(),Z=a.getBoundingClientRect();if(!(R.width<=0||R.height<=0)){d=!0,p=!1,f=A.pointerId,g=A.clientX,y=A.clientY,x=Z.left-R.left,M=Z.top-R.top;try{e.setPointerCapture(A.pointerId)}catch{}e.classList.add("is-dragging"),a.classList.add("is-dragging"),A.preventDefault()}},{signal:n}),e.addEventListener("pointermove",A=>{if(!d||A.pointerId!==f)return;let F=A.clientX-g,R=A.clientY-y;!p&&Math.hypot(F,R)<2||(p=!0,l=null,m(x+F,M+R))},{signal:n});let _=A=>{if(!d||A.pointerId!==f)return;let F=p;if(d=!1,p=!1,f=-1,e.classList.remove("is-dragging"),a.classList.remove("is-dragging"),e.hasPointerCapture?.(A.pointerId))try{e.releasePointerCapture(A.pointerId)}catch{}F&&P()};e.addEventListener("pointerup",_,{signal:n}),e.addEventListener("pointercancel",_,{signal:n}),e.addEventListener("dblclick",A=>{A.target?.closest(Xs)||(A.preventDefault(),T())},{signal:n});let k=new ResizeObserver(()=>w());k.observe(t),k.observe(a),window.addEventListener("resize",w,{signal:n});let C=requestAnimationFrame(()=>w());return n.addEventListener("abort",()=>{cancelAnimationFrame(C),k.disconnect()},{once:!0}),{reset:T,clamp:w}}var Ys="dmrun.world2.hotbar.v1",pi=9,Gs={1:"↑",2:"↓",4:"→",8:"←",5:"↗",6:"↘",9:"↖",10:"↙"},Dc=[{id:"common",nameKey:"hbCommon",items:[{label:"Floor",candidates:["/turf/open/floor/iron","/turf/open/floor/plasteel","/turf/simulated/floor/plasteel"],fallbackPattern:/\/turf\/.*floor/},{label:"Plating",candidates:["/turf/open/floor/plating","/turf/simulated/floor/plating"],fallbackPattern:/\/turf\/.*plating/},{label:"Wall",candidates:["/turf/closed/wall","/turf/simulated/wall"],fallbackPattern:/\/turf\/.*wall$/},{label:"R-Wall",candidates:["/turf/closed/wall/r_wall","/turf/simulated/wall/r_wall"],fallbackPattern:/\/turf\/.*r_wall/},{label:"Space",candidates:["/turf/open/space","/turf/space"],fallbackPattern:/\/turf\/.*space/},{label:"Airlock",candidates:["/obj/machinery/door/airlock","/obj/machinery/door/airlock/public"],fallbackPattern:/\/obj\/machinery\/door\/airlock/},{label:"Light",candidates:["/obj/machinery/light","/obj/machinery/light/small"],fallbackPattern:/\/obj\/machinery\/light/},{label:"Table",candidates:["/obj/structure/table","/obj/structure/table/reinforced"],fallbackPattern:/\/obj\/structure\/table/},{label:"Chair",candidates:["/obj/structure/chair","/obj/structure/chair/office"],fallbackPattern:/\/obj\/structure\/chair/}]},{id:"structure",nameKey:"hbStructure",items:[{label:"Wall",candidates:["/turf/closed/wall","/turf/simulated/wall"],fallbackPattern:/\/turf\/.*wall$/},{label:"R-Wall",candidates:["/turf/closed/wall/r_wall","/turf/simulated/wall/r_wall"],fallbackPattern:/\/turf\/.*r_wall/},{label:"Window",candidates:["/obj/structure/window/reinforced/fulltile","/obj/structure/window/fulltile","/obj/structure/window"],fallbackPattern:/\/obj\/structure\/window/},{label:"Grille",candidates:["/obj/structure/grille"],fallbackPattern:/\/obj\/structure\/grille/},{label:"Airlock",candidates:["/obj/machinery/door/airlock"],fallbackPattern:/\/obj\/machinery\/door\/airlock$/},{label:"GlassDoor",candidates:["/obj/machinery/door/airlock/public/glass","/obj/machinery/door/airlock/glass"],fallbackPattern:/\/obj\/machinery\/door\/airlock.*glass/},{label:"Firelock",candidates:["/obj/machinery/door/firedoor"],fallbackPattern:/\/obj\/machinery\/door\/firedoor/},{label:"ExtLock",candidates:["/obj/machinery/door/airlock/external"],fallbackPattern:/\/obj\/machinery\/door\/airlock\/external/},{label:"Lattice",candidates:["/obj/structure/lattice","/obj/structure/lattice/catwalk"],fallbackPattern:/\/obj\/structure\/lattice/}]},{id:"atmos",nameKey:"hbAtmos",items:[{label:"Supply",candidates:["/obj/machinery/atmospherics/pipe/smart/manifold4w/supply/hidden/layer4","/obj/machinery/atmospherics/pipe/simple/supply/hidden"],fallbackPattern:/\/obj\/machinery\/atmospherics\/pipe.*supply/},{label:"Scrub",candidates:["/obj/machinery/atmospherics/pipe/smart/manifold4w/scrubbers/hidden/layer2","/obj/machinery/atmospherics/pipe/simple/scrubbers/hidden"],fallbackPattern:/\/obj\/machinery\/atmospherics\/pipe.*scrub/},{label:"Pipe",candidates:["/obj/machinery/atmospherics/pipe/smart/manifold4w/general/visible","/obj/machinery/atmospherics/pipe/simple/general/visible"],fallbackPattern:/\/obj\/machinery\/atmospherics\/pipe/},{label:"Vent",candidates:["/obj/machinery/atmospherics/components/unary/vent_pump/on/layer4","/obj/machinery/atmospherics/unary/vent_pump/on"],fallbackPattern:/vent_pump/},{label:"Scrubber",candidates:["/obj/machinery/atmospherics/components/unary/vent_scrubber/on/layer2","/obj/machinery/atmospherics/unary/vent_scrubber/on"],fallbackPattern:/vent_scrubber/},{label:"AirAlarm",candidates:["/obj/machinery/airalarm/directional/north","/obj/machinery/airalarm"],fallbackPattern:/airalarm/},{label:"Disposal",candidates:["/obj/structure/disposalpipe/segment"],fallbackPattern:/\/obj\/structure\/disposalpipe\/segment/},{label:"Trunk",candidates:["/obj/structure/disposalpipe/trunk"],fallbackPattern:/\/obj\/structure\/disposalpipe\/trunk/},{label:"Bin",candidates:["/obj/machinery/disposal/bin","/obj/machinery/disposal"],fallbackPattern:/\/obj\/machinery\/disposal/}]},{id:"power",nameKey:"hbPower",items:[{label:"Cable",candidates:["/obj/structure/cable","/obj/structure/cable/yellow"],fallbackPattern:/\/obj\/structure\/cable/},{label:"APC",candidates:["/obj/machinery/power/apc/auto_name/directional/north","/obj/machinery/power/apc"],fallbackPattern:/\/obj\/machinery\/power\/apc/},{label:"Terminal",candidates:["/obj/machinery/power/terminal"],fallbackPattern:/\/obj\/machinery\/power\/terminal/},{label:"SMES",candidates:["/obj/machinery/power/smes/engineering","/obj/machinery/power/smes"],fallbackPattern:/\/obj\/machinery\/power\/smes/},{label:"Light",candidates:["/obj/machinery/light"],fallbackPattern:/\/obj\/machinery\/light/},{label:"FireAlarm",candidates:["/obj/machinery/firealarm/directional/north","/obj/machinery/firealarm"],fallbackPattern:/firealarm/},{label:"Console",candidates:["/obj/machinery/computer/communications","/obj/machinery/computer"],fallbackPattern:/\/obj\/machinery\/computer/},{label:"Closet",candidates:["/obj/structure/closet","/obj/structure/closet/crate"],fallbackPattern:/\/obj\/structure\/closet/},{label:"Area",candidates:["/area/station/hallway/primary","/area/station/maintenance/department","/area/space"],fallbackPattern:/\/area\/station/}]}];function qs(a){let e=a.slice(a.lastIndexOf("/")+1)||a;return e.length>10?e.slice(0,9)+"…":e}function zc(a,e,t){for(let i of a)if(e.has(i))return i;if(t&&e.size>0){for(let i of e)if(t.test(i))return i}return a[0]}var Yn=class{constructor(e,t,i,n){this.atlas=e;this.cb=t;this.look=n;this.pageTabsEl=u("div","wb-hb-pages"),this.slotsEl=u("div","wb-hb-slots");let r=u("button","wb-hb-nav","‹");r.type="button",r.title=h("prevPage")+" ([)",r.onclick=()=>this.stepPage(-1);let o=u("button","wb-hb-nav","›");o.type="button",o.title=h("nextPage")+" (])",o.onclick=()=>this.stepPage(1);let s=u("button","wb-hb-store",h("storeSlot"));s.type="button",s.title=h("storeSlotTip"),s.onclick=()=>this.storeCurrentBrush();let c=u("button","wb-hb-nav","+");c.type="button",c.title=h("newHotbarPage"),c.onclick=()=>this.addCustomPage();let l=Xn();l.title=h("dragPanelTip");let d=u("div","wb-hb-head",l,r,this.pageTabsEl,o,c,s);d.title=h("dragPanelTip"),this.headEl=d,this.root=u("div","wb-hotbar",d,this.slotsEl),this.loadPages(),this.render(),this.unwatchAtlas=this.atlas.watch(()=>{this.thumbRaf||(this.thumbRaf=requestAnimationFrame(()=>{this.thumbRaf=0,this.refreshThumbs()}))}),i.addEventListener("abort",()=>{cancelAnimationFrame(this.thumbRaf),this.unwatchAtlas()},{once:!0})}atlas;cb;look;root;headEl;pageTabsEl;slotsEl;pages=[];activePageIdx=0;activeSlotIdx=-1;draggingSlotIdx=null;unwatchAtlas;thumbRaf=0;userCustomized=!1;buildDefaultPages(e){return Dc.map(t=>({id:t.id,name:h(t.nameKey),builtin:!0,slots:t.items.slice(0,pi).map(i=>{let n=zc(i.candidates,e,i.fallbackPattern);return{kind:"prefab",prefab:D(n),label:i.label}})}))}loadPages(){try{let e=localStorage.getItem(Ys);if(e){let t=JSON.parse(e);if(Array.isArray(t)&&t.length>0){this.pages=t.map(i=>({id:String(i.id||Math.random()),name:String(i.name||"Page"),builtin:!!i.builtin,slots:Array.from({length:pi},(n,r)=>i.slots?.[r]??null)})),this.userCustomized=!0;return}}}catch{}this.pages=this.buildDefaultPages(new Set)}savePages(){this.userCustomized=!0;try{localStorage.setItem(Ys,JSON.stringify(this.pages))}catch{}}syncAvailablePaths(e){this.userCustomized||e.size===0||(this.pages=this.buildDefaultPages(e),this.render())}stepPage(e){this.pages.length!==0&&(this.activePageIdx=(this.activePageIdx+e+this.pages.length)%this.pages.length,this.activeSlotIdx=-1,this.render())}selectSlot(e){let t=this.pages[this.activePageIdx];if(!t||e<0||e>=pi)return;let i=t.slots[e];if(!i){t.slots[e]=this.cloneSlot(this.cb.captureCurrent()),this.activeSlotIdx=e,this.savePages(),this.render(),O(h("slotSaved").replace("{n}",String(e+1)));return}this.activeSlotIdx=e,this.cb.onActivateSlot(this.cloneSlot(i)),this.render()}pinPath(e){let t=this.pages[this.activePageIdx];if(!t)return;let i={kind:"prefab",prefab:D(e),label:qs(e)},n=t.slots.findIndex(o=>o===null),r=n>=0?n:this.activeSlotIdx>=0?this.activeSlotIdx:pi-1;t.slots[r]=i,this.activeSlotIdx=r,this.savePages(),this.render(),O(h("slotSaved").replace("{n}",String(r+1)))}storeCurrentBrush(){let e=this.pages[this.activePageIdx];if(!e)return;let t=this.cloneSlot(this.cb.captureCurrent()),i=e.slots.findIndex(r=>r===null),n=i>=0?i:this.activeSlotIdx>=0?this.activeSlotIdx:0;e.slots[n]=t,this.activeSlotIdx=n,this.savePages(),this.render(),O(h("slotSaved").replace("{n}",String(n+1)))}pageList(){return this.pages.map((e,t)=>({name:e.name,active:t===this.activePageIdx,builtin:!!e.builtin}))}showPage(e){this.activePageIdx=e,this.activeSlotIdx=-1,this.render()}removePage(e){this.pages.length<=1||(this.pages.splice(e,1),this.activePageIdx=Math.max(0,Math.min(this.activePageIdx,this.pages.length-1)),this.savePages(),this.render())}addCustomPage(){let e=this.pages.length+1,t={id:`custom-${Date.now()}`,name:`${h("customPage")} ${e}`,builtin:!1,slots:new Array(pi).fill(null)};this.pages.push(t),this.activePageIdx=this.pages.length-1,this.activeSlotIdx=-1,this.savePages(),this.render()}cloneSlot(e){return e.kind==="prefab"?{kind:"prefab",prefab:ue(e.prefab),label:e.label}:{kind:"stamp",stack:ot(e.stack)??[],label:e.label}}render(){this.pageTabsEl.replaceChildren(...this.pages.map((n,r)=>{let o=u("button","wb-hb-tab"+(r===this.activePageIdx?" is-active":""),n.name);return o.type="button",o.onclick=()=>this.showPage(r),n.builtin||(o.oncontextmenu=s=>{s.preventDefault(),this.removePage(r)},o.title=h("rightClickRemovePage")),o}));let e=this.pages[this.activePageIdx],t=this.cb.getIndex(),i=document.createDocumentFragment();for(let n=0;n<pi;n++){let r=e?.slots[n]??null,o=u("button","wb-hb-slot"+(n===this.activeSlotIdx?" is-active":"")+(r?"":" is-empty"));o.type="button",o.dataset.slot=String(n),o.draggable=!!r;let s=u("span","wb-hb-key mono",String(n+1));if(r){let c=u("canvas","wb-hb-thumb");c.width=28,c.height=28,c.dataset.hbSlot=String(n),this.paintSlotThumb(c,r,t);let l=u("span","wb-hb-label",r.label),d=null;if(r.kind==="prefab"){let p=qe(r.prefab,"dir");p&&Gs[p]&&(d=u("span","wb-hb-dir",Gs[p])),o.title=`${r.prefab.path} (${h("rightClickClear")})`}else d=u("span","wb-hb-dir","⧉"),o.title=`${r.label} · ${r.stack.length} atoms (${h("rightClickClear")})`;o.append(s),d&&o.append(d),o.append(c,l)}else o.title=h("emptySlotTip"),o.append(s,u("span","wb-hb-plus","+"));o.onclick=()=>this.selectSlot(n),o.oncontextmenu=c=>{c.preventDefault(),e&&e.slots[n]&&(e.slots[n]=null,this.activeSlotIdx===n&&(this.activeSlotIdx=-1),this.savePages(),this.render())},r&&(o.ondragstart=c=>{this.draggingSlotIdx=n,o.classList.add("is-dragging"),c.dataTransfer&&(c.dataTransfer.effectAllowed="copyMove",c.dataTransfer.setData("application/x-dmrun-hotbar-slot",String(n)),r.kind==="prefab"&&(c.dataTransfer.setData("application/x-dmrun-prefab",JSON.stringify({path:r.prefab.path})),c.dataTransfer.setData("text/plain",r.prefab.path)))},o.ondragend=()=>{this.draggingSlotIdx=null,o.classList.remove("is-dragging");for(let c of this.slotsEl.querySelectorAll(".is-drop"))c.classList.remove("is-drop")}),o.ondragover=c=>{if(c.preventDefault(),c.dataTransfer){let l=this.draggingSlotIdx!==null||Array.from(c.dataTransfer.types??[]).includes("application/x-dmrun-hotbar-slot");c.dataTransfer.dropEffect=l?"move":"copy"}this.draggingSlotIdx!==n&&o.classList.add("is-drop")},o.ondragleave=()=>o.classList.remove("is-drop"),o.ondrop=c=>{if(c.preventDefault(),o.classList.remove("is-drop"),!e)return;let l=c.dataTransfer?.getData("application/x-dmrun-hotbar-slot");if(l!==void 0&&l!==""||this.draggingSlotIdx!==null){let f=l!==void 0&&l!==""?Number(l):this.draggingSlotIdx;if(this.draggingSlotIdx=null,Number.isInteger(f)&&f>=0&&f<pi&&f!==n){let g=e.slots[f];e.slots[f]=e.slots[n],e.slots[n]=g,this.activeSlotIdx===f?this.activeSlotIdx=n:this.activeSlotIdx===n&&(this.activeSlotIdx=f),this.savePages(),this.render()}return}let p=c.dataTransfer?.getData("application/x-dmrun-prefab");if(p)try{let f=JSON.parse(p);f.path&&f.path.startsWith("/")&&(e.slots[n]={kind:"prefab",prefab:D(f.path),label:qs(f.path)},this.activeSlotIdx=n,this.savePages(),this.render())}catch{}},i.append(o)}this.slotsEl.replaceChildren(i)}paintSlotThumb(e,t,i){let n=t.kind==="prefab"?t.prefab:t.stack.find(s=>s.kind==="obj"||s.kind==="mob")??t.stack.find(s=>s.kind==="turf")??t.stack[0];if(!n)return;let r=this.atlas.resolveVisual(n),o=r?this.atlas.getSprite(r):this.atlas.getTypeThumbnail(n.path);this.look?this.look.thumb(e,o):Li(e,o,n.path,i?.types[n.path])}refreshThumbs(){let e=this.pages[this.activePageIdx];if(!e)return;let t=this.cb.getIndex(),i=this.slotsEl.querySelectorAll("canvas[data-hb-slot]");for(let n of i){let r=Number(n.dataset.hbSlot),o=e.slots[r];o&&this.paintSlotThumb(n,o,t)}}};var Gn=100;function Bc(a,e,t){return e?t==="exact"?a===e:t==="subtype"?a===e||a.startsWith(e+"/"):a.toLowerCase().includes(e.toLowerCase()):!0}function $c(a,e,t){if(!e&&!t)return!0;let i=e.toLowerCase(),n=t.toLowerCase();for(let r of a.vars){let o=!i||r.key.toLowerCase()===i,s=!n||r.value.toLowerCase().includes(n);if(o&&s)return!0}return!1}function Vc(a,e,t=5e4){let i=e.pathQuery.trim(),n=e.varKey.trim(),r=e.varValue.trim();if(!i&&!n&&!r)return{hits:[],truncated:!1};let o=e.allLoadedZ?a.getLoadedZLevels():[a.z],s=[],c=!1;for(let l of o)for(let d=1;d<=a.height;d++)for(let p=1;p<=a.width;p++){let f=a.getStack(p,d,l);if(f)for(let g=0;g<f.length;g++){let y=f[g];if(Bc(y.path,i,e.matchMode)&&$c(y,n,r)){if(s.length>=t)return c=!0,{hits:s,truncated:c};s.push({x:p,y:d,z:l,stackIdx:g,prefab:y})}}}return{hits:s,truncated:c}}var qn=class{constructor(e,t){this.cb=e;this.pathInput=de("","search"),this.pathInput.className="mono",this.pathInput.placeholder="/obj/machinery/door/airlock",this.pathInput.spellcheck=!1,this.modeSelect=dt([["contains",h("matchContains")],["subtype",h("matchSubtype")],["exact",h("matchExact")]],"contains"),this.varKeyInput=de("","text"),this.varKeyInput.className="mono",this.varKeyInput.placeholder=h("varKeyOptional"),this.varKeyInput.spellcheck=!1,this.varValInput=de("","text"),this.varValInput.className="mono",this.varValInput.placeholder=h("varValOptional"),this.varValInput.spellcheck=!1,this.allZCheck=de("","checkbox");let i=u("label","check wb-srch-check",this.allZCheck,h("searchAllZ")),n=u("button","primary wb-mini-btn",h("searchRun"));n.type="button",n.onclick=()=>this.runSearch();let r=u("button","wb-mini-btn",h("clearHighlight"));r.type="button",r.onclick=()=>this.clearHighlights();let o=u("button","wb-icon-mini","×");o.type="button",o.title="Esc",o.onclick=()=>this.close(),this.replaceModeSelect=dt([["path",h("replacePath")],["set_var",h("replaceSetVar")],["del_var",h("replaceDelVar")],["delete",h("replaceDeleteAtom")]],"path"),this.replaceValA=de("","text"),this.replaceValA.className="mono",this.replaceValA.placeholder="/obj/...",this.replaceValA.spellcheck=!1,this.replaceValB=de("","text"),this.replaceValB.className="mono",this.replaceValB.placeholder=h("varValue"),this.replaceValB.spellcheck=!1,this.replaceValB.hidden=!0,this.replaceModeSelect.onchange=()=>this.updateReplaceInputs();let s=u("button","wb-mini-btn danger",h("batchReplaceBtn"));s.type="button",s.onclick=()=>this.runBatchReplace(),this.summaryEl=u("div","wb-srch-summary muted",h("searchReady")),this.resultsEl=u("div","wb-srch-results"),this.pagerEl=u("div","wb-srch-pager");let c=f=>{f.key==="Enter"?(f.preventDefault(),this.runSearch()):f.key==="Escape"&&(f.preventDefault(),this.close())};for(let f of[this.pathInput,this.varKeyInput,this.varValInput])f.addEventListener("keydown",c,{signal:t});let l=u("div","wb-srch-head",u("strong","",h("globalSearchTitle")),o),d=u("div","wb-srch-form",u("div","wb-srch-row",this.pathInput,this.modeSelect),u("div","wb-srch-row",this.varKeyInput,this.varValInput),u("div","wb-srch-row wb-srch-actions",i,r,n)),p=u("details","wb-srch-replace",u("summary","",h("batchReplaceTitle")),u("div","wb-srch-replace-body",this.replaceModeSelect,this.replaceValA,this.replaceValB,s));this.root=u("section","wb-search-modal",l,d,p,this.summaryEl,this.resultsEl,this.pagerEl),this.root.hidden=!0}cb;root;pathInput;modeSelect;varKeyInput;varValInput;allZCheck;replaceModeSelect;replaceValA;replaceValB;summaryEl;resultsEl;pagerEl;hits=[];truncated=!1;page=0;activeHitIdx=-1;get isOpen(){return!this.root.hidden}get hitCount(){return this.hits.length}find(e,t){this.pathInput.value=e,this.modeSelect.value=t,this.modeSelect.dispatchEvent(new Event("change")),this.varKeyInput.value=this.varValInput.value="",this.open(),this.runSearch()}step(e){if(!this.hits.length)return;this.activeHitIdx=this.activeHitIdx<0&&e<0?this.hits.length-1:(this.activeHitIdx+e+this.hits.length)%this.hits.length,this.page=Math.floor(this.activeHitIdx/Gn);let t=this.hits[this.activeHitIdx];this.cb.onJumpTo(t.x,t.y,t.z),this.renderResults(),this.resultsEl.querySelector(".is-active")?.scrollIntoView({block:"nearest"})}open(e){this.root.hidden=!1,this.cb.onVisibility?.(!0),e&&!this.pathInput.value&&(this.pathInput.value=e),this.pathInput.focus(),this.pathInput.select()}close(){this.root.hidden=!0,this.cb.onVisibility?.(!1)}toggle(e){this.isOpen?this.close():this.open(e)}updateReplaceInputs(){let e=this.replaceModeSelect.value;e==="path"?(this.replaceValA.hidden=!1,this.replaceValA.placeholder="/turf/... or /obj/...",this.replaceValB.hidden=!0):e==="set_var"?(this.replaceValA.hidden=!1,this.replaceValA.placeholder=h("varKey"),this.replaceValB.hidden=!1,this.replaceValB.placeholder=h("varValue")):e==="del_var"?(this.replaceValA.hidden=!1,this.replaceValA.placeholder=h("varKey"),this.replaceValB.hidden=!0):(this.replaceValA.hidden=!0,this.replaceValB.hidden=!0)}clearHighlights(){this.cb.getDoc().searchHighlights.clear(),this.hits=[],this.page=0,this.activeHitIdx=-1,this.summaryEl.textContent=h("searchReady"),this.resultsEl.replaceChildren(),this.pagerEl.replaceChildren(),this.cb.onHighlightsChanged()}syncHighlightsForActiveZ(){let e=this.cb.getDoc();e.searchHighlights.clear();for(let t of this.hits)t.z===e.z&&e.searchHighlights.add(e.tileIndex(t.x,t.y));this.cb.onHighlightsChanged()}runSearch(){let e=this.cb.getDoc(),t={pathQuery:this.pathInput.value,matchMode:this.modeSelect.value,varKey:this.varKeyInput.value,varValue:this.varValInput.value,allLoadedZ:this.allZCheck.checked},{hits:i,truncated:n}=Vc(e,t);this.hits=i,this.truncated=n,this.page=0,this.activeHitIdx=-1,this.syncHighlightsForActiveZ(),this.renderResults()}renderResults(){let e=this.hits.length;if(e===0){this.summaryEl.textContent=h("searchNoHits"),this.resultsEl.replaceChildren(Ie(h("searchNoHits"))),this.pagerEl.replaceChildren();return}let t=Math.ceil(e/Gn);this.page=Math.max(0,Math.min(this.page,t-1));let i=this.page*Gn,n=Math.min(e,i+Gn);this.summaryEl.textContent=h("searchHitCount").replace("{n}",String(e))+(this.truncated?" (50,000+)":"");let r=document.createDocumentFragment();for(let o=i;o<n;o++){let s=this.hits[o],c=s.prefab.vars.length?s.prefab.vars.slice(0,3).map(d=>`${d.key}=${d.value}`).join("; ")+(s.prefab.vars.length>3?" …":""):"",l=u("button","wb-srch-hit"+(o===this.activeHitIdx?" is-active":""),wt(`(${s.x},${s.y},Z${s.z})`),u("span","wb-srch-hit-path mono",s.prefab.path),c?u("span","wb-srch-hit-vars mono",c):null);l.type="button",l.title=s.prefab.path+(c?`
${c}`:""),l.onclick=()=>{this.activeHitIdx=o,this.cb.onJumpTo(s.x,s.y,s.z),this.renderResults()},r.append(l)}if(this.resultsEl.replaceChildren(r),t>1){let o=u("button","wb-mini-btn","‹");o.type="button",o.disabled=this.page<=0,o.onclick=()=>{this.page--,this.renderResults()};let s=u("button","wb-mini-btn","›");s.type="button",s.disabled=this.page>=t-1,s.onclick=()=>{this.page++,this.renderResults()},this.pagerEl.replaceChildren(o,wt(`${this.page+1} / ${t}`),s)}else this.pagerEl.replaceChildren()}runBatchReplace(){if(this.hits.length===0){O(h("searchNoHits"),!0);return}let e=this.replaceModeSelect.value,t=this.replaceValA.value.trim(),i=this.replaceValB.value.trim();if(e==="path"&&!/^\/[A-Za-z_][\w/]*$/.test(t)){O(h("invalidReplacePath"),!0);return}if((e==="set_var"||e==="del_var")&&!/^[A-Za-z_]\w*$/.test(t)){O(h("invalidVarName"),!0);return}let n=this.cb.getDoc(),r=new Map;for(let s of this.hits){let c=`${s.z}:${s.x}:${s.y}`,l=r.get(c);l||(l=[],r.set(c,l)),l.push(s)}let o=0;n.beginBatch("batch_replace");for(let s of r.values()){let{x:c,y:l,z:d}=s[0],p=n.getStack(c,l,d);if(!p)continue;let f=p.map(y=>({kind:y.kind,path:y.path,vars:y.vars.map(x=>({key:x.key,value:x.value}))}));s.sort((y,x)=>x.stackIdx-y.stackIdx);let g=!1;for(let y of s){let x=y.stackIdx;if(x<0||x>=f.length)continue;let M=f[x];if(e==="path")f[x]={kind:Ke(t),path:t,vars:M.vars},g=!0,o++;else if(e==="set_var")f[x]=tt(M,t,i||"null"),g=!0,o++;else if(e==="del_var")M.vars.some(m=>m.key===t)&&(f[x]=tt(M,t,null),g=!0,o++);else if(e==="delete"){if(M.kind==="turf"||M.kind==="area")continue;f.splice(x,1),g=!0,o++}}g&&n.setTileStack(c,l,f,d)}n.commitBatch(),o>0?(this.cb.onMutated(),this.runSearch(),O(h("batchReplacedCount").replace("{n}",String(o)))):O(h("sanitizeNone"))}};var ge=1,se=2,ce=4,me=8,to=[{dir:ge,opp:se,dx:0,dy:1},{dir:se,opp:ge,dx:0,dy:-1},{dir:ce,opp:me,dx:1,dy:0},{dir:me,opp:ce,dx:-1,dy:0}],io=/^\/obj\/structure\/cable(?:\/|$)/,Oc=/^\/obj\/machinery\/atmospherics\/(?:pipe|components|unary|binary|trinary)(?:\/|$)/,jc=/^\/obj\/machinery\/atmospherics\/pipe\/(?:smart|simple|manifold|manifold4w)(?:\/|$)/,Hc=/^\/obj\/machinery\/atmospherics\/pipe\/smart(?:\/|$)/,Nc=/^\/obj\/structure\/disposalpipe(?:\/|$)/,Zc=/^\/obj\/structure\/disposalpipe\/(?:segment|junction)(?:\/|$)/,_i=/\/layer_?([1-5])$/i;function Vt(a,e){return`${a},${e}`}function no(a){if(!a)return"";let e=a.trim();return e.length>=2&&(e.startsWith('"')&&e.endsWith('"')||e.startsWith("'")&&e.endsWith("'"))?e.slice(1,-1).replace(/\\(["'\\])/g,"$1"):e}function Zr(a){let e=a.trim();return e==="null"?"null":e.length>=2&&e.startsWith('"')&&e.endsWith('"')?e:`"${e.replace(/\\/g,"\\\\").replace(/"/g,'\\"')}"`}function Wc(a){switch(a){case ge:return se;case se:return ge;case ce:return me;case me:return ce;default:return 0}}function Nr(a){let e=[];return a&ge&&e.push(ge),a&se&&e.push(se),a&ce&&e.push(ce),a&me&&e.push(me),e}function Fc(a,e){return a<=e?`${a}-${e}`:`${e}-${a}`}function Yr(a,e,t,i,n){let r=[{x:a,y:e}],o=t-a,s=i-e,c=n??Math.abs(o)>=Math.abs(s),l=a,d=e,p=()=>{let g=o>0?1:-1;for(;l!==t;)l+=g,r.push({x:l,y:d})},f=()=>{let g=s>0?1:-1;for(;d!==i;)d+=g,r.push({x:l,y:d})};return c?(p(),f()):(f(),p()),r}function ro(a,e,t){if(a.length===0)return[{x:e,y:t}];let i=a.slice(),n=i[i.length-1];if(n.x===e&&n.y===t)return i;if(i.length>=2){let o=i[i.length-2];if(o.x===e&&o.y===t)return i.pop(),i}let r=Yr(n.x,n.y,e,t);for(let o=1;o<r.length;o++){let s=r[o];if(i.length>=2){let c=i[i.length-2];if(c.x===s.x&&c.y===s.y){i.pop();continue}}i.push(s)}return i}function Wr(a){switch(a&15){case 0:return["0-2"];case ge:return["0-1"];case se:return["0-2"];case ce:return["0-4"];case me:return["0-8"];case ge|se:return["1-2"];case ce|me:return["4-8"];case ge|ce:return["1-4"];case ge|me:return["1-8"];case se|ce:return["2-4"];case se|me:return["2-8"];case ge|se|ce:return["1-2","2-4"];case ge|se|me:return["1-2","2-8"];case ge|ce|me:return["4-8","1-4"];case se|ce|me:return["4-8","2-4"];case 15:return["1-2","4-8"];default:return["0-2"]}}function Uc(a,e){let t=no(Vn(a,"icon_state"))||(e?.types[a.path]?.icon_state??""),i=/^([01248])-([01248])$/.exec(t.trim());if(i){let o=Number(i[1]),s=Number(i[2]),c=Math.min(o,s),l=Math.max(o,s);if(l>0)return{d1:c,d2:l,state:`${c}-${l}`,prefab:a}}let n=qe(a,"d1"),r=qe(a,"d2");if(n!==void 0&&r!==void 0){let o=Math.min(n,r),s=Math.max(n,r);if(s>0)return{d1:o,d2:s,state:`${o}-${s}`,prefab:a}}return null}function Ks(a){return no(a).trim().toLowerCase()}function Xc(a){return io.test(a)}function ao(a,e){if(!Xc(a.path))return!1;let t=Ks(Vn(a,"color")),i=Ks(e.color);if(a.path===e.basePath)return!(t&&i&&t!==i);let n=a.path==="/obj/structure/cable",r=e.basePath==="/obj/structure/cable";return n||r?!(t&&i&&t!==i):!1}function Fr(a,e){let t=[{key:"icon_state",value:Zr(e)}];return a.color&&a.color.trim()&&t.push({key:"color",value:Zr(a.color.trim())}),D(a.basePath,t)}function Js(a,e,t,i){let n=[],r=[],o=[],s=new Set;for(let d of a){if(!ao(d,t)){n.push(ue(d));continue}let p=Uc(d,i);if(!p){n.push(ue(d));continue}p.d1>0&&p.d2>0?s.has(p.state)||(s.add(p.state),r.push(p)):p.d1===0&&p.d2>0&&o.push(p)}let c=0;for(let d of o)c|=d.d2;let l=[];if(r.length===0){let d=(e|c)&15,p=Wr(d);for(let f of p)l.push(Fr(t,f))}else{let d=0,p=new Map,f=(m,P)=>{p.has(m)||p.set(m,new Set),p.has(P)||p.set(P,new Set),p.get(m).add(P),p.get(P).add(m)};for(let m of r)l.push(ue(m.prefab)),d|=m.d1|m.d2,f(m.d1,m.d2);let g=(m,P)=>{let S=Fc(m,P);s.has(S)||(s.add(S),l.push(Fr(t,S)),d|=m|P,f(m,P))},y=(e|c)&~d&15,x=Nr(y);if(x.length===1){let m=x[0],P=Wc(m),S=0;d&P?S=P:(m===ce||m===me)&&d&se?S=se:(m===ge||m===se)&&d&ce?S=ce:S=Nr(d)[0]??0,S>0?g(m,S):g(0,m)}else if(x.length===2)g(x[0],x[1]);else if(x.length>=3)for(let m of Wr(y)){let[P,S]=m.split("-").map(Number);g(P,S)}let M=Nr(e&d);if(M.length>=2){let m=S=>{let w=new Set([S]),T=[S];for(;T.length;){let _=T.shift();for(let k of p.get(_)??[])w.has(k)||(w.add(k),T.push(k))}return w},P=m(M[0]);for(let S=1;S<M.length;S++)P.has(M[S])||(g(M[0],M[S]),P=m(M[0]))}}return Gr(n,l)}function so(a,e){let t=e?.types[a.path],i=Qi(a,t);return i!==void 0&&i>=1&&i<=5?i:2}function Ur(a){return Hc.test(a)}function Yc(a){return Oc.test(a)}function Gc(a){return jc.test(a)}function qc(a){switch(a&15){case 0:case ge:case se:case ge|se:return{shape:"simple",dir:se};case ce:case me:case ce|me:return{shape:"simple",dir:ce};case ge|ce:return{shape:"simple",dir:5};case se|ce:return{shape:"simple",dir:6};case ge|me:return{shape:"simple",dir:9};case se|me:return{shape:"simple",dir:10};case se|ce|me:return{shape:"manifold",dir:ge};case ge|ce|me:return{shape:"manifold",dir:se};case ge|se|me:return{shape:"manifold",dir:ce};case ge|se|ce:return{shape:"manifold",dir:me};case 15:return{shape:"manifold4w",dir:se};default:return{shape:"simple",dir:se}}}function Kc(a,e,t,i,n,r,o){let s=a.path,c=qe(a,"dir")??e?.types[s]?.dir??se;if(!Ur(s)&&/\/manifold4w(?:\/|$)/.test(s))return 15;if(!Ur(s)&&/\/manifold(?:\/|$)/.test(s))return c===ge||c===se||c===ce||c===me?15&~c:15&~se;if(c===5||c===6||c===9||c===10)return c;let l=c===ce||c===me,d=l?ce:ge,p=l?me:se;if(t&&i!==void 0&&n!==void 0&&r){let f=l?[i+1,n]:[i,n+1],g=l?[i-1,n]:[i,n-1],y=!o?.has(Vt(f[0],f[1]))&&t.contains(f[0],f[1])&&Xr(t.getStack(f[0],f[1]),r,e),x=!o?.has(Vt(g[0],g[1]))&&t.contains(g[0],g[1])&&Xr(t.getStack(g[0],g[1]),r,e);if(y&&!x)return d;if(x&&!y)return p}return d|p}function Jc(a,e,t){let i;if(/\/(?:simple|manifold4w|manifold)(?:\/|$)/.test(a)?i=a.replace(/\/(?:simple|manifold4w|manifold)(?=\/|$)/,`/${e}`):i=`${a.replace(/\/+$/,"")}/${e}`,!t||t.types[i])return i;let n=i.replace(_i,"");if(t.types[n])return n;let r=`/obj/machinery/atmospherics/pipe/${e}`;return t.types[r]?r:i}function Qc(a,e,t){let i=_i.exec(a);if(i){let n=a.slice(0,i.index),r=`${n}/layer${e}`;if(t?.types[r])return{path:r,pathEncodesLayer:!0};if(Number(i[1])===e)return{path:a,pathEncodesLayer:!0};if(!t||t.types[n])return{path:n,pathEncodesLayer:!1}}else if(t&&e!==2){let n=`${a}/layer${e}`;if(t.types[n])return{path:n,pathEncodesLayer:!0}}return{path:a,pathEncodesLayer:!1}}function oo(a,e,t,i){let n=i?.path??e.basePath,{shape:r,dir:o}=qc(a),s=Ur(n),c,l=!1;if(s){let f=Qc(n,e.pipingLayer,t);c=f.path,l=f.pathEncodesLayer}else{let f=n,g=_i.exec(f);g&&Number(g[1])!==e.pipingLayer&&(f=f.slice(0,g.index)),c=Jc(f,r,t)}let d=i?{kind:Ke(c),path:c,vars:i.vars.map(f=>({key:f.key,value:f.value}))}:D(c);d=tt(d,"dir",String(o));let p=t?.types[c]?.piping_layer;return e.pipingLayer!==2?d=tt(d,"piping_layer",String(e.pipingLayer)):l||typeof p=="number"&&p!==2?d=tt(d,"piping_layer","2"):d=tt(d,"piping_layer",null),e.color&&e.color.trim()&&!i&&(d=tt(d,"pipe_color",Zr(e.color.trim()))),d}function Qs(a,e,t,i,n,r,o,s,c){let l=[],d,p=0;for(let y of a)Gc(y.path)&&so(y,n)===t.pipingLayer?(p|=Kc(y,n,r,o,s,t,c),d||(d=y)):l.push(ue(y));if(i&&!d)return a.map(ue);let f=(e|p)&15,g=oo(f,t,n,i?d:void 0);return Gr(l,[g])}function ed(a){return Nc.test(a)}function td(a){return Zc.test(a)}function id(a,e){let t=a.replace(/\/(?:segment|junction|broken)(?:\/.*)?$/,"")||"/obj/structure/disposalpipe",i=a.includes("/segment")?a:e?.types[`${t}/segment`]?`${t}/segment`:"/obj/structure/disposalpipe/segment",n=e?.types[`${t}/junction`]?`${t}/junction`:"/obj/structure/disposalpipe/junction";return{segment:i,junction:n}}function nd(a,e){let t=a.path,i=qe(a,"dir")??e?.types[t]?.dir??se;if(/\/junction(?:\/|$)/.test(t))switch(i){case ge:return ge|se|ce;case se:return ge|se|me;case ce:return ce|me|se;case me:return ce|me|ge;default:return ge|se|ce}return i===5||i===6||i===9||i===10?i:i===ce||i===me?ce|me:ge|se}function lo(a,e,t){let{segment:i,junction:n}=id(e.basePath,t);switch(a&15){case 0:case ge:case se:case ge|se:return[D(i,[{key:"dir",value:String(se)}])];case ce:case me:case ce|me:return[D(i,[{key:"dir",value:String(ce)}])];case ge|ce:return[D(i,[{key:"dir",value:"5"}])];case se|ce:return[D(i,[{key:"dir",value:"6"}])];case ge|me:return[D(i,[{key:"dir",value:"9"}])];case se|me:return[D(i,[{key:"dir",value:"10"}])];case ge|se|ce:return[D(n,[{key:"dir",value:String(ge)}])];case ge|se|me:return[D(n,[{key:"dir",value:String(se)}])];case ce|me|se:return[D(n,[{key:"dir",value:String(ce)}])];case ce|me|ge:return[D(n,[{key:"dir",value:String(me)}])];case 15:return[D(i,[{key:"dir",value:String(se)}]),D(i,[{key:"dir",value:String(ce)}])];default:return[D(i,[{key:"dir",value:String(se)}])]}}function eo(a,e,t,i,n){let r=[],o=!1,s=0;for(let d of a)td(d.path)?(o=!0,s|=nd(d,n)):r.push(ue(d));if(i&&!o)return a.map(ue);let c=(e|s)&15,l=lo(c,t,n);return Gr(r,l)}function Gr(a,e){let t=a.slice(),i=t.findIndex(n=>n.kind==="turf"||n.kind==="area");return i>=0?t.splice(i,0,...e):t.push(...e),t}function Xr(a,e,t){return a?e.kind==="cable"?a.some(i=>ao(i,e)):e.kind==="pipe"?a.some(i=>Yc(i.path)&&so(i,t)===e.pipingLayer):a.some(i=>ed(i.path)):!1}function co(a){let e=[],t=new Map,i=new Map;for(let n of a){let r=Math.round(n.x),o=Math.round(n.y),s=Vt(r,o);if(!t.has(s)){let c={x:r,y:o};t.set(s,c),e.push(c),i.set(s,0)}}for(let n of e){let r=Vt(n.x,n.y),o=i.get(r)??0;for(let s of to)t.has(Vt(n.x+s.dx,n.y+s.dy))&&(o|=s.dir);i.set(r,o)}return{ordered:e,byKey:t,masks:i}}function Kn(a,e){let t=a.startsWith(e)?a.slice(e.length).replace(/^\/+/,""):a;return t?t.replace(/\//g," · "):a.split("/").at(-1)||a}function Jn(a){let e=[{kind:"cable",basePath:"/obj/structure/cable",pipingLayer:2,label:"Default Cable"},{kind:"cable",basePath:"/obj/structure/cable/yellow",pipingLayer:2,color:"#ffd447",label:"Yellow"},{kind:"cable",basePath:"/obj/structure/cable/red",pipingLayer:2,color:"#ff4d4d",label:"Red (HV)"},{kind:"cable",basePath:"/obj/structure/cable/blue",pipingLayer:2,color:"#4da6ff",label:"Blue"},{kind:"cable",basePath:"/obj/structure/cable/green",pipingLayer:2,color:"#4dff88",label:"Green"}],t=[{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/smart/manifold4w/supply/hidden",pipingLayer:4,color:"#0099ff",label:"Smart Supply (hidden)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/smart/manifold4w/scrubbers/hidden",pipingLayer:2,color:"#ff3333",label:"Smart Scrubbers (hidden)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/smart/manifold4w/general/visible",pipingLayer:3,label:"Smart General (visible)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/simple/supply/hidden",pipingLayer:2,label:"Classic Supply (hidden)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/simple/scrubbers/hidden",pipingLayer:2,label:"Classic Scrubbers (hidden)"},{kind:"pipe",basePath:"/obj/machinery/atmospherics/pipe/simple/general/visible",pipingLayer:2,label:"Classic General (visible)"}],i=[{kind:"disposal",basePath:"/obj/structure/disposalpipe/segment",pipingLayer:2,label:"Disposal Segment"}];if(!a?.types)return{cable:e,pipe:t,disposal:i};let n=Object.keys(a.types),r=[],o=new Set,s=["/obj/structure/cable","/obj/structure/cable/yellow","/obj/structure/cable/red","/obj/structure/cable/blue","/obj/structure/cable/green","/obj/structure/cable/orange","/obj/structure/cable/cyan","/obj/structure/cable/white"],c=k=>{if(o.has(k)||!a.types[k])return;o.add(k);let C=a.types[k];r.push({kind:"cable",basePath:k,pipingLayer:2,color:C?.color??void 0,label:k==="/obj/structure/cable"?"cable (default)":Kn(k,"/obj/structure/cable")})};for(let k of s)c(k);for(let k of n){if(r.length>=12)break;if(!io.test(k))continue;let C=k.slice(20);!C||C.split("/").length>3||/\/(?:debug|abstract|broken|multiz|coil)/i.test(C)||c(k)}let l=[],d=new Set,p="/obj/machinery/atmospherics/pipe/smart/manifold4w",f=[`${p}/supply/hidden`,`${p}/scrubbers/hidden`,`${p}/general/hidden`,`${p}/general/visible`,`${p}/supply/visible`,`${p}/scrubbers/visible`,`${p}/cyan/hidden`,`${p}/orange/hidden`,`${p}/yellow/hidden`,`${p}/green/hidden`,`${p}/purple/hidden`,`${p}/dark/hidden`],g=k=>{let C=k.replace(_i,""),A=a.types[C]?C:k;if(d.has(A))return;d.add(A);let F=a.types[A],R=F?.piping_layer,Z=_i.exec(A),te=typeof R=="number"&&R>=1&&R<=5?R:Z?Number(Z[1]):A.includes("/supply")?4:A.includes("/scrubbers")?2:3;l.push({kind:"pipe",basePath:A,pipingLayer:te,color:F?.color??void 0,label:`Smart · ${Kn(A,p)}`})};for(let k of f)a.types[k]&&g(k);for(let k of n){if(l.length>=14)break;(k===p||k.startsWith(`${p}/`))&&g(k)}let y=[],x=new Set,M="/obj/machinery/atmospherics/pipe/simple",m=[`${M}/supply/hidden`,`${M}/scrubbers/hidden`,`${M}/hidden/supply`,`${M}/hidden/scrubbers`,`${M}/general/hidden`,`${M}/general/visible`,`${M}/visible`,`${M}/hidden`,M],P=k=>{let C=k.replace(_i,""),A=a.types[C]?C:k;if(x.has(A)||!a.types[A])return;x.add(A);let F=a.types[A],R=F?.piping_layer,Z=typeof R=="number"&&R>=1&&R<=5?R:2;y.push({kind:"pipe",basePath:A,pipingLayer:Z,color:F?.color??void 0,label:`Classic · ${Kn(A,M)}`})};for(let k of m)P(k);for(let k of n){if(y.length>=10)break;if(k===M||k.startsWith(`${M}/`)){if(/\/(?:insulated|heat_exchanging|abstract|broken)/i.test(k))continue;P(k)}}let S=[...l,...y],w=[],T=new Set,_=["/obj/structure/disposalpipe/segment",...n.filter(k=>/^\/obj\/structure\/disposalpipe\/segment(?:\/|$)/.test(k))];for(let k of _)if(!(T.has(k)||!a.types[k])&&(T.add(k),w.push({kind:"disposal",basePath:k,pipingLayer:2,label:Kn(k,"/obj/structure/disposalpipe")}),w.length>=6))break;return{cable:r.length?r:e,pipe:S.length?S:t,disposal:w.length?w:i}}function uo(a,e,t,i){let n=e.filter(f=>a.contains(Math.round(f.x),Math.round(f.y)));if(n.length===0)return 0;let{ordered:r,byKey:o,masks:s}=co(n),c=new Map;for(let f of r){let g=Vt(f.x,f.y),y=s.get(g)??0;for(let x of to){let M=f.x+x.dx,m=f.y+x.dy;if(!a.contains(M,m))continue;let P=Vt(M,m);if(o.has(P))continue;let S=a.getStack(M,m);if(Xr(S,t,i)){y|=x.dir;let w=c.get(P);w?w.addMask|=x.opp:c.set(P,{x:M,y:m,addMask:x.opp})}}s.set(g,y)}let l=new Set(o.keys()),d=[];for(let f of r){let g=a.getStack(f.x,f.y);if(!g)continue;let y=s.get(Vt(f.x,f.y))??0,x;t.kind==="cable"?x=Js(g,y,t,i):t.kind==="pipe"?x=Qs(g,y,t,!1,i,a,f.x,f.y,l):x=eo(g,y,t,!1,i),d.push({x:f.x,y:f.y,nextStack:x})}for(let f of c.values()){let g=a.getStack(f.x,f.y);if(!g)continue;let y;t.kind==="cable"?y=Js(g,f.addMask,t,i):t.kind==="pipe"?y=Qs(g,f.addMask,t,!0,i,a,f.x,f.y,l):y=eo(g,f.addMask,t,!0,i),d.push({x:f.x,y:f.y,nextStack:y})}let p=0;a.beginBatch(`smart_${t.kind}`);try{for(let f of d)a.setTileStack(f.x,f.y,f.nextStack)&&p++}finally{a.commitBatch()}return p}function rd(a,e,t){if(!a.length)return[];let{ordered:i,masks:n}=co(a),r=[];for(let o of i){let s=n.get(Vt(o.x,o.y))??0,c;e.kind==="cable"?c=Wr(s).map(l=>Fr(e,l)):e.kind==="pipe"?c=[oo(s,e,t)]:c=lo(s,e,t),r.push({x:o.x,y:o.y,prefabs:c})}return r}function qr(a,e,t){let i=rd(a,e,t),n=[];for(let r of i)for(let o of r.prefabs)n.push(o);return n}var ad=1500,Ei=25e3,sd=1e4,Kr=5e3,od=250,Gt=64;function V(a,e){return document.documentElement.lang?.toLowerCase().startsWith("zh")?a:e}function cn(){if(window.parent===window)return!1;try{return new URLSearchParams(window.location.search).get("embed")==="1"}catch{return!1}}function er(a){let e=a.trim().toLowerCase();return e==="127.0.0.1"||e==="localhost"||e==="[::1]"||e==="::1"}function tr(){return typeof document<"u"&&document.querySelector?.('meta[name="dmrun-studio-remote"]')?.getAttribute("content")?.trim()==="1"?!0:typeof window>"u"||!window.location?.hostname?!1:!er(window.location.hostname)}function Jr(a){if(!a||!tr())return!1;try{let e=typeof window<"u"&&window.location?.origin?window.location.origin:void 0,t=e?new URL(a,e):new URL(a);return er(t.hostname)}catch{return!1}}function po(a){if(!a)return"";try{let e=typeof window<"u"&&window.location?.origin?window.location.origin:void 0,t=e?new URL(a,e):new URL(a);if(er(t.hostname)){if(tr())return"";t.searchParams.set("autoconnect","1"),t.searchParams.set("player","Mapper")}return t.href}catch{return a}}function dn(a){if(!a||!a.trim())return"";try{let e=typeof window<"u"&&window.location?.origin?window.location.origin:void 0,t=e?new URL(a.trim(),e):new URL(a.trim());if(t.protocol==="http:"||t.protocol==="https:")return t.href}catch{}return""}function ld(a,e,t=tr()){let i=[dn(a.public_url),dn(e?.public_url),dn(a.http_url),dn(a.target_url),dn(a.url)].filter(Boolean);if(i.length===0)return"";if(t){let n=i.find(r=>{try{return!er(new URL(r).hostname)}catch{return!1}});if(n)return n}return i[0]}function un(a){if(a==null)return"null";if(typeof a=="string")return a;if(typeof a=="number"||typeof a=="boolean")return String(a);try{return JSON.stringify(a)}catch{return String(a)}}function Qr(a){if(!a||typeof a!="object")return null;let e=a,t=typeof e.path=="string"?e.path:typeof e.type=="string"?e.type:typeof e.type_path=="string"?e.type_path:"";if(!t)return null;let i=[];if(Array.isArray(e.vars)){for(let n of e.vars)if(n&&typeof n=="object"){let r=n,o=typeof r.key=="string"?r.key:typeof r.name=="string"?r.name:"";o&&i.push({key:o,value:un(r.value)})}}else if(e.vars&&typeof e.vars=="object")for(let[n,r]of Object.entries(e.vars))i.push({key:n,value:un(r)});return{kind:typeof e.kind=="string"&&e.kind?e.kind:Ke(t),path:t,vars:i}}function cd(a){let e=[];if(Array.isArray(a))e=a;else if(a&&typeof a=="object"){let i=a,n=i.atoms??i.objects??i.items??i.contents;if(Array.isArray(n))e=n;else{let r=[];Array.isArray(i.movables)&&r.push(...i.movables),i.turf&&typeof i.turf=="object"&&r.push(i.turf),i.area&&typeof i.area=="object"&&r.push(i.area),e=r}}if(!Array.isArray(e))return[];let t=[];for(let i of e){if(!i||typeof i!="object")continue;let n=i,r=n.id??n.obj_id??n.ref;if(r==null)continue;let o=String(n.path??n.type??n.type_path??"/datum");t.push({id:typeof r=="number"||typeof r=="string"?r:String(r),path:o,name:typeof n.name=="string"?n.name:void 0,icon_state:typeof n.icon_state=="string"?n.icon_state:void 0,dir:typeof n.dir=="number"?n.dir:void 0,kind:typeof n.kind=="string"?n.kind:Ke(o)})}return t}function dd(a){let e=a&&typeof a=="object"?a:{},t=String(e.id??e.obj_id??""),i=String(e.path??e.type??e.type_path??""),n=typeof e.name=="string"?e.name:"",r=typeof e.kind=="string"&&e.kind?e.kind:Ke(i),o=new Map,s=(l,d)=>{if(!(!l||typeof l!="object")){if(Array.isArray(l)){for(let p of l){if(!p||typeof p!="object")continue;let f=p,g=typeof f.name=="string"?f.name:typeof f.key=="string"?f.key:"";if(!g)continue;let y=un(f.value),x=f.default!==void 0?un(f.default):void 0,M=typeof f.is_own=="boolean"?f.is_own:typeof f.modified=="boolean"?f.modified:typeof f.overridden=="boolean"?f.overridden:d,m=o.get(g);o.set(g,{name:g,value:y,defaultValue:x??m?.defaultValue??(M?void 0:y),isOwn:M||!!m?.isOwn})}return}for(let[p,f]of Object.entries(l)){let g=un(f),y=o.get(p);d?o.set(p,{name:p,value:g,defaultValue:y?.defaultValue,isOwn:!0}):y?y.defaultValue=g:o.set(p,{name:p,value:g,defaultValue:g,isOwn:!1})}}};s(e.default_vars??e.defaults,!1),s(e.vars,!1),s(e.own_vars??e.overrides??e.modified_vars,!0);let c=Array.from(o.values()).sort((l,d)=>l.isOwn!==d.isOwn?l.isOwn?-1:1:l.name.localeCompare(d.name));return{id:t,path:i,name:n,kind:r,vars:c}}var Qn=class{constructor(e,t){this.cb=e;this.signal=t;this.barEl=u("div","wb-live-bar"),this.barEl.hidden=!0,this.splitUrlBadge=u("span","wb-live-split-url mono",""),this.splitOpenTabLink=u("a","wb-icon-mini","↗"),this.splitOpenTabLink.target="_blank",this.splitOpenTabLink.rel="noopener noreferrer",this.splitOpenTabLink.title=h("liveOpenTab"),this.splitOpenTabLink.onclick=s=>{if(cn()){s.preventDefault();let c=this.splitOpenTabLink.href;if(c){let l=window.location.origin&&window.location.origin!=="null"?window.location.origin:"*";window.parent.postMessage({type:"dmrun:open-external-url",url:c},l)}}};let i=u("button","wb-icon-mini","↻");i.type="button",i.title=h("liveReloadView"),i.onclick=()=>{if(this.iframeLoadedUrl){let s=this.iframeLoadedUrl;this.iframeEl.src="about:blank",requestAnimationFrame(()=>{!this.signal.aborted&&this.splitOpen&&(this.iframeEl.src=s)})}};let n=u("button","wb-icon-mini","×");n.type="button",n.title=h("liveSplitClose"),n.onclick=()=>{this.setSplitOpen(!1)},this.iframeEl=u("iframe","wb-live-iframe"),this.iframeEl.name="dmrun-live-preview",this.iframeEl.setAttribute("title",h("liveWebGpuView")),this.iframeEl.setAttribute("allow","fullscreen; pointer-lock"),this.splitNoticeEl=u("div","wb-live-split-notice"),this.splitNoticeEl.hidden=!0;let r=u("div","wb-live-split-head",u("span","wb-live-split-title",h("liveWebGpuView")),this.splitUrlBadge,u("div","wb-live-split-acts",i,this.splitOpenTabLink,n));this.splitPaneEl=u("section","wb-live-split",r,this.splitNoticeEl,this.iframeEl),this.splitPaneEl.hidden=!0,this.splitResizerEl=u("div","wb2-resizer wb-live-split-resizer"),this.splitResizerEl.hidden=!0,this.wireSplitResizer(),this.vvHeadEl=u("div","wb-insp-head wb-vv-head"),this.vvAtomsEl=u("div","wb-vv-atoms-sec"),this.vvVarsEl=u("div","wb-vv-vars-sec"),this.vvPanelEl=u("div","wb-vv-panel",this.vvHeadEl,this.vvAtomsEl,this.vvVarsEl),t.addEventListener("abort",()=>{this.stopPolling(),this.stopBootTimer(),this.startAbortCtrl?.abort(),this.startAbortCtrl=null},{once:!0}),window.addEventListener("beforeunload",s=>{this.isAttachedExternal()&&this.paused&&(s.preventDefault(),s.returnValue=V("当前挂载的在线服务器仍处于暂停状态，关闭页面不会自动恢复运行！","The attached live server is still PAUSED; closing this tab will NOT resume it!"))},{signal:t}),window.addEventListener("dmrun-studio-attach-instance",s=>{let c=s.detail,l=typeof c?.instanceId=="string"?c.instanceId.trim():"";l&&this.requestAutoAttachInstance(l)},{signal:t});let o=document.documentElement.dataset.pendingLiveInstance?.trim()||(()=>{try{return new URLSearchParams(window.location.search).get("instance")?.trim()||""}catch{return""}})();o&&(delete document.documentElement.dataset.pendingLiveInstance,queueMicrotask(()=>{this.signal.aborted||this.requestAutoAttachInstance(o)})),this.renderBar(),this.renderVvPanel()}cb;signal;barEl;splitPaneEl;splitResizerEl;vvPanelEl;barOpen=!1;splitOpen=!1;logsExpanded=!1;phase="idle";sessionMode="";paused=!0;tick=0;httpUrl="";instanceId="";instanceName="";studioInstances=[];selectedStudioInstanceId="";pendingAutoAttachInstanceId="";errorMsg="";bootLogs=[];snapshots=[];stationZLevels=[];liveMaxX=255;liveMaxY=255;liveMaxZ=1;liveCurrentMap=null;liveZLevels=[];selectedSnapshot="";checkpointSeq=1;busyAction=!1;stopping=!1;checkedInitialStatus=!1;liveClients=[];selectedClientCkey="";actorToolsOpen=!1;clientsFetchInFlight=!1;lastClientsFetchMs=0;attachUrlValue="http://127.0.0.1:8380";attachTokenValue="";checkpointInputValue="";pollTimer=0;pollInFlight=!1;bootElapsedTimer=0;bootStartedAtMs=0;elapsedMs=0;startAbortCtrl=null;sessionOpSeq=0;iframeEl;splitNoticeEl;iframeLoadedUrl="";splitUrlBadge;splitOpenTabLink;vvTile=null;vvAtoms=[];vvSelectedId=null;vvSelectedObj=null;vvTileLoading=!1;vvObjLoading=!1;vvVarFilter="";vvError="";renderedPhase=null;statusPillEl=null;pushBtnEl=null;bootPillEl=null;bootTailEl=null;bootLogsEl=null;vvHeadEl;vvAtomsEl;vvVarsEl;get isOpen(){return this.barOpen}get isActive(){return this.phase==="booting"||this.phase==="ready"}get isReady(){return this.phase==="ready"}get isSplitOpen(){return this.splitOpen&&this.phase==="ready"&&!!this.httpUrl}get currentPhase(){return this.phase}toggleBar(){this.barOpen=!this.barOpen,this.barEl.hidden=!this.barOpen,this.barOpen&&(!this.checkedInitialStatus||this.phase==="idle")&&!W.demo&&(this.checkedInitialStatus=!0,this.fetchStatus(!0)),this.renderBar(),this.cb.onStateChanged()}openBar(){this.barOpen||(this.barOpen=!0,this.barEl.hidden=!1,(!this.checkedInitialStatus||this.phase==="idle")&&!W.demo&&(this.checkedInitialStatus=!0,this.fetchStatus(!0)),this.renderBar(),this.cb.onStateChanged())}requestAutoAttachInstance(e){let t=e.trim();if(!(!t||this.signal.aborted)&&(document.documentElement.dataset.pendingLiveInstance===t&&delete document.documentElement.dataset.pendingLiveInstance,this.selectedStudioInstanceId=t,this.barOpen||(this.barOpen=!0,this.barEl.hidden=!1,this.renderBar(),this.cb.onStateChanged()),!W.demo)){if(this.phase==="ready"&&this.instanceId===t){this.pendingAutoAttachInstanceId="";return}if(!this.checkedInitialStatus){this.pendingAutoAttachInstanceId=t,this.checkedInitialStatus=!0,this.fetchStatus(!0);return}if(this.pollInFlight){this.pendingAutoAttachInstanceId=t;return}this.pendingAutoAttachInstanceId="",this.attachStudioInstance(t)}}setSplitOpen(e){let t=e&&this.phase==="ready"&&!!this.httpUrl;this.splitOpen=t,this.splitPaneEl.hidden=!t,this.splitResizerEl.hidden=!t,t&&this.syncIframeUrl(),this.renderBar(),this.cb.onStateChanged()}notifyDocDirtyChanged(){this.barOpen&&this.phase==="ready"&&this.renderBar()}onTileSelected(e){if(!e)return;let t=this.cb.getDoc().z,i=!this.vvTile||this.vvTile.x!==e.x||this.vvTile.y!==e.y||this.vvTile.z!==t;this.vvTile={x:e.x,y:e.y,z:t},this.phase==="ready"&&i?this.inspectLiveTile(e.x,e.y,t):i&&this.renderVvPanel()}async inspectLiveTile(e,t,i=this.cb.getDoc().z){if(this.vvTile={x:e,y:t,z:i},this.phase!=="ready"){this.renderVvPanel();return}this.vvTileLoading=!0,this.vvError="",this.renderVvPanel();try{let n=this.resolveLiveTileCoords(e,t,i),r=await W.request("atelier/live/vv/tile",{query:{x:n.x,y:n.y,z:n.z},signal:this.signal});if(this.signal.aborted||!this.vvTile||this.vvTile.x!==e||this.vvTile.y!==t||this.vvTile.z!==i)return;if(this.vvAtoms=cd(r),this.vvSelectedId&&this.vvAtoms.some(o=>String(o.id)===this.vvSelectedId))this.inspectLiveObj(this.vvSelectedId);else if(this.vvAtoms.length>0){let o=String(this.vvAtoms[0].id);this.vvSelectedId=o,this.inspectLiveObj(o)}else this.vvSelectedId=null,this.vvSelectedObj=null}catch(n){if(this.signal.aborted)return;this.vvError=n.message||h("error"),this.vvAtoms=[],this.vvSelectedId=null,this.vvSelectedObj=null}finally{this.vvTileLoading=!1,this.renderVvPanel()}}async inspectLiveObj(e){let t=String(e);if(this.vvSelectedId=t,this.phase==="ready"){this.vvObjLoading=!0,this.renderVvPanel();try{let i=await W.request("atelier/live/vv/obj",{query:{id:t},signal:this.signal});if(this.signal.aborted||this.vvSelectedId!==t)return;this.vvSelectedObj=dd(i)}catch(i){if(this.signal.aborted)return;O(i.message||h("error"),!0)}finally{this.vvObjLoading=!1,this.renderVvPanel()}}}startPolling(){this.pollTimer||this.signal.aborted||(this.pollTimer=window.setInterval(()=>{if(this.signal.aborted){this.stopPolling();return}this.phase==="booting"||this.phase==="ready"?(this.fetchStatus(!1),this.phase==="ready"&&Date.now()-this.lastClientsFetchMs>=3e3&&this.refreshLiveClients(!1)):this.stopPolling()},ad))}stopPolling(){this.pollTimer&&(clearInterval(this.pollTimer),this.pollTimer=0)}startBootTimer(){this.bootElapsedTimer||this.signal.aborted||(this.bootElapsedTimer=window.setInterval(()=>{if(this.signal.aborted||this.phase!=="booting"){this.stopBootTimer();return}this.bootPillEl&&(this.bootPillEl.textContent=this.formatBootPillText())},1e3))}stopBootTimer(){this.bootElapsedTimer&&(clearInterval(this.bootElapsedTimer),this.bootElapsedTimer=0)}formatBootPillText(){let e=this.bootStartedAtMs>0?Math.max(this.elapsedMs,Date.now()-this.bootStartedAtMs):this.elapsedMs,t=Math.max(0,Math.floor(e/1e3));return`${h("liveBooting")} (${t}s)`}createTimedSignal(e){let t=new AbortController,i=!1,n=()=>t.abort();this.signal.aborted?t.abort():this.signal.addEventListener("abort",n,{once:!0});let r=window.setTimeout(()=>{i=!0,t.abort()},e);return{controller:t,isTimedOut:()=>i,cleanup:()=>{clearTimeout(r),this.signal.removeEventListener("abort",n)}}}applyStatus(e){let t=(e.state??e.status??"").toLowerCase(),i=this.phase,n=this.httpUrl,r=`${this.liveCurrentMap?.name??""}|${this.liveZLevels.length}|${this.liveMaxZ}`,o=this.studioInstances.map(m=>`${m.id}:${m.name}`).join("|");Array.isArray(e.studio_instances)&&(this.studioInstances=e.studio_instances.filter(m=>!!(m&&m.id)),this.studioInstances.length>0&&!this.studioInstances.some(m=>m.id===this.selectedStudioInstanceId)&&(this.selectedStudioInstanceId=this.studioInstances[0].id),this.studioInstances.length>0&&this.attachUrlValue==="http://127.0.0.1:8380"&&(this.attachUrlValue=this.studioInstances[0].base_url||this.attachUrlValue)),e.mode==="attached"||e.mode==="managed"?this.sessionMode=e.mode:(t==="idle"||e.active===!1)&&(this.sessionMode=""),typeof e.instance_id=="string"?this.instanceId=e.instance_id:(t==="idle"||e.active===!1)&&(this.instanceId=""),typeof e.instance_name=="string"?this.instanceName=e.instance_name:(t==="idle"||e.active===!1)&&(this.instanceName="");let s=e.boot_logs??e.logs;Array.isArray(s)&&(this.bootLogs=s.slice(-200)),t==="exited"?(this.phase="error",this.errorMsg=e.error||(e.exit_code!==void 0&&e.exit_code!==null?`Live VM exited (code ${e.exit_code})`:h("liveStartError")),this.stopPolling(),this.stopBootTimer(),this.bootStartedAtMs=0,this.elapsedMs=0,this.splitOpen&&(this.splitOpen=!1,this.splitPaneEl.hidden=!0,this.splitResizerEl.hidden=!0)):t==="error"||t==="failed"||e.error?(this.phase="error",this.errorMsg=e.error||h("liveStartError"),this.stopPolling(),this.stopBootTimer(),this.bootStartedAtMs=0,this.elapsedMs=0,this.splitOpen&&(this.splitOpen=!1,this.splitPaneEl.hidden=!0,this.splitResizerEl.hidden=!0)):t==="starting"||t==="booting"||t==="compiling"?(this.phase="booting",this.errorMsg="",typeof e.elapsed_ms=="number"&&Number.isFinite(e.elapsed_ms)&&e.elapsed_ms>=0?(this.elapsedMs=e.elapsed_ms,this.bootStartedAtMs=Date.now()-e.elapsed_ms):this.bootStartedAtMs||(this.bootStartedAtMs=Date.now()),this.startPolling(),this.startBootTimer()):t==="ready"||t==="paused"||t==="running"||e.active===!0?(this.phase="ready",this.errorMsg="",this.stopBootTimer(),this.bootStartedAtMs=0,this.elapsedMs=0,this.startPolling()):(this.phase="idle",this.errorMsg="",this.stopPolling(),this.stopBootTimer(),this.bootStartedAtMs=0,this.elapsedMs=0,this.splitOpen&&(this.splitOpen=!1,this.splitPaneEl.hidden=!0,this.splitResizerEl.hidden=!0)),typeof e.paused=="boolean"?this.paused=e.paused:t==="paused"?this.paused=!0:(t==="running"||e.running===!0)&&(this.paused=!1);let c=e.tick??e.ticks??e.tick_count;typeof c=="number"&&Number.isFinite(c)&&(this.tick=c);let l=this.studioInstances.find(m=>this.instanceId&&m.id===this.instanceId||e.http_url&&m.base_url&&m.base_url.replace(/\/+$/,"").toLowerCase()===e.http_url.replace(/\/+$/,"").toLowerCase()),d=ld(e,l);d?this.httpUrl=d:this.phase==="idle"&&(this.httpUrl="",this.iframeLoadedUrl="",this.iframeEl.src="about:blank");let p=e.snapshots??e.checkpoints;Array.isArray(p)&&(this.snapshots=p,p.length>0&&!p.includes(this.selectedSnapshot)&&(this.selectedSnapshot=p[p.length-1])),Array.isArray(e.station_z_levels)?this.stationZLevels=e.station_z_levels.map(m=>Number(m)).filter(m=>Number.isFinite(m)&&m>=1):this.phase==="idle"&&(this.stationZLevels=[]);let f=e.maxx??e.world_maxx,g=e.maxy??e.world_maxy,y=e.maxz??e.world_maxz;if(typeof f=="number"&&Number.isFinite(f)&&f>=1&&(this.liveMaxX=Math.floor(f)),typeof g=="number"&&Number.isFinite(g)&&g>=1&&(this.liveMaxY=Math.floor(g)),typeof y=="number"&&Number.isFinite(y)&&y>=1&&(this.liveMaxZ=Math.floor(y)),e.current_map&&typeof e.current_map=="object"?this.liveCurrentMap=e.current_map:this.phase==="idle"&&(this.liveCurrentMap=null),Array.isArray(e.z_levels)&&e.z_levels.length>0?this.liveZLevels=e.z_levels.filter(m=>m&&typeof m.z=="number"&&Number.isFinite(m.z)&&m.z>=1).map(m=>({z:Math.floor(m.z),name:String(m.name||`Z${m.z}`),traits:Array.isArray(m.traits)?m.traits.map(String):[],is_station:!!m.is_station})):this.phase==="idle"&&(this.liveZLevels=[]),this.splitOpen&&this.phase==="ready"&&this.httpUrl&&this.syncIframeUrl(),(this.phase==="idle"||this.phase==="error")&&(this.liveClients=[],this.selectedClientCkey="",this.actorToolsOpen=!1),i!=="ready"&&this.phase==="ready"){let m=this.cb.getSelectedTile();m&&this.inspectLiveTile(m.x,m.y,this.cb.getDoc().z),this.refreshLiveClients(!0)}let x=this.studioInstances.map(m=>`${m.id}:${m.name}`).join("|"),M=`${this.liveCurrentMap?.name??""}|${this.liveZLevels.length}|${this.liveMaxZ}`;if(this.renderBar(i!==this.phase||o!==x||n!==this.httpUrl||r!==M),i!==this.phase&&(this.renderVvPanel(),this.cb.onStateChanged()),this.pendingAutoAttachInstanceId&&!W.demo&&!this.signal.aborted){let m=this.pendingAutoAttachInstanceId;this.pendingAutoAttachInstanceId="",this.phase==="ready"&&this.instanceId===m||(this.selectedStudioInstanceId=m,this.attachStudioInstance(m))}}syncIframeUrl(){if(!this.httpUrl)return;if(Jr(this.httpUrl)){this.splitUrlBadge.textContent=this.httpUrl,this.splitOpenTabLink.hidden=!0,this.splitOpenTabLink.removeAttribute("href"),this.iframeLoadedUrl="",this.iframeEl.src="about:blank",this.iframeEl.hidden=!0,this.splitNoticeEl.hidden=!1,this.splitNoticeEl.replaceChildren(u("strong","",V("无法在远程浏览器中打开回环地址 "+this.httpUrl,"Cannot open loopback address "+this.httpUrl+" from a remote browser")),u("p","muted",V("当前 Studio 部署在远程服务器，但该实机没有配置公开访问地址（public_url）。请在「服主台 → 实例设置」中填写该服务器的公开 URL（如 https://spacestation14cn.com/play/），或通过「连接服主台实例」重新附加。","Studio is hosted remotely, but this live target has no public_url configured. Set public_url in Operator → Instance Settings (e.g. https://your-domain/play/) and re-attach via the Operator instance button.")));return}this.splitNoticeEl.hidden=!0,this.iframeEl.hidden=!1,this.splitOpenTabLink.hidden=!1;let e=po(this.httpUrl);this.splitUrlBadge.textContent=this.httpUrl,this.splitOpenTabLink.href=e,this.iframeLoadedUrl!==e&&(this.iframeLoadedUrl=e,this.iframeEl.src=e)}async fetchStatus(e=!1){if(this.pollInFlight||this.signal.aborted||W.demo)return;let t=this.sessionOpSeq;this.pollInFlight=!0;try{let i=await W.request("atelier/live/status",{signal:this.signal});if(this.signal.aborted||t!==this.sessionOpSeq)return;this.applyStatus(i??{})}catch(i){if(this.signal.aborted||t!==this.sessionOpSeq)return;if(!e){let n=i.status;(n===404||n===501)&&this.stopPolling()}}finally{this.pollInFlight=!1}}async startManaged(){if(this.busyAction||this.stopping)return;if(W.demo){O(h("liveDemoUnavailable"),!0);return}let e=++this.sessionOpSeq,t=this.createTimedSignal(Ei);this.startAbortCtrl=t.controller,this.busyAction=!0,this.errorMsg="",this.bootLogs=[],this.bootStartedAtMs=Date.now(),this.elapsedMs=0,this.phase="booting",this.logsExpanded=!0,this.startBootTimer(),this.renderBar(),this.cb.onStateChanged();try{let i=this.cb.getDoc(),n=this.cb.getIndex(),r=await W.request("atelier/live/start",{method:"POST",body:{...n?.dme?{dme:n.dme}:{},...i.path?{map_path:i.path}:{},start_paused:!0},signal:t.controller.signal});if(this.signal.aborted||e!==this.sessionOpSeq)return;this.applyStatus(r??{state:"booting"}),(this.phase==="booting"||this.phase==="ready")&&(this.startPolling(),O(h("liveStartedToast")))}catch(i){if(this.signal.aborted||e!==this.sessionOpSeq)return;this.phase="error",this.errorMsg=t.isTimedOut()?`Live start request timed out after ${Math.round(Ei/1e3)}s — check Studio logs or workspace .dme and retry.`:i.message||h("liveStartError"),this.stopPolling(),this.stopBootTimer(),O(this.errorMsg,!0)}finally{t.cleanup(),this.startAbortCtrl===t.controller&&(this.startAbortCtrl=null),e===this.sessionOpSeq&&(this.busyAction=!1,this.renderBar(),this.renderVvPanel(),this.cb.onStateChanged())}}async attachStudioInstance(e){if(this.busyAction||this.stopping)return;if(W.demo){O(h("liveDemoUnavailable"),!0);return}let t=(e??this.selectedStudioInstanceId??this.studioInstances[0]?.id??"").trim();if(!t){O(h("liveAttachUrlHint"),!0);return}let i=++this.sessionOpSeq,n=this.createTimedSignal(Ei);this.startAbortCtrl=n.controller,this.busyAction=!0,this.errorMsg="",this.bootLogs=[],this.bootStartedAtMs=Date.now(),this.elapsedMs=0,this.phase="booting",this.startBootTimer(),this.renderBar(),this.cb.onStateChanged();try{let r=await W.request("atelier/live/start",{method:"POST",body:{instance_id:t},signal:n.controller.signal});if(this.signal.aborted||i!==this.sessionOpSeq)return;this.applyStatus(r??{state:"ready"}),(this.phase==="booting"||this.phase==="ready")&&(this.startPolling(),O(h("liveAttachedToast")))}catch(r){if(this.signal.aborted||i!==this.sessionOpSeq)return;this.phase="error",this.errorMsg=n.isTimedOut()?`Live attach request timed out after ${Math.round(Ei/1e3)}s.`:r.message||h("liveStartError"),this.stopPolling(),this.stopBootTimer(),O(this.errorMsg,!0)}finally{n.cleanup(),this.startAbortCtrl===n.controller&&(this.startAbortCtrl=null),i===this.sessionOpSeq&&(this.busyAction=!1,this.renderBar(),this.renderVvPanel(),this.cb.onStateChanged())}}async attachExisting(){if(this.busyAction||this.stopping)return;if(W.demo){O(h("liveDemoUnavailable"),!0);return}let e=this.attachUrlValue.trim();if(!e){O(h("liveAttachUrlHint"),!0);return}let t=++this.sessionOpSeq,i=this.createTimedSignal(Ei);this.startAbortCtrl=i.controller,this.busyAction=!0,this.errorMsg="",this.bootLogs=[],this.bootStartedAtMs=Date.now(),this.elapsedMs=0,this.phase="booting",this.startBootTimer(),this.renderBar(),this.cb.onStateChanged();try{let n=await W.request("atelier/live/start",{method:"POST",body:{target_url:e,...this.attachTokenValue.trim()?{admin_token:this.attachTokenValue.trim()}:{}},signal:i.controller.signal});if(this.signal.aborted||t!==this.sessionOpSeq)return;this.applyStatus(n??{state:"ready",http_url:e}),(this.phase==="booting"||this.phase==="ready")&&(this.startPolling(),O(h("liveAttachedToast")))}catch(n){if(this.signal.aborted||t!==this.sessionOpSeq)return;this.phase="error",this.errorMsg=i.isTimedOut()?`Live attach request timed out after ${Math.round(Ei/1e3)}s.`:n.message||h("liveStartError"),this.stopPolling(),this.stopBootTimer(),O(this.errorMsg,!0)}finally{i.cleanup(),this.startAbortCtrl===i.controller&&(this.startAbortCtrl=null),t===this.sessionOpSeq&&(this.busyAction=!1,this.renderBar(),this.renderVvPanel(),this.cb.onStateChanged())}}async stop(){if(this.stopping)return;this.sessionOpSeq++,this.stopping=!0,this.stopPolling(),this.stopBootTimer(),this.startAbortCtrl?.abort(),this.startAbortCtrl=null,this.busyAction=!0,this.renderBar();let e=this.createTimedSignal(sd);try{if(!W.demo){if(this.isAttachedExternal()&&this.paused)try{await W.request("atelier/live/resume",{method:"POST",body:{},signal:e.controller.signal}),this.paused=!1,O(V("断开挂载前已自动恢复在线服务器运行","Automatically resumed attached live server before detaching"))}catch{}await W.request("atelier/live/stop",{method:"POST",body:{},signal:e.controller.signal})}}catch(t){!this.signal.aborted&&!e.isTimedOut()&&O(t.message||h("error"),!0)}finally{e.cleanup(),this.stopping=!1,this.busyAction=!1,this.phase="idle",this.paused=!0,this.tick=0,this.bootStartedAtMs=0,this.elapsedMs=0,this.httpUrl="",this.iframeLoadedUrl="",this.iframeEl.src="about:blank",this.bootLogs=[],this.stationZLevels=[],this.liveCurrentMap=null,this.liveZLevels=[],this.errorMsg="",this.splitOpen=!1,this.splitPaneEl.hidden=!0,this.splitResizerEl.hidden=!0,this.vvAtoms=[],this.vvSelectedId=null,this.vvSelectedObj=null,this.renderBar(),this.renderVvPanel(),this.cb.onStateChanged(),O(h("liveStoppedToast"))}}async runLivePost(e,t={},i){if(!(this.busyAction||this.signal.aborted)){this.busyAction=!0,this.renderBar();try{let n=await W.request(e,{method:"POST",body:t,signal:this.signal});if(this.signal.aborted)return;if(n&&typeof n=="object"){typeof n.paused=="boolean"&&(this.paused=n.paused);let r=n.tick??n.ticks??n.tick_count;typeof r=="number"&&Number.isFinite(r)&&(this.tick=r),Array.isArray(n.snapshots)&&(this.snapshots=n.snapshots)}return i&&O(i),n}catch(n){this.signal.aborted||O(n.message||h("error"),!0);return}finally{this.busyAction=!1,this.renderBar()}}}isAttachedExternal(){return this.phase==="ready"&&this.sessionMode==="attached"}confirmExternalPauseAction(e,t=1){if(!this.isAttachedExternal()||this.paused)return Promise.resolve(!0);let i=this.instanceName||this.instanceId||this.httpUrl||V("在线服务器","Live Server"),n=this.liveClients.length,r=e==="step"?V(`单步推进 (+${t} tick 并进入暂停)`,`Step (+${t} tick & pause)`):V("暂停世界仿真","Pause world simulation");return new Promise(o=>{let s=!1,c=y=>{s||(s=!0,o(y))},l=u("button","wb-live-btn",V("取消","Cancel"));l.type="button";let d=u("button","wb-live-btn danger",V("确认暂停该服务器","Confirm Pause Server"));d.type="button";let p=u("p","",V(`即将对当前挂载的在线服务器「${i}」执行「${r}」。暂停后整个世界的 tick 会立即冻结，所有在线玩家（当前已知 ${n} 人）会停止响应，新玩家也无法进服，直到您手动点击「继续」恢复！`,`You are about to run "${r}" on attached live server "${i}". Pausing immediately freezes all world ticks (${n} connected clients) and blocks new player logins until you click Resume!`)),f=Ie(V("如果只是想推送地图修改、查看变量或拉取区块，无需暂停服务器，直接操作即可。","Tip: Pushing map patches, inspecting variables (VV), or pulling tiles does NOT require pausing the server.")),g=Ft(V("⚠ 确认暂停在线服务器？","⚠ Pause Attached Live Server?"),u("div","stack",p,f,st(l,d)));g.classList.add("wb-dialog"),l.onclick=()=>{c(!1),g.close()},d.onclick=()=>{c(!0),g.close()},g.addEventListener("close",()=>c(!1),{once:!0})})}async togglePauseResume(){if(this.paused)await this.runLivePost("atelier/live/resume",{})!==void 0&&(this.paused=!1,this.renderBar());else{if(!await this.confirmExternalPauseAction("pause"))return;await this.runLivePost("atelier/live/pause",{})!==void 0&&(this.paused=!0,this.renderBar())}}resolveLiveZ(e){let t=this.cb.getDoc();if(t.isLiveSnapshot&&typeof t.liveZ=="number"&&t.liveZ>=1)return t.liveZ;if(this.stationZLevels.length>0){let i=Math.max(0,Math.min(this.stationZLevels.length-1,Math.round(e)-1));return this.stationZLevels[i]}return e}resolveLiveTileCoords(e,t,i){let n=this.cb.getDoc(),r=n.isLiveSnapshot?Math.max(1,n.liveOriginX||1):1,o=n.isLiveSnapshot?Math.max(1,n.liveOriginY||1):1,s=this.liveMaxX>0?this.liveMaxX:1024,c=this.liveMaxY>0?this.liveMaxY:1024,l=this.liveMaxZ>0?this.liveMaxZ:256;return{x:Math.max(1,Math.min(s,Math.round(e)+r-1)),y:Math.max(1,Math.min(c,Math.round(t)+o-1)),z:Math.max(1,Math.min(l,this.resolveLiveZ(i)))}}getEffectiveLiveZLevels(){if(this.liveZLevels.length>0)return this.liveZLevels;let e=Math.max(1,this.liveMaxZ),t=[];for(let i=1;i<=e;i++){let n=this.stationZLevels.includes(i);t.push({z:i,name:n?V(`主站 Z${i}`,`Station Z${i}`):`Z${i}`,traits:n?["Station"]:[],is_station:n})}return t}resolveEditorZ(e,t){if(this.stationZLevels.length>0){let i=this.stationZLevels.indexOf(e);if(i>=0)return i+1}return e===this.resolveLiveZ(t)?t:e}resolveControlTargetCoords(){let e=this.cb.getDoc();if(this.cb.getControlTargetTile){let s=this.cb.getControlTargetTile();return{x:Math.max(1,Math.min(e.width,Math.round(s.x))),y:Math.max(1,Math.min(e.height,Math.round(s.y))),z:s.z||e.z}}let t=this.cb.getSelectedTile();if((this.cb.isSelectedTileExplicit?this.cb.isSelectedTileExplicit():!!t)&&t)return{x:Math.max(1,Math.min(e.width,Math.round(t.x))),y:Math.max(1,Math.min(e.height,Math.round(t.y))),z:e.z};let n=this.cb.getViewportCaptureBounds(),r=Math.round(n.x+Math.max(0,n.width-1)/2),o=Math.round(n.y+Math.max(0,n.height-1)/2);return{x:Math.max(1,Math.min(e.width,r)),y:Math.max(1,Math.min(e.height,o)),z:n.z||e.z}}focusLiveIframe(){this.splitOpen&&requestAnimationFrame(()=>{if(!(this.signal.aborted||!this.splitOpen))try{this.iframeEl.focus(),this.iframeEl.contentWindow?.focus()}catch{}})}async waitForLiveClientConnected(e=Kr){let t=Date.now()+e;for(;!this.signal.aborted&&Date.now()<t;){try{let i=await W.request("atelier/live/clients",{signal:this.signal});if(Array.isArray(i?.clients)&&i.clients.length>0)return!0}catch{}await new Promise(i=>{let n=window.setTimeout(i,od),r=()=>{clearTimeout(n),i()};this.signal.aborted?(clearTimeout(n),i()):this.signal.addEventListener("abort",r,{once:!0})})}return!1}isNoConnectedClientError(e){if(!e||typeof e!="object")return!1;let t=e.status,i=e instanceof Error?e.message:String(e);return t===409&&i.includes("no_connected_client")}isTargetClientRequiredError(e){if(!e||typeof e!="object")return!1;let t=e.status,i=e instanceof Error?e.message:String(e);return t===400&&i.includes("target_client_required")}getSelectedClientInfo(){return this.selectedClientCkey?this.liveClients.find(e=>e.ckey===this.selectedClientCkey)??null:null}resolveSafeControlCkey(){return this.selectedClientCkey?{ok:!0,ckey:this.selectedClientCkey}:this.sessionMode==="managed"&&this.liveClients.length<=1?{ok:!0,ckey:this.liveClients[0]?.ckey}:(this.actorToolsOpen=!0,this.refreshLiveClients(!0),this.renderBar(!0),O(V("请先在「角色工具」中明确选择目标玩家，避免误操作影响其他在线玩家。","Select a target player in Actor Tools first so other online players are not affected."),!0),{ok:!1})}async refreshLiveClients(e=!1){if(!(this.phase!=="ready"||W.demo||this.signal.aborted)&&!(this.clientsFetchInFlight&&!e)){this.clientsFetchInFlight=!0,this.lastClientsFetchMs=Date.now();try{let t=await W.request("atelier/live/clients",{signal:this.signal});if(this.signal.aborted||this.phase!=="ready")return;let i=Array.isArray(t?.clients)?t.clients:[],n=this.liveClients.map(s=>`${s.ckey}:${s.mob_id??""}:${s.x??""},${s.y??""},${s.z??""}`).join("|"),r=i.map(s=>`${s.ckey}:${s.mob_id??""}:${s.x??""},${s.y??""},${s.z??""}`).join("|");this.liveClients=i,this.selectedClientCkey&&i.some(s=>s.ckey===this.selectedClientCkey)||(this.selectedClientCkey=this.sessionMode==="managed"&&i.length===1?i[0].ckey:""),(n!==r||this.actorToolsOpen)&&(this.renderBar(!1),this.renderVvPanel())}catch{}finally{this.clientsFetchInFlight=!1}}}locateSelectedClientOnMap(){let e=this.getSelectedClientInfo();if(!e){O(V("请先选择要定位的玩家。","Select a player to locate first."),!0);return}if(typeof e.x!="number"||typeof e.y!="number"||typeof e.z!="number"){O(V(`${e.key||e.ckey} 当前不在地图格上（可能在容器或大厅中）。`,`${e.key||e.ckey} is not currently on a map tile.`),!0);return}let t=this.cb.getDoc();if(t.isLiveSnapshot){let s=Math.max(1,t.liveOriginX||1),c=Math.max(1,t.liveOriginY||1),l=t.liveZ??1;if(!(e.z===l&&e.x>=s&&e.x<s+t.width&&e.y>=c&&e.y<c+t.height)){O(V(`${e.key||e.ckey} 当前位于 (${e.x}, ${e.y}, Z${e.z})，不在当前拉取快照范围内（${s}..${s+t.width-1}, ${c}..${c+t.height-1}, Z${l}）。`,`${e.key||e.ckey} is at (${e.x}, ${e.y}, Z${e.z}), outside this snapshot (${s}..${s+t.width-1}, ${c}..${c+t.height-1}, Z${l}).`),!0);return}}let i=t.zLevels.length>0?Math.max(...t.zLevels):1,n=t.isLiveSnapshot?1:Math.max(1,Math.min(i,this.resolveEditorZ(e.z,t.z))),r=Math.max(1,Math.min(t.width,Math.round(e.x)-(t.isLiveSnapshot?(t.liveOriginX||1)-1:0))),o=Math.max(1,Math.min(t.height,Math.round(e.y)-(t.isLiveSnapshot?(t.liveOriginY||1)-1:0)));this.cb.onJumpToTile?.(r,o,n),this.inspectLiveTile(r,o,n),O(V(`已定位到 ${e.key||e.ckey} (${e.x}, ${e.y}, Z${e.z})`,`Located ${e.key||e.ckey} at (${e.x}, ${e.y}, Z${e.z})`))}async invokeLiveControl(e,t){if(this.busyAction||this.signal.aborted||this.phase!=="ready")return;let i=e.ckey?{ok:!0,ckey:e.ckey}:this.resolveSafeControlCkey();if(!i.ok)return;let n=i.ckey?{...e,ckey:i.ckey}:e;t.ensureSplitVisibleIfLoaded&&this.iframeLoadedUrl&&!this.splitOpen&&this.httpUrl&&this.setSplitOpen(!0);let r=o=>{typeof o?.paused=="boolean"&&(this.paused=o.paused),O(t.formatSuccess(o)),this.splitOpen&&this.focusLiveIframe(),this.vvTile&&this.inspectLiveTile(this.vvTile.x,this.vvTile.y,this.vvTile.z),this.refreshLiveClients(!0)};this.busyAction=!0,this.renderBar(),this.renderVvPanel();try{let o=await W.request("atelier/live/control",{method:"POST",body:n,signal:this.signal});if(this.signal.aborted)return;r(o??{})}catch(o){if(this.signal.aborted)return;if(this.isTargetClientRequiredError(o)){this.actorToolsOpen=!0,this.refreshLiveClients(!0),O(V("当前有多个在线玩家，请先在「角色工具」中指定目标玩家后再操作。","Multiple players are online — choose an explicit target player in Actor Tools first."),!0);return}if(this.isNoConnectedClientError(o)&&this.sessionMode==="managed"){let s=cn()&&!!this.httpUrl;s?this.openNativeGameWindow():(this.httpUrl&&!this.splitOpen&&this.setSplitOpen(!0),O(V("已打开实时画面，正在等待客户端自动连入…","Opened Live View — waiting for client to auto-connect…")));let c=await this.waitForLiveClientConnected(s?Math.max(Kr,12e3):Kr);if(this.signal.aborted)return;if(c)try{let l=await W.request("atelier/live/control",{method:"POST",body:n,signal:this.signal});if(this.signal.aborted)return;r(l??{});return}catch(l){this.signal.aborted||O(l.message||h("error"),!0);return}O(V(`实时客户端尚未连入，请等待画面连接后再点击一次「${t.retryLabel}」`,`No live client connected yet — click "${t.retryLabel}" again once Live View connects.`),!0);return}O(o.message||h("error"),!0)}finally{this.busyAction=!1,this.renderBar(),this.renderVvPanel()}}async controlHumanAtTarget(){let e=this.cb.getDoc(),t=this.resolveControlTargetCoords(),i=this.resolveLiveTileCoords(t.x,t.y,t.z),n=!e.isLiveSnapshot&&this.stationZLevels.length===0;await this.invokeLiveControl({action:"human",x:i.x,y:i.y,z:i.z,...n?{relative_z:!0}:{},resume:!0},{retryLabel:V("操控角色","Control Character"),ensureSplitVisibleIfLoaded:!0,formatSuccess:r=>V(`已切换操控角色 ${r.mob_path||"/mob"} @ (${r.x??i.x}, ${r.y??i.y}, Z${r.z??i.z}) — 可直接使用 WASD 移动`,`Controlling ${r.mob_path||"/mob"} @ (${r.x??i.x}, ${r.y??i.y}, Z${r.z??i.z}) — use WASD to move`)})}async controlGhostAtTarget(){let e=this.cb.getDoc(),t=this.resolveControlTargetCoords(),i=this.resolveLiveTileCoords(t.x,t.y,t.z),n=!e.isLiveSnapshot&&this.stationZLevels.length===0;await this.invokeLiveControl({action:"ghost",x:i.x,y:i.y,z:i.z,...n?{relative_z:!0}:{},resume:!0},{retryLabel:V("自由视角","Free Ghost"),ensureSplitVisibleIfLoaded:!0,formatSuccess:r=>V(`已切换自由观察视角 @ (${r.x??i.x}, ${r.y??i.y}, Z${r.z??i.z})`,`Free Ghost camera active @ (${r.x??i.x}, ${r.y??i.y}, Z${r.z??i.z})`)})}async teleportToSelectedTile(){let e=this.cb.getDoc(),t=this.resolveControlTargetCoords(),i=this.resolveLiveTileCoords(t.x,t.y,t.z),n=!e.isLiveSnapshot&&this.stationZLevels.length===0;await this.invokeLiveControl({action:"teleport",x:i.x,y:i.y,z:i.z,...n?{relative_z:!0}:{},resume:!1},{retryLabel:V("传送到此格","Teleport Here"),ensureSplitVisibleIfLoaded:!0,formatSuccess:r=>V(`已传送到 (${r.x??i.x}, ${r.y??i.y}, Z${r.z??i.z})`,`Teleported to (${r.x??i.x}, ${r.y??i.y}, Z${r.z??i.z})`)})}async possessLiveMob(e){let t=Number(e);Number.isFinite(t)&&await this.invokeLiveControl({action:"possess",mob_id:t,resume:!0},{retryLabel:V("附身控制","Possess"),ensureSplitVisibleIfLoaded:!0,formatSuccess:i=>V(`已附身控制 #${i.mob_id??t} (${i.mob_path||"/mob"})`,`Possessing #${i.mob_id??t} (${i.mob_path||"/mob"})`)})}openNativeGameWindow(){if(!this.httpUrl||!cn())return;if(Jr(this.httpUrl)){O(V("当前远程实机仅绑定回环地址，未配置 public_url。请在服主台设置公开地址后再打开原生窗口。","Remote instance has no public_url configured — set public_url in Operator first."),!0);return}let e=tr(),t={type:"dmrun:open-native-game",url:this.httpUrl,title:this.instanceName||"DMRun Live Mapping"};e||(t.playerName="Mapper"),window.parent.postMessage(t,window.location.origin),O(e?V(`已打开原生客户端窗口（${this.instanceName||this.httpUrl}）`,`Opened native client window (${this.instanceName||this.httpUrl})`):V("已打开原生客户端窗口（Mapper）","Opened native client window (Mapper)"))}async stepTicks(e){if(!await this.confirmExternalPauseAction("step",e))return;await this.runLivePost("atelier/live/step",{ticks:e})!==void 0&&(this.paused=!0,await this.fetchStatus(!0),this.vvTile&&this.inspectLiveTile(this.vvTile.x,this.vvTile.y,this.vvTile.z))}async saveCheckpoint(){let t=this.checkpointInputValue.trim()||`pre-test-${this.checkpointSeq++}`;await this.runLivePost("atelier/live/snapshot/save",{name:t},h("liveCheckpointSaved").replace("{name}",t))!==void 0&&(this.snapshots.includes(t)||(this.snapshots=[...this.snapshots,t]),this.selectedSnapshot=t,this.checkpointInputValue="",this.renderBar())}async rewindCheckpoint(){let e=this.selectedSnapshot||this.snapshots[this.snapshots.length-1];if(!e){O(h("liveNoCheckpoint"),!0);return}await this.runLivePost("atelier/live/snapshot/restore",{name:e},h("liveRewound").replace("{name}",e))!==void 0&&(this.paused=!0,await this.fetchStatus(!0),this.vvTile&&this.inspectLiveTile(this.vvTile.x,this.vvTile.y,this.vvTile.z))}async pushEditsToLive(){let e=this.cb.getDoc(),t=e.buildDiffEdits(!1);if(t.length===0){let r=this.cb.getSelectionRect();if(r){let o=Math.min(Gt,r.width),s=Math.min(Gt,r.height);for(let c=0;c<s;c++)for(let l=0;l<o;l++){let d=r.x+l,p=r.y+c,f=e.getStack(d,p);f&&t.push({x:d,y:p,z:e.z,stack:f.map(ue)})}}else{let o=this.cb.getSelectedTile();if(o){let s=e.getStack(o.x,o.y);s&&t.push({x:o.x,y:o.y,z:e.z,stack:s.map(ue)})}}}if(t.length===0){O(h("liveNothingToPush"));return}let i=t.map(r=>{let o=this.resolveLiveTileCoords(r.x,r.y,r.z);return{...r,x:o.x,y:o.y,z:o.z,...r.repeat?{repeat:r.repeat.map(([s,c,l])=>{let d=this.resolveLiveTileCoords(s,c,l);return[d.x,d.y,d.z]})}:{}}});await this.runLivePost("atelier/live/patch",{edits:i},h("livePushedToast").replace("{n}",String(i.length)))!==void 0&&this.vvTile&&this.inspectLiveTile(this.vvTile.x,this.vvTile.y,this.vvTile.z)}async openLiveServerMap(){let e=this.liveCurrentMap?.map_files?.filter(t=>!!(t&&t.trim()))??[];if(e.length===0||!this.cb.onOpenWorkspaceMap){O(V("当前实机未上报源码 .dmm 路径，可直接用「↓ 从实机拉回」拉取整层快照。","Live server did not report a source .dmm file path; use Pull from Live to capture a snapshot."),!0);return}try{await this.cb.onOpenWorkspaceMap(e[0])}catch(t){this.signal.aborted||O(t.message||h("error"),!0)}}async captureRectChunked(e){let t=Math.max(1,this.liveMaxX),i=Math.max(1,this.liveMaxY),n=Math.max(1,Math.min(t,Math.round(e.x))),r=Math.max(1,Math.min(i,Math.round(e.y))),o=Math.max(1,Math.min(t-n+1,Math.round(e.width))),s=Math.max(1,Math.min(i-r+1,Math.round(e.height))),c=new Array(o*s).fill(null),l=[];for(let p=0;p<s;p+=Gt)for(let f=0;f<o;f+=Gt)l.push({cx:n+f,cy:r+p,cw:Math.min(Gt,o-f),ch:Math.min(Gt,s-p)});let d=0;for(let p=0;p<l.length;p++){if(this.signal.aborted||e.cancelSignal?.aborted)throw new Error(V("已取消拉回","Live capture cancelled"));let f=l[p];e.onProgress?.(p,l.length);let g={x:f.cx,y:f.cy,z:e.z,width:f.cw,height:f.ch};e.stripRuntimeNoise&&(g.strip_runtime_noise=!0);let y=await W.request("atelier/live/capture",{method:"POST",body:g,signal:e.cancelSignal??this.signal}),x=Array.isArray(y?.tiles)?y.tiles:Array.isArray(y?.edits)?y.edits:[];for(let M=0;M<x.length;M++){let m=x[M];if(!m||Array.isArray(m)||typeof m!="object"||!("stack"in m))continue;let P=m,S=Number(P.x),w=Number(P.y);if(!Number.isFinite(S)||!Number.isFinite(w))continue;let T=Math.round(S)-n,_=Math.round(w)-r;if(T<0||T>=o||_<0||_>=s)continue;let C=(Array.isArray(P.stack)?P.stack:[]).map(Qr).filter(A=>A!==null);C.length>0&&(c[_*o+T]=C,d++)}e.onProgress?.(p+1,l.length)}return{tiles:c,capturedCount:d}}openLivePullDialog(){if(this.busyAction||this.signal.aborted||this.phase!=="ready")return;this.refreshLiveClients(!1);let e=this.cb.getDoc(),t=this.getEffectiveLiveZLevels(),i=this.resolveLiveZ(e.z),n=this.cb.getViewportCaptureBounds(),r=this.resolveLiveTileCoords(n.x,n.y,n.z||e.z),o=Math.max(1,Math.min(this.liveMaxX-r.x+1,Math.round(n.width))),s=Math.max(1,Math.min(this.liveMaxY-r.y+1,Math.round(n.height))),c=t.some(E=>E.z===i)?i:t[0]?.z??1,l="ruin_area",d="virtual",p=!1,f=64,g=2,y=null,x="",M=!1,m="",P=[],S=!1,w=null,T=u("div","wb-pull-banner"),_=this.liveCurrentMap?.name?V(`当前实机地图：${this.liveCurrentMap.name}（${this.liveMaxX}×${this.liveMaxY}，共 ${this.liveMaxZ} 个 Z 层）`,`Live Map: ${this.liveCurrentMap.name} (${this.liveMaxX}×${this.liveMaxY}, ${this.liveMaxZ} Z-levels)`):V(`当前实机：${this.instanceName||this.instanceId||"Live"}（${this.liveMaxX}×${this.liveMaxY}，共 ${this.liveMaxZ} 个 Z 层）`,`Live Server: ${this.instanceName||this.instanceId||"Live"} (${this.liveMaxX}×${this.liveMaxY}, ${this.liveMaxZ} Z-levels)`);T.append(u("span","wb-pull-banner-title",_),...this.liveCurrentMap?.map_path?[u("span","mono muted wb-pull-banner-path",this.liveCurrentMap.map_path)]:[]);let k=document.createElement("canvas");k.className="wb-pull-preview-canvas",k.width=256,k.height=256;let C=u("div","wb-pull-preview-caption mono muted",V("点击预览中的色块可直接选中对应遗迹或区域","Click any box on the Z-level preview to select an area/ruin")),A=u("div","wb-pull-preview-wrap",k,C),F=null,R=dt(t.map(E=>{let J=E.traits?.length?` [${E.traits.slice(0,3).join(", ")}]`:"";return[String(E.z),`Z${E.z} · ${E.name}${J}`]}),String(c));R.className="mono";let Z=dt([["ruin_area",V("按遗迹 / 区域拉回（适合拉瓦兰、太空遗迹）","By Ruin / Area (Lavaland & Space Ruins)")],["full_z",V(`整层快照 (${this.liveMaxX}×${this.liveMaxY})`,`Full Z-Level Snapshot (${this.liveMaxX}×${this.liveMaxY})`)],["around_player",V("以在线玩家为中心拉回","Around Online Player")],["viewport",V(`当前选区 / 视口 (${r.x}..${r.x+o-1}, ${r.y}..${r.y+s-1})`,`Current Selection / Viewport (${r.x}..${r.x+o-1}, ${r.y}..${r.y+s-1})`)]],l),te=dt([["debug",V("调试模式：原样拉回（保留生物、物品、血迹用于复现问题）","Debug: Full Live State (keep mobs, items, blood)")],["mapping",V("制图模式：过滤运行期噪点（排除生物、血迹、子弹、特效）","Mapping: Clean Runtime Noise (strip mobs, blood, effects)")]],"debug");te.onchange=()=>{p=te.value==="mapping"};let G=dt([["virtual",V("打开为独立虚拟快照（仅导出，绝不覆盖原图）","Open as Virtual Snapshot (Export-Only, safe)")],["current",V("合并到当前画布对应坐标（便于看修改差异）","Apply onto Current Canvas (same coords, shows diff)")]],d);G.onchange=()=>{d=G.value==="current"?"current":"virtual",Xe()};let ie=u("div","wb-pull-section"),ee=de("","search");ee.placeholder=V("筛选遗迹或区域名、路径…","Filter ruin or area name / path…");let ae=dt([["0",V("边距 0 格","Padding 0")],["2",V("边距 +2 格","Padding +2")],["4",V("边距 +4 格","Padding +4")]],"2");ae.onchange=()=>{g=Number(ae.value)||0,Xe()};let Le=u("button","","↻");Le.type="button";let oe=u("div","wb-pull-area-list");ie.append(st(ee,ae,Le),oe);let ne=u("div","wb-pull-section"),K=u("select","mono"),H=dt([["32","32×32"],["64","64×64"],["96","96×96"]],"64");H.onchange=()=>{f=Number(H.value)||64,Xe()},ne.append(st(Ge(V("选择在线玩家","Online Player"),K),Ge(V("拉取尺寸","Region Size"),H)));let q=u("div","wb-pull-summary mono"),$=u("div","wb-pull-progress");$.hidden=!0;let Te=u("div","wb-pull-progress-fill"),Re=u("span","mono");$.append(u("div","wb-pull-progress-track",Te),Re);let pe=u("button","primary",V("开始拉回","Pull from Live"));pe.type="button";let ke=u("button","",h("cancel"));ke.type="button";let U=()=>{let E=K.value||this.selectedClientCkey;if(K.replaceChildren(),this.liveClients.length===0)K.add(new Option(V("暂无在线玩家","No online players"),""));else{for(let J of this.liveClients){let N=typeof J.x=="number"&&typeof J.y=="number"&&typeof J.z=="number"?` (${J.x}, ${J.y}, Z${J.z})`:"";K.add(new Option(`${J.key||J.ckey}${J.mob_name?` · ${J.mob_name}`:""}${N}`,J.ckey))}K.value=this.liveClients.some(J=>J.ckey===E)?E:this.liveClients[0].ckey}};U(),K.onchange=()=>{let E=this.liveClients.find(J=>J.ckey===K.value);E&&typeof E.z=="number"&&E.z>=1&&(c=E.z,R.value=String(c)),Xe()};let Je=()=>{let E=t.find(N=>N.z===c),J=E?E.name:`Z${c}`;if(l==="full_z")return{x:1,y:1,z:c,width:this.liveMaxX,height:this.liveMaxY,label:`Live-Z${c}-${J}`};if(l==="ruin_area"){if(!y)return null;let N=Math.max(1,y.min_x-g),re=Math.max(1,y.min_y-g),ve=Math.min(this.liveMaxX,y.max_x+g),Ce=Math.min(this.liveMaxY,y.max_y+g);return{x:N,y:re,z:c,width:Math.max(1,ve-N+1),height:Math.max(1,Ce-re+1),label:`Live-Z${c}-${y.name}`}}if(l==="around_player"){let N=this.liveClients.find(he=>he.ckey===K.value);if(!N||typeof N.x!="number"||typeof N.y!="number"||typeof N.z!="number")return null;let re=Math.floor(f/2),ve=Math.max(1,Math.min(this.liveMaxX-f+1,Math.round(N.x)-re)),Ce=Math.max(1,Math.min(this.liveMaxY-f+1,Math.round(N.y)-re)),De=Math.min(f,this.liveMaxX-ve+1),Oe=Math.min(f,this.liveMaxY-Ce+1);return{x:ve,y:Ce,z:N.z,width:Math.max(1,De),height:Math.max(1,Oe),label:`Live-Z${N.z}-${N.key||N.ckey}`}}return{x:r.x,y:r.y,z:c,width:o,height:s,label:`Live-Z${c}-Region`}},$e=()=>{let E=k.getContext("2d");if(!E)return;let J=k.width,N=k.height,re=Math.max(1,this.liveMaxX),ve=Math.max(1,this.liveMaxY),Ce=le=>(le-1)/re*J,De=le=>(ve-le)/ve*N;E.fillStyle="#0b111b",E.fillRect(0,0,J,N),E.strokeStyle="rgba(148, 163, 184, 0.1)",E.lineWidth=1;for(let le=32;le<re;le+=32){let it=Math.round(Ce(le))+.5;E.beginPath(),E.moveTo(it,0),E.lineTo(it,N),E.stroke()}for(let le=32;le<ve;le+=32){let it=Math.round(De(le))+.5;E.beginPath(),E.moveTo(0,it),E.lineTo(J,it),E.stroke()}let Oe=P.filter(le=>!le.is_default_space);for(let le of Oe){let it=Ce(le.min_x),Qe=De(le.max_y),pt=Math.max(2,(le.max_x-le.min_x+1)/re*J),Ot=Math.max(2,(le.max_y-le.min_y+1)/ve*N),Qt=y?.area_id===le.area_id,vt=F?.area_id===le.area_id;Qt?(E.fillStyle="rgba(56, 189, 248, 0.42)",E.strokeStyle="#7dd3fc",E.lineWidth=1.5):vt?(E.fillStyle=le.is_ruin?"rgba(251, 191, 36, 0.45)":"rgba(56, 189, 248, 0.34)",E.strokeStyle=le.is_ruin?"#fde68a":"#bae6fd",E.lineWidth=1.25):le.is_ruin?(E.fillStyle="rgba(245, 158, 11, 0.28)",E.strokeStyle="rgba(251, 191, 36, 0.72)",E.lineWidth=1):(E.fillStyle="rgba(45, 212, 191, 0.2)",E.strokeStyle="rgba(45, 212, 191, 0.55)",E.lineWidth=1),E.fillRect(it,Qe,pt,Ot),E.strokeRect(it+.5,Qe+.5,Math.max(1,pt-1),Math.max(1,Ot-1))}for(let le of this.liveClients){if(le.z!==c||typeof le.x!="number"||typeof le.y!="number")continue;let it=Ce(le.x+.5),Qe=De(le.y-.5);E.fillStyle="#22c55e",E.beginPath(),E.arc(it,Qe,3.5,0,Math.PI*2),E.fill(),E.strokeStyle="#052e16",E.lineWidth=1,E.stroke()}let he=Je();if(he&&he.z===c){let le=Ce(he.x),it=De(he.y+he.height-1),Qe=Math.max(3,he.width/re*J),pt=Math.max(3,he.height/ve*N);E.save(),E.strokeStyle="#38bdf8",E.lineWidth=2,E.setLineDash([4,3]),E.strokeRect(le+1,it+1,Math.max(2,Qe-2),Math.max(2,pt-2)),E.restore()}E.fillStyle="rgba(226, 232, 240, 0.75)",E.font="10px ui-monospace, SFMono-Regular, monospace";let Fe=t.find(le=>le.z===c);E.fillText(`Z${c}${Fe&&Fe.name!==`Z${c}`?` · ${Fe.name}`:""}`,6,13),M?(E.fillStyle="rgba(15, 23, 42, 0.72)",E.fillRect(0,N/2-14,J,28),E.fillStyle="#cbd5e1",E.textAlign="center",E.fillText(V("正在扫描 Z 层区域分布…","Scanning Z-level areas…"),J/2,N/2+4),E.textAlign="start"):Oe.length===0&&!m&&(E.fillStyle="rgba(148, 163, 184, 0.75)",E.textAlign="center",E.fillText(V("该层无命名区域（可拉整层）","No named areas (pull full Z)"),J/2,N/2+4),E.textAlign="start")},hi=E=>{let J=k.getBoundingClientRect();if(!J.width||!J.height)return null;let N=(E.clientX-J.left)/J.width,re=(E.clientY-J.top)/J.height,ve=1+N*this.liveMaxX,Ce=this.liveMaxY-re*this.liveMaxY,De=null,Oe=1/0;for(let he of P)if(!he.is_default_space&&ve>=he.min_x-2&&ve<=he.max_x+2&&Ce>=he.min_y-2&&Ce<=he.max_y+2){let Fe=he.width*he.height;Fe<Oe&&(De=he,Oe=Fe)}return De};k.onmousemove=E=>{let J=hi(E);J?.area_id!==F?.area_id&&(F=J,$e()),J?(k.style.cursor="pointer",C.textContent=`${J.is_ruin?"[遗迹] ":""}${J.name} (${J.min_x}..${J.max_x}, ${J.min_y}..${J.max_y})`):(k.style.cursor="default",C.textContent=V("点击预览中的色块可直接选中对应遗迹或区域","Click any box on the Z-level preview to select an area/ruin"))},k.onmouseleave=()=>{F&&(F=null,$e())},k.onclick=E=>{let J=hi(E);J&&(y=J,l!=="ruin_area"&&(l="ruin_area",Z.value="ruin_area",We()),Ne(),Xe())};let Ne=()=>{if(oe.replaceChildren(),M){oe.append(Ie(V("正在扫描该 Z 层的所有遗迹与区域…","Scanning areas & ruins on this Z-level…")));return}if(m){let N=u("button","wb-mini-btn",V("改用「整层快照」拉回","Switch to Full Z-Level"));N.type="button",N.onclick=()=>{l="full_z",Z.value="full_z",We()};let re=u("button","wb-mini-btn",V("改用「以玩家为中心」","Switch to Around Player"));re.type="button",re.onclick=()=>{l="around_player",Z.value="around_player",We()},oe.append(u("div","wb-pull-area-err muted",m),st(N,re));return}let E=x.trim().toLowerCase(),J=P.filter(N=>E?N.name.toLowerCase().includes(E)||N.path.toLowerCase().includes(E):!N.is_default_space);if(J.length===0){oe.append(Ie(E?V("未找到匹配的区域。","No matching areas found."):V("该 Z 层没有检测到特殊遗迹/命名区域，可切换「整层快照」直接拉满整层。","No named areas/ruins found on this Z-level; switch to Full Z-Level Snapshot.")));return}for(let N of J.slice(0,160)){let re=y?.area_id===N.area_id,ve=u("button",`wb-pull-area-item ${re?"is-selected":""}`,u("div","wb-pull-area-top",N.is_ruin?u("span","wb-pull-ruin-tag",V("遗迹","RUIN")):null,u("strong","",N.name),u("span","wb-pull-area-dim mono",`${N.width}×${N.height} · ${N.tile_count}格`)),u("div","wb-pull-area-sub mono muted",`${N.path}  (${N.min_x}..${N.max_x}, ${N.min_y}..${N.max_y})`));ve.type="button",ve.onclick=()=>{y=N,Ne(),Xe()},oe.append(ve)}},xe=async E=>{M=!0,m="",P=[],y=null,Ne(),Xe();try{let J=await W.request("atelier/live/areas",{query:{z:E},signal:this.signal});if(this.signal.aborted)return;P=Array.isArray(J?.areas)?J.areas:[],y=P.find(N=>!N.is_default_space)??P[0]??null}catch(J){if(this.signal.aborted)return;let N=J.status,re=J.message||"";m=N===404||N===405||/POST required/i.test(re)?V("当前运行中的游戏服务端尚未重启加载 /admin/map/areas 接口（本局结束或重启后会自动列出所有 Z 层名称与拉瓦兰/太空遗迹）。现在可点击下方按钮直接使用「整层快照」或「以玩家为中心」拉回：","Running game server binary does not expose /admin/map/areas yet (restart/next round enables Z-level names & ruin listing). Use Full Z-Level or Around Player below:"):re||h("error")}finally{M=!1,Ne(),Xe()}},We=()=>{if(ie.hidden=l!=="ruin_area",ne.hidden=l!=="around_player",R.disabled=l==="around_player",(l==="full_z"||l==="ruin_area")&&(d="virtual",G.value="virtual"),l==="around_player"){U();let E=this.liveClients.find(J=>J.ckey===K.value);E&&typeof E.z=="number"&&E.z>=1&&(c=E.z,R.value=String(c))}Xe()},Xe=()=>{let E=Je();if(!E){q.textContent=V("请先选择要拉回的目标区域或在线玩家。","Select a target area or online player first."),pe.disabled=!0,$e();return}let J=Math.ceil(E.width/Gt),N=Math.ceil(E.height/Gt),re=J*N,ve=!e.isLiveSnapshot&&E.x+E.width-1<=e.width&&E.y+E.height-1<=e.height,Ce=G.querySelector('option[value="current"]');Ce&&(Ce.disabled=!ve),!ve&&d==="current"&&(d="virtual",G.value="virtual"),q.textContent=V(`拉取坐标：X ${E.x}..${E.x+E.width-1}, Y ${E.y}..${E.y+E.height-1}, Z=${E.z} (${E.width}×${E.height}，分 ${re} 块无卡顿拉取)`,`Target: X ${E.x}..${E.x+E.width-1}, Y ${E.y}..${E.y+E.height-1}, Z=${E.z} (${E.width}×${E.height}, ${re} chunk${re>1?"s":""})`),pe.disabled=S,$e()};R.onchange=()=>{c=Number(R.value)||1,xe(c)},Z.onchange=()=>{l=Z.value,We(),P.length===0&&!M&&!m&&xe(c)},ee.oninput=()=>{x=ee.value,Ne()},Le.onclick=()=>{xe(c)};let Jt=Ft(V("从实机世界拉回地图","Pull Map from Live Server"),u("div","wb-pull-modal stack",T,st(Ge(V("目标实机 Z 层","Target Live Z-Level"),R),Ge(V("拉回方式","Pull Scope"),Z)),u("div","wb-pull-body",u("div","wb-pull-controls stack",ie,ne),A),st(Ge(V("实体过滤","Capture Filter"),te),Ge(V("打开方式","Destination"),G)),q,$,st(ke,pe)));Jt.classList.add("wb-dialog","wb-pull-dialog"),ke.onclick=()=>{w?.abort(),Jt.close()},Jt.addEventListener("close",()=>{w?.abort()}),pe.onclick=async()=>{let E=Je();if(!(!E||S)){S=!0,this.busyAction=!0,w=new AbortController,pe.disabled=!0,$.hidden=!1,Te.style.width="0%",Re.textContent=V("准备拉取…","Starting capture…"),this.renderBar();try{let{tiles:J,capturedCount:N}=await this.captureRectChunked({x:E.x,y:E.y,z:E.z,width:E.width,height:E.height,stripRuntimeNoise:p,cancelSignal:w.signal,onProgress:(re,ve)=>{let Ce=ve>0?Math.round(re/ve*100):100;Te.style.width=`${Ce}%`,Re.textContent=V(`正在拉回区块 ${re} / ${ve} (${Ce}%)…`,`Capturing chunk ${re} / ${ve} (${Ce}%)…`)}});if(this.signal.aborted||w.signal.aborted)return;if(d==="virtual"&&this.cb.onAdoptVirtualDoc){let re=t.find(Ce=>Ce.z===E.z),ve=lt.createLiveSnapshot({width:E.width,height:E.height,liveZ:E.z,liveOriginX:E.x,liveOriginY:E.y,title:`${E.label} (${E.x},${E.y} Z${E.z})`,zLabel:re?`Z${E.z} · ${re.name}`:`Live Z${E.z}`,tiles:J});await this.cb.onAdoptVirtualDoc(ve),O(V(`已将实机 Z${E.z} (${E.width}×${E.height}，${N} 格) 打开为只读导出快照`,`Opened live Z${E.z} (${E.width}×${E.height}, ${N} tiles) as export-only snapshot`))}else{let re=this.resolveEditorZ(E.z,e.z),ve=0;e.beginBatch("live_capture");try{for(let Ce=0;Ce<E.height;Ce++)for(let De=0;De<E.width;De++){let Oe=J[Ce*E.width+De];Oe&&e.hasZLoaded(re)&&e.setTileStack(E.x+De,E.y+Ce,Oe,re)&&ve++}}finally{e.commitBatch()}ve>0&&this.cb.onDocMutated(),O(V(`已拉回 ${ve} 格到当前画布 (X ${E.x}..${E.x+E.width-1}, Y ${E.y}..${E.y+E.height-1}, Z${E.z})`,`Pulled ${ve} tiles into canvas (X ${E.x}..${E.x+E.width-1}, Y ${E.y}..${E.y+E.height-1}, Z${E.z})`))}Jt.close()}catch(J){!this.signal.aborted&&!w.signal.aborted&&O(J.message||h("error"),!0)}finally{S=!1,this.busyAction=!1,w=null,$.hidden=!0,pe.disabled=!1,this.renderBar()}}},We(),xe(c)}async captureFromLive(){this.openLivePullDialog()}applyCaptureResponse(e,t,i,n,r,o,s){if(!t||typeof t!="object")return 0;let c=0;e.beginBatch("live_capture");try{let l=Array.isArray(t.tiles)?t.tiles:Array.isArray(t.edits)?t.edits:null;if(l)for(let d=0;d<l.length;d++){let p=l[d];if(p){if(!Array.isArray(p)&&typeof p=="object"&&"stack"in p){let f=p,g=Number(f.x),y=Number(f.y),x=f.z!==void 0?this.resolveEditorZ(Number(f.z),r):r,m=(Array.isArray(f.stack)?f.stack:[]).map(Qr).filter(P=>P!==null);Number.isFinite(g)&&Number.isFinite(y)&&m.length>0&&e.hasZLoaded(x)&&e.setTileStack(g,y,m,x)&&c++;continue}if(Array.isArray(p)&&d<o*s){let f=d%o,g=Math.floor(d/o),y=i+f,x=n+g,M=p.map(Qr).filter(m=>m!==null);M.length>0&&e.hasZLoaded(r)&&e.setTileStack(y,x,M,r)&&c++}}}}finally{e.commitBatch()}return c}async setLiveVar(e,t,i){if(t.trim())try{if(await W.request("atelier/live/vv/set",{method:"POST",body:{id:/^\d+$/.test(e)?Number(e):e,var:t.trim(),value:i},signal:this.signal}),this.signal.aborted)return;O(`VV ${t.trim()} = ${i}`),await this.inspectLiveObj(e)}catch(n){this.signal.aborted||O(n.message||h("error"),!0)}}async spawnActiveBrushLive(){if(!this.vvTile)return;let e=this.cb.getActiveBrush();try{let t=this.resolveLiveTileCoords(this.vvTile.x,this.vvTile.y,this.vvTile.z);if(await W.request("atelier/live/vv/spawn",{method:"POST",body:{path:e.path,x:t.x,y:t.y,z:t.z,...e.vars.length?{vars:e.vars}:{}},signal:this.signal}),this.signal.aborted)return;O(h("liveVvSpawned").replace("{path}",e.path)),await this.inspectLiveTile(this.vvTile.x,this.vvTile.y,this.vvTile.z)}catch(t){this.signal.aborted||O(t.message||h("error"),!0)}}async deleteLiveAtom(e){try{if(await W.request("atelier/live/vv/delete",{method:"POST",body:{id:typeof e=="string"&&/^\d+$/.test(e)?Number(e):e},signal:this.signal}),this.signal.aborted)return;this.vvSelectedId===String(e)&&(this.vvSelectedId=null,this.vvSelectedObj=null),O(h("liveVvDeleted").replace("{id}",String(e))),this.vvTile&&await this.inspectLiveTile(this.vvTile.x,this.vvTile.y,this.vvTile.z)}catch(t){this.signal.aborted||O(t.message||h("error"),!0)}}renderBar(e=!0){if(!e&&this.renderedPhase===this.phase){let H=document.activeElement,q=H!==null&&this.barEl.contains(H)&&(H instanceof HTMLInputElement||H instanceof HTMLSelectElement);if(this.phase==="ready"&&q&&this.statusPillEl){let $=(this.paused?h("livePausedStatus"):h("liveRunningStatus")).replace("{tick}",String(this.tick));if(this.statusPillEl.textContent=$,this.statusPillEl.className=`wb-live-pill ${this.paused?"is-paused":"is-running"} mono`,this.pushBtnEl){let Te=this.cb.getDoc().totalChangedTiles,Re=Te>0?`${h("livePushMap")} (${Te})`:h("livePushMap");this.pushBtnEl.textContent="↑ "+Re}return}if(this.phase==="booting"&&this.bootTailEl){this.bootPillEl&&(this.bootPillEl.textContent=this.formatBootPillText()),this.bootTailEl.textContent=this.bootLogs[this.bootLogs.length-1]??"",this.bootLogsEl&&(this.bootLogsEl.textContent=this.bootLogs.length?this.bootLogs.join(`
`):h("liveBootingWait"),this.bootLogsEl.scrollTop=this.bootLogsEl.scrollHeight);return}}if(this.renderedPhase=this.phase,this.statusPillEl=null,this.pushBtnEl=null,this.bootPillEl=null,this.bootTailEl=null,this.bootLogsEl=null,this.barEl.dataset.phase=this.phase,this.phase==="idle"){let H=this.studioInstances.length>0,q=[];if(H){if(this.studioInstances.length>1){let xe=u("select","wb-live-snap-sel mono");for(let We of this.studioInstances)xe.add(new Option(We.name||We.id,We.id));xe.value=this.selectedStudioInstanceId||this.studioInstances[0].id,xe.onchange=()=>{this.selectedStudioInstanceId=xe.value},q.push(xe)}let $e=this.studioInstances.find(xe=>xe.id===this.selectedStudioInstanceId)??this.studioInstances[0],hi=this.studioInstances.length===1&&$e?.name?`${h("liveLinkStudioBtn")}: ${$e.name}`:h("liveLinkStudioBtn"),Ne=u("button","wb-live-btn primary",hi);Ne.type="button",Ne.title=h("liveLinkStudioTip"),Ne.disabled=this.busyAction,Ne.onclick=()=>{this.attachStudioInstance($e?.id)},q.push(Ne,u("span","wb2-sep"))}let $=u("button",`wb-live-btn ${H?"":"primary"}`,h("liveLaunchManaged"));$.type="button",$.disabled=this.busyAction,$.onclick=()=>{this.startManaged()};let Te=de(this.attachUrlValue,"text");Te.className="wb-live-url-inp mono",Te.placeholder="http://127.0.0.1:8380",Te.oninput=()=>{this.attachUrlValue=Te.value};let Re=de(this.attachTokenValue,"password");Re.className="wb-live-tok-inp mono",Re.placeholder=h("liveAdminTokenOpt"),Re.oninput=()=>{this.attachTokenValue=Re.value};let pe=u("button","wb-live-btn",h("liveAttachBtn"));pe.type="button",pe.disabled=this.busyAction,pe.onclick=()=>{this.attachExisting()},Te.onkeydown=Re.onkeydown=$e=>{$e.key==="Enter"&&($e.preventDefault(),this.attachExisting())};let ke=u("button","wb-icon-mini","×");ke.type="button",ke.title=h("close"),ke.onclick=()=>{this.barOpen=!1,this.barEl.hidden=!0,this.cb.onStateChanged()};let U=this.cb.getIndex()?.dme,Je=U?u("span","wb-live-dme-hint mono",U.split(/[\\/]/).at(-1)||U):null;this.barEl.replaceChildren(u("div","wb-live-bar-row",u("span","wb-live-pill is-idle",h("liveMode")),...q,$,Je,u("span","wb2-sep"),u("span","wb-live-lbl",h("liveAttachLabel")),Te,Re,pe,u("span","wb-live-spacer"),ke));return}if(this.phase==="booting"){let H=u("button","wb-live-btn",this.logsExpanded?h("liveHideLogs"):h("liveShowLogs"));H.type="button",H.onclick=()=>{this.logsExpanded=!this.logsExpanded,this.renderBar()};let q=u("button","wb-live-btn danger",h("liveStop"));q.type="button",q.disabled=this.stopping,q.onclick=()=>{this.stop()};let $=u("span","wb-live-pill is-booting",this.formatBootPillText()),Te=this.bootLogs.length?this.bootLogs.join(`
`):h("liveBootingWait"),Re=u("span","wb-live-boot-tail mono",this.bootLogs[this.bootLogs.length-1]??""),pe=this.logsExpanded?u("pre","wb-live-logs mono",Te):null;this.bootPillEl=$,this.bootTailEl=Re,this.bootLogsEl=pe;let ke=u("div","wb-live-bar-row",u("span","wb-live-spinner"),$,Re,u("span","wb-live-spacer"),H,q);pe?this.barEl.replaceChildren(ke,pe):this.barEl.replaceChildren(ke),pe&&(pe.scrollTop=pe.scrollHeight);return}if(this.phase==="error"){let H=u("button","wb-live-btn primary",h("liveRetry"));H.type="button",H.onclick=()=>{this.startManaged()};let q=u("button","wb-live-btn",h("liveBackIdle"));q.type="button",q.onclick=()=>{this.phase="idle",this.errorMsg="",this.renderBar(),this.cb.onStateChanged()};let $=this.bootLogs.length?u("pre","wb-live-logs mono",this.bootLogs.slice(-30).join(`
`)):null,Te=u("div","wb-live-bar-row",u("span","wb-live-pill is-error",h("liveError")),u("span","wb-live-err-msg",this.errorMsg),u("span","wb-live-spacer"),H,q);$?this.barEl.replaceChildren(Te,$):this.barEl.replaceChildren(Te);return}let t=(this.paused?h("livePausedStatus"):h("liveRunningStatus")).replace("{tick}",String(this.tick)),i=u("span",`wb-live-pill ${this.paused?this.isAttachedExternal()?"is-error":"is-paused":"is-running"} mono`,this.paused&&this.isAttachedExternal()?V(`⚠ 在线服已暂停 · ${t}`,`⚠ LIVE SERVER PAUSED · ${t}`):t);this.statusPillEl=i;let n=u("button",`wb-live-btn ${this.paused?"primary":""}`,this.paused&&this.isAttachedExternal()?V("立即恢复运行","Resume Live Server"):this.paused?h("liveResume"):h("livePause"));n.type="button",n.disabled=this.busyAction,n.onclick=()=>{this.togglePauseResume()};let r=u("button","wb-live-btn mono","+1");r.type="button",r.title=h("liveStep1Tip"),r.disabled=this.busyAction,r.onclick=()=>{this.stepTicks(1)};let o=u("button","wb-live-btn mono","+10");o.type="button",o.title=h("liveStep10Tip"),o.disabled=this.busyAction,o.onclick=()=>{this.stepTicks(10)};let s=de(this.checkpointInputValue,"text");s.className="wb-live-ck-inp mono",s.placeholder=`pre-test-${this.checkpointSeq}`,s.oninput=()=>{this.checkpointInputValue=s.value};let c=u("button","wb-live-btn",h("liveSaveCheckpoint"));c.type="button",c.disabled=this.busyAction,c.onclick=()=>{this.saveCheckpoint()};let l=u("select","wb-live-snap-sel mono");if(this.snapshots.length===0)l.add(new Option(h("liveNoSnapshotsOpt"),"")),l.disabled=!0;else{for(let H of this.snapshots)l.add(new Option(H,H));(!this.selectedSnapshot||!this.snapshots.includes(this.selectedSnapshot))&&(this.selectedSnapshot=this.snapshots[this.snapshots.length-1]),l.value=this.selectedSnapshot,l.onchange=()=>{this.selectedSnapshot=l.value}}let d=u("button","wb-live-btn wb-live-rewind",h("liveRewind"));d.type="button",d.disabled=this.busyAction||this.snapshots.length===0,d.onclick=()=>{this.rewindCheckpoint()};let p=this.cb.getDoc().totalChangedTiles,f=p>0?`${h("livePushMap")} (${p})`:h("livePushMap"),g=u("button",`wb-live-btn ${p>0?"primary":""}`,"↑ "+f);g.type="button",g.title=h("livePushTip"),g.disabled=this.busyAction,g.onclick=()=>{this.pushEditsToLive()},this.pushBtnEl=g;let y=u("button","wb-live-btn","↓ "+h("liveCaptureMap"));y.type="button",y.title=h("liveCaptureTip"),y.disabled=this.busyAction,y.onclick=()=>{this.captureFromLive()};let x=this.liveClients.length>0?` (${this.liveClients.length})`:"",M=u("button","wb-live-btn",V(`角色工具${x}`,`Actor Tools${x}`)+(this.actorToolsOpen?" ▴":" ▾"));M.type="button",M.setAttribute("aria-pressed",String(this.actorToolsOpen)),M.title=V("按指定玩家执行定位、传送、观察者切换或生成测试角色（不会误操作其他在线玩家）","Locate, teleport, switch ghost, or spawn a test character for an explicitly selected player"),M.onclick=()=>{this.actorToolsOpen=!this.actorToolsOpen,this.actorToolsOpen&&this.refreshLiveClients(!0),this.renderBar(!0),this.cb.onStateChanged()};let m=Jr(this.httpUrl),P=cn()?u("button","wb-live-btn wb-live-ctrl-native",V("原生窗口","Native Window")):null;P&&(P.type="button",P.title=m?V("当前远程实例仅绑定回环地址 127.0.0.1，未配置公开 URL（请在服主台设置 public_url）","Remote target is bound to loopback without a public_url (configure public_url in Operator)"):V("在独立原生 wgpu 客户端窗口中运行实时映射测试","Open Live Mapping in native wgpu client window"),P.disabled=!this.httpUrl||m,P.onclick=()=>this.openNativeGameWindow());let S=u("button","wb-live-btn",h("liveSplitToggle"));S.type="button",S.setAttribute("aria-pressed",String(this.splitOpen)),S.disabled=!this.httpUrl,S.onclick=()=>this.setSplitOpen(!this.splitOpen);let w=u("a","wb-live-btn wb-live-link","↗ "+h("liveOpenTab"));this.httpUrl&&!m?(w.href=po(this.httpUrl),w.target="_blank",w.rel="noopener noreferrer",w.onclick=H=>{if(cn()){H.preventDefault();let q=w.href;if(q){let $=window.location.origin&&window.location.origin!=="null"?window.location.origin:"*";window.parent.postMessage({type:"dmrun:open-external-url",url:q},$)}}}):(w.setAttribute("aria-disabled","true"),m&&(w.title=V("当前实例仅绑定回环地址 127.0.0.1，未配置公开 URL（请在服主台设置 public_url）","Target is bound to loopback without a public_url (configure public_url in Operator)")));let T=u("button","wb-live-btn",h("liveVvBtn"));T.type="button",T.onclick=()=>{this.cb.onRequestVvFocus();let H=this.cb.getSelectedTile();H&&this.inspectLiveTile(H.x,H.y,this.cb.getDoc().z)};let _=u("button","wb-live-btn danger",this.sessionMode==="attached"?h("liveDetach"):h("liveStop"));_.type="button",_.disabled=this.busyAction,_.onclick=()=>{this.stop()};let k=this.instanceName?u("span","wb-live-dme-hint mono",this.instanceName):null,C=this.liveCurrentMap?.map_files?.filter(H=>!!(H&&H.trim()))??[],A=C.length>0&&this.cb.onOpenWorkspaceMap?(()=>{let H=this.liveCurrentMap?.name||C[0].split("/").at(-1)||C[0],q=u("button","wb-live-btn",V(`打开实机图: ${H}`,`Open Live Map: ${H}`));return q.type="button",q.disabled=this.busyAction,q.title=V(`打开实机当前加载的源码地图：${C[0]}`,`Open the active live station source map: ${C[0]}`),q.onclick=()=>{this.openLiveServerMap()},q})():null,F=this.liveMaxZ>1?u("span","wb-live-dme-hint mono",V(`${this.liveMaxZ} 层 Z`,`${this.liveMaxZ} Z-lvls`)):null,R=u("div","wb-live-bar-row",i,k,F,A,u("div","wb-live-grp",g,y),u("span","wb2-sep"),u("div","wb-live-grp",S,w,P,T),u("span","wb2-sep"),u("div","wb-live-grp",n,r,o),u("span","wb2-sep"),u("div","wb-live-grp",s,c,l,d),u("span","wb2-sep"),u("div","wb-live-grp",M,_));if(!this.actorToolsOpen){this.barEl.replaceChildren(R);return}let Z=u("select","wb-live-snap-sel wb-live-client-sel mono");Z.add(new Option(this.liveClients.length===0?V("暂无在线客户端","No connected clients"):V("— 请选择目标玩家 —","— Select target player —"),""));for(let H of this.liveClients){let q=typeof H.x=="number"&&typeof H.y=="number"&&typeof H.z=="number"?` (${H.x},${H.y},Z${H.z})`:"",$=H.mob_name?` · ${H.mob_name}`:"";Z.add(new Option(`${H.key||H.ckey}${$}${q}`,H.ckey))}Z.value=this.selectedClientCkey,Z.onchange=()=>{this.selectedClientCkey=Z.value,this.renderBar(!0),this.renderVvPanel()};let te=u("button","wb-live-btn","↻");te.type="button",te.title=V("刷新在线玩家列表","Refresh connected clients"),te.onclick=()=>{this.refreshLiveClients(!0)};let G=this.getSelectedClientInfo(),ie=!this.busyAction&&!!this.httpUrl&&(!!this.selectedClientCkey||this.sessionMode==="managed"&&this.liveClients.length<=1),ee=u("button","wb-live-btn",V("定位到地图","Locate on Map"));ee.type="button",ee.disabled=!G,ee.title=G?V(`将 2D 地图视角跳转到 ${G.key||G.ckey} 当前位置（只读）`,`Pan map editor to ${G.key||G.ckey} (read-only)`):V("先选择一名在线玩家","Select an online player first"),ee.onclick=()=>this.locateSelectedClientOnMap();let ae=u("button","wb-live-btn wb-live-ctrl-tp",V("传送目标至此格","Teleport Here"));ae.type="button",ae.disabled=!ie,ae.onclick=()=>{this.teleportToSelectedTile()};let Le=u("button","wb-live-btn wb-live-ctrl-ghost",V("切为自由视角","Free Ghost"));Le.type="button",Le.disabled=!ie,Le.onclick=()=>{this.controlGhostAtTarget()};let oe=u("button","wb-live-btn wb-live-ctrl-human",V("生成并操控角色","Spawn Human"));oe.type="button",oe.disabled=!ie,oe.onclick=()=>{this.controlHumanAtTarget()};let ne=()=>{let H=this.resolveControlTargetCoords(),q=this.resolveLiveTileCoords(H.x,H.y,H.z),$=G?G.key||G.ckey:V("当前目标玩家","selected player"),Te=V("请先在左侧选择目标玩家","Select a target player on the left first");ae.title=ie?V(`将 ${$} 传送到 (${q.x}, ${q.y}, Z${q.z})`,`Teleport ${$} to (${q.x}, ${q.y}, Z${q.z})`):Te,Le.title=ie?V(`将 ${$} 切换为自由观察者视角 @ (${q.x}, ${q.y}, Z${q.z})`,`Switch ${$} to Free Ghost camera @ (${q.x}, ${q.y}, Z${q.z})`):Te,oe.title=ie?V(`在 (${q.x}, ${q.y}, Z${q.z}) 为 ${$} 生成可操控角色（将脱离其原身体）`,`Spawn & control a new human for ${$} at (${q.x}, ${q.y}, Z${q.z})`):Te};ne(),oe.onmouseenter=Le.onmouseenter=ae.onmouseenter=ne;let K=u("div","wb-live-bar-row wb-live-actor-row",u("span","wb-live-lbl",V("目标玩家:","Target:")),Z,te,u("span","wb2-sep"),u("div","wb-live-grp",ee,ae,Le,oe),!G&&this.liveClients.length>0?u("span","wb-live-dme-hint",V("需显式选择目标玩家才可执行角色操作","Select a target player before running actor actions")):null);this.barEl.replaceChildren(R,K)}refreshLocale(){this.renderBar(!0),this.renderVvPanel()}renderVvPanel(){if(this.phase!=="ready"){let x=u("button","wb-mini-btn primary",h("liveOpenControls"));x.type="button",x.onclick=()=>this.openBar(),this.vvHeadEl.replaceChildren(u("div","wb-insp-head-top",u("strong","",h("liveVvTitle"))),Ie(h("liveVvInactiveHint"))),this.vvAtomsEl.replaceChildren(x),this.vvVarsEl.replaceChildren();return}let e=this.vvTile??(this.cb.getSelectedTile()?{...this.cb.getSelectedTile(),z:this.cb.getDoc().z}:null),t=u("button","wb-mini-btn","↻");t.type="button",t.title=h("liveVvRefresh"),t.disabled=!e||this.vvTileLoading,t.onclick=()=>{e&&this.inspectLiveTile(e.x,e.y,e.z)};let i=u("button","wb-mini-btn primary-ghost","+ "+h("liveVvSpawnBrush"));i.type="button",i.title=this.cb.getActiveBrush().path,i.disabled=!e,i.onclick=()=>{this.spawnActiveBrushLive()};let n=e?this.resolveLiveTileCoords(e.x,e.y,e.z):null;this.vvHeadEl.replaceChildren(u("div","wb-insp-head-top",u("strong","",h("liveVvTitle")),e&&n?wt(n.x!==e.x||n.y!==e.y?`(${n.x}, ${n.y}, Z${n.z})`:n.z!==e.z?`(${e.x}, ${e.y}, Z${e.z}→${n.z})`:`(${e.x}, ${e.y}, Z${e.z})`):Ie(h("selectTileHint"))),u("div","wb-insp-head-meta",t,i));let r=u("div","wb-stack-list wb-vv-atom-list");if(this.vvTileLoading)r.append(Ie(h("loading")));else if(this.vvError)r.append(u("div","wb-vv-err",this.vvError));else if(!e)r.append(Ie(h("liveVvClickTileHint")));else if(this.vvAtoms.length===0)r.append(Ie(h("liveVvEmptyTile")));else for(let x of this.vvAtoms){let M=String(x.id),m=x.path||x.type||"/datum",P=x.kind||Ke(m),S=M===this.vvSelectedId,T=P!=="turf"&&P!=="area"?u("button","wb-icon-mini danger","×"):null;T&&(T.type="button",T.title=h("liveVvDeleteTip"),T.onclick=k=>{k.stopPropagation(),this.deleteLiveAtom(x.id)});let _=u("div","wb-stack-item wb-vv-atom"+(S?" is-selected":""),u("span","wb-vv-id mono",`#${M}`),u("div","wb-stack-info",u("div","wb-stack-name",x.name||m.split("/").at(-1)||m),u("div","wb-stack-path mono",m)),T);_.onclick=()=>{this.inspectLiveObj(M)},r.append(_)}if(this.vvAtomsEl.replaceChildren(u("div","wb-section-bar",u("h3","",`${h("liveVvAtoms")} (${this.vvAtoms.length})`)),r),!this.vvSelectedId){this.vvVarsEl.replaceChildren(Ie(h("liveVvPickAtomHint")));return}let o=this.vvSelectedObj,s=de(this.vvVarFilter,"search");s.className="wb-var-filter",s.placeholder=h("filterVars"),s.oninput=()=>{this.vvVarFilter=s.value,this.renderVvVarRows(l)};let c=u("button","wb-icon-mini","↻");c.type="button",c.title=h("liveVvRefresh"),c.onclick=()=>{this.vvSelectedId&&this.inspectLiveObj(this.vvSelectedId)};let l=u("div","wb-var-rows");this.vvObjLoading&&!o?l.append(Ie(h("loading"))):this.renderVvVarRows(l);let d=de("","text");d.className="mono",d.placeholder=h("varKey");let p=de("","text");p.className="mono",p.placeholder=h("varValue");let f=u("button","wb-mini-btn primary","✓");f.type="button",f.title=h("liveVvSetVar");let g=()=>{if(!this.vvSelectedId)return;let x=d.value.trim();if(!/^[A-Za-z_][A-Za-z0-9_]*$/.test(x)){O(h("invalidVarName"),!0);return}this.setLiveVar(this.vvSelectedId,x,p.value.trim()||"null"),d.value="",p.value=""};f.onclick=g,p.onkeydown=x=>{x.key==="Enter"&&(x.preventDefault(),g())};let y=[u("div","wb-section-bar",u("h3","",`${h("liveVvVars")} #${this.vvSelectedId}`),c)];if(o?.path&&y.push(u("div","wb-var-target mono",o.path)),o&&(o.path.startsWith("/mob")||o.kind==="mob")){let x=this.getSelectedClientInfo(),M=x?V(`附身控制（${x.key||x.ckey}）`,`Possess (${x.key||x.ckey})`):V("附身控制（需先选目标玩家）","Possess (select target first)"),m=u("button","wb-live-btn wb-live-possess-btn",M);m.type="button",m.title=x?V(`将 ${x.key||x.ckey} 切换到此生物 #${o.id} (${o.path})`,`Switch ${x.key||x.ckey} to possess #${o.id} (${o.path})`):V("点击前请先在「角色工具」中选择目标玩家，避免影响其他在线玩家","Choose a target player in Actor Tools first so other online players are not affected"),m.disabled=this.busyAction||!Number.isFinite(Number(o.id)),m.onclick=()=>{this.possessLiveMob(o.id)},y.push(u("div","wb-live-vv-actions",m))}y.push(s,l,u("div","wb-var-add-row",d,p,f)),this.vvVarsEl.replaceChildren(...y)}renderVvVarRows(e){let t=this.vvSelectedObj;if(!t){e.replaceChildren(Ie(h("loading")));return}let i=this.vvVarFilter.trim().toLowerCase(),n=i?t.vars.filter(l=>l.name.toLowerCase().includes(i)||l.value.toLowerCase().includes(i)):t.vars,r=n.filter(l=>l.isOwn),o=n.filter(l=>!l.isOwn),s=document.createDocumentFragment(),c=l=>{let d=de(l.value,"text");d.className="mono wb-vv-val-inp";let p=u("button","wb-icon-mini","✓");p.type="button",p.title=h("liveVvSetVar");let f=()=>{if(!this.vvSelectedId)return;let y=d.value.trim();y!==l.value&&this.setLiveVar(this.vvSelectedId,l.name,y||"null")};p.onclick=f,d.onkeydown=y=>{y.key==="Enter"&&(y.preventDefault(),f())};let g=u("div","wb-var-row"+(l.isOwn?" is-edited":""),u("div","wb-var-head",u("span","wb-var-name mono",l.name),l.defaultValue!==void 0&&l.isOwn?u("span","wb-var-def mono",`= ${l.defaultValue}`):null),u("div","wb-var-ctrl wb-vv-var-ctrl",d,p));s.append(g)};if(r.length>0){s.append(u("div","wb-var-group-title",`${h("liveVvOwnVars")} (${r.length})`));for(let l of r)c(l)}if(o.length>0){s.append(u("div","wb-var-group-title",`${h("liveVvDefaultVars")} (${o.length})`));let l=i?120:60;for(let d of o.slice(0,l))c(d);o.length>l&&s.append(Ie(h("moreVarsHint").replace("{n}",String(o.length-l))))}n.length===0&&s.append(Ie(h("noMatchingVars"))),e.replaceChildren(s)}wireSplitResizer(){let e=!1,t=0,i=0;this.splitResizerEl.addEventListener("pointerdown",r=>{r.button===0&&(e=!0,t=r.clientX,i=this.splitPaneEl.getBoundingClientRect().width||420,this.splitResizerEl.setPointerCapture(r.pointerId),this.splitResizerEl.classList.add("is-dragging"),this.iframeEl.style.pointerEvents="none")},{signal:this.signal}),this.splitResizerEl.addEventListener("pointermove",r=>{if(!e)return;let o=this.splitPaneEl.closest(".wb2");if(!o)return;let s=t-r.clientX,c=Math.max(320,Math.round(o.getBoundingClientRect().width*.65)),l=Math.max(260,Math.min(c,Math.round(i+s)));o.style.setProperty("--wb-live-w",`${l}px`)},{signal:this.signal});let n=()=>{e&&(e=!1,this.splitResizerEl.classList.remove("is-dragging"),this.iframeEl.style.pointerEvents="")};this.splitResizerEl.addEventListener("pointerup",n,{signal:this.signal}),this.splitResizerEl.addEventListener("pointercancel",n,{signal:this.signal})}};var ho=`/* DMRun World Studio 2.0 — 3-Pane SS13 Map Editor Workbench */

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
`;document.head.append(u("style","",ho));var Kt="dmrun.world2.autosave",ea="dmrun.world2.prefabs.local",pd="dmrun.world2.minimap.pos.v1",hd="dmrun.world2.hotbar.pos.v1",fd={1:"↑",2:"↓",4:"→",8:"←",5:"↗",6:"↘",9:"↖",10:"↙"},fo={brush:"M19 3c2-1 3 0 2 2L11 16l-4-4z M7 12c-4 0-3 6-5 8 3 0 8 1 9-4",line:"M5 17 17 5 M3 17h4v4H3z M17 3h4v4h-4z",connect:"M4 6h7v6h2v6h7 M4 6m-2 0a2 2 0 1 0 4 0a2 2 0 1 0-4 0 M20 18m-2 0a2 2 0 1 0 4 0a2 2 0 1 0-4 0 M11 12h4",rect:"M3 5h18v14H3z",rect_outline:"M4 5h16v14H4z M8 9h8v6H8z",fill:"m3 12 9-9 9 9-9 9z M6 2l7 7 M6 14h12 M21 16v5",erase:"m3 14 11-11 7 7-11 11H8z M8 9l7 7 M9 21h12",select:"M3 6V3h3M10 3h4M18 3h3v3M3 10v4M21 10v4M3 18v3h3M10 21h4M18 21h3v-3",paste:"M9 9h12v12H9z M15 6V3H3v12h3",inspect:"M19 11a8 8 0 1 0-16 0 8 8 0 0 0 16 0ZM17 17l5 5M8 11h6M11 8v6",pan:"M12 2v20M2 12h20M9 5l3-3 3 3M19 9l3 3-3 3M9 19l3 3 3-3M5 9l-3 3 3 3",undo:"m8 4-6 6 6 6 M3 10h12a6 6 0 0 1 6 6v3",redo:"m16 4 6 6-6 6 M21 10H9a6 6 0 0 0-6 6v3",rotate:"M3 4v6h6 M3 10a9 9 0 1 1 3 9",mirrorH:"M12 3v18 M4 8l5 4-5 4z M20 8l-5 4 5 4z",mirrorV:"M3 12h18 M8 4l4 5 4-5z M8 20l4-5 4 5z",grid:"M3 3h18v18H3z M9 3v18M15 3v18M3 9h18M3 15h18",layers:"M12 3 2 8l10 5 10-5-10-5z M2 13l10 5 10-5 M2 18l10 5 10-5",search:"M11 19a8 8 0 1 0 0-16 8 8 0 0 0 0 16z M21 21l-4.3-4.3",lint:"M12 2 2 20h20L12 2z M12 9v5 M12 17h.01",fit:"M9 3H3v6 M15 3h6v6 M9 21H3v-6 M15 21h6v-6",expand:"M3 9V3h6M15 3h6v6M3 15v6h6M15 21h6v-6",open:"M3 19V5h7l3 3h7v3M3 19l3-8h16l-3 8z",folder:"M3 7a2 2 0 0 1 2-2h5l2 2h7a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z",new:"M4 12h16M12 4v16",save:"M5 3h11l5 5v13H3V3h2z M7 3v6h9V3 M7 21v-7h10v7",export:"M12 3v12 M7 10l5 5 5-5 M4 17v4h16v-4",play:"M6 4v16l14-8z",panelLeft:"M3 4h18v16H3z M9 4v16",panelRight:"M3 4h18v16H3z M15 4v16",smart:"M13 2 3 14h7l-1 8 10-12h-7l1-8z",areaTint:"M12 3a9 9 0 1 0 9 9c0-1.5-1-2.5-2.5-2.5H16a2 2 0 0 1 0-4h2"};function Ee(a,e=16){let t=Si.services.svg;return t("svg",{viewBox:"0 0 24 24",width:String(e),height:String(e),stroke:"currentColor","stroke-width":"1.75","stroke-linecap":"round","stroke-linejoin":"round",fill:a==="play"?"currentColor":"none","aria-hidden":"true"},t("path",{d:fo[a]??fo.new}))}function ia(a,e){let t=typeof e=="string"?new Blob([e],{type:"application/octet-stream"}):e,i=URL.createObjectURL(t),n=u("a");n.download=a,n.href=i,document.body.append(n),n.click(),n.remove(),setTimeout(()=>URL.revokeObjectURL(i),6e4)}var bd=new Intl.Collator(void 0,{numeric:!0,sensitivity:"base"}).compare;function pn(a){if(a.path)return a.path.split(/[\\/]/).at(-1)?.replace(/\.dmm$/i,"")??"map";if(a.displayTitle){let e=a.displayTitle.replace(/[^\w.-]+/g,"_").replace(/^_+|_+$/g,"");if(e)return e}return"untitled"}function go(a){let e=a.toDraftSnapshot();ia(`${pn(a)}.draft.json`,JSON.stringify(e,null,2))}function bo(a,e){let t=[];for(let n=1;n<=a.height&&t.length<500;n++)for(let r=1;r<=a.width&&t.length<500;r++){let o=a.getStack(r,n);if(!o||o.length===0)continue;let s=0,c=0;for(let l of o)l.kind==="turf"&&s++,l.kind==="area"&&c++,e&&!e.types[l.path]&&l.path!=="/turf"&&l.path!=="/area"&&t.push({code:"unknown_type",severity:"warning",message:`Type not found in .dme index: ${l.path}`,x:r,y:n,z:a.z,path:l.path});s===0?t.push({code:"missing_turf",severity:"error",message:"Tile is missing a /turf",x:r,y:n,z:a.z}):s>1&&t.push({code:"duplicate_turf",severity:"warning",message:`Tile has ${s} /turf atoms`,x:r,y:n,z:a.z}),c===0?t.push({code:"missing_area",severity:"error",message:"Tile is missing an /area",x:r,y:n,z:a.z}):c>1&&t.push({code:"duplicate_area",severity:"warning",message:`Tile has ${c} /area atoms`,x:r,y:n,z:a.z})}return t}var St,qt,ir,nr=!1;W.worldDraft={confirmSwitch:()=>!St?.dirty||rt(h("discard"),{danger:!0}),forget:()=>{St=void 0,delete document.documentElement.dataset.worldDirty;try{sessionStorage.removeItem(Kt)}catch{}},recovery:()=>St?.dirty?mt(h("exportDraft"),()=>{St&&go(St)}):void 0};window.addEventListener("beforeunload",a=>{St?.dirty&&(a.preventDefault(),a.returnValue=!0)});function md(a){if(!(a instanceof HTMLElement))return!1;let e=a.tagName;return e==="INPUT"||e==="TEXTAREA"||e==="SELECT"||a.isContentEditable}var ta=!1;async function rr(a,e){if(W.demo)return null;if(ta)return{cancelled:!0};ta=!0;try{let t=await W.request("system/pick-path",{method:"POST",body:a,signal:e});return!t||typeof t!="object"?null:{path:t.path,relative_path:t.relative_path??null,in_workspace:!!t.in_workspace,cancelled:!!t.cancelled}}catch(t){let i=t.status;if(i===403||i===404||i===501)return null;throw t}finally{ta=!1}}function vo(a,e,t){let i=!!St,n=St??lt.createStarterStation();St=n;let r=qt,o=ss(),s="brush",c=!0,l=!1,d=n.zLevels.length>1,p=!0,f=!1,g="replace",y=D("/turf/closed/wall"),x=null,M=null,m=null,P=null,S=!1,w=null,T=!1,_=!1,k=!1,C=!1,A=!1,F="types",R="inspector",Z=!1,te=[],G=[],ie=!1,ee=!1,ae=!1,Le=()=>!!document.documentElement.lang?.toLowerCase().startsWith("zh"),oe=Jn(r),ne="cable",K={cable:0,pipe:0,disposal:0},H=oe.pipe[0]?.pipingLayer??2;function q(){let b=oe[ne],v=Math.max(0,Math.min(b.length-1,K[ne]??0)),L=b[v]??b[0];return{...L,pipingLayer:ne==="pipe"?H:L.pipingLayer}}let $=i&&ir?{...ir}:{x:n.width/2+.5,y:n.height/2+.5,zoom:32},Te=0,Re=0,pe=u("canvas","wb-canvas wb-map");pe.tabIndex=0,pe.setAttribute("role","application");let ke=()=>pe.focus({preventScroll:!0}),U=(b=!1)=>{Te||e.aborted||(Te=requestAnimationFrame(()=>{Te=0,!e.aborted&&Ro()}))},Je=new Dn(()=>U());r&&Je.setIndex(r);let $e=new Zn(pe,Je),hi=()=>{clearTimeout(Re),Re=window.setTimeout(()=>{if(!n.dirty){try{sessionStorage.removeItem(Kt)}catch{}return}try{let b=JSON.stringify(n.toDraftSnapshot());b.length<=262144&&sessionStorage.setItem(Kt,b)}catch{}},1200)},Ne=new Fn(Je,{onSelect:b=>{x=null,y=D(b),s==="inspect"||s==="pan"||s==="paste"||s==="select"||s==="connect"?Ze("brush"):Se(),ke()},onPinToHotbar:b=>{We.pinPath(b)}},e),xe=new Un(Je,{getDoc:()=>n,getFilter:()=>o,getIndex:()=>r,getActiveBrush:()=>ue(y),onMutated:()=>{Ve()},onPickPrefab:b=>{x=null,y=ue(b),Ne.revealPath(b.path),Ze("brush"),Se(),ke()},onCopyTileStamp:(b,v)=>{let L=ot(n.getStack(b,v));L&&(x=L,Ze("brush"),O(`${h("stamp")} (${b}, ${v})`),Se(),ke())}},e),We=new Yn(Je,{getIndex:()=>r,captureCurrent:()=>{if(x)return{kind:"stamp",stack:ot(x)??[],label:`${h("stamp")}(${x.length})`};let b=y.path.slice(y.path.lastIndexOf("/")+1)||y.path;return{kind:"prefab",prefab:ue(y),label:b.length>10?b.slice(0,9)+"…":b}},onActivateSlot:b=>{b.kind==="prefab"?(x=null,y=ue(b.prefab),Ne.setActivePath(y.path,!0)):x=ot(b.stack),s==="inspect"||s==="pan"||s==="erase"||s==="paste"||s==="connect"?Ze("brush"):Se(),ke()}},e),Xe=new qn({getDoc:()=>n,onJumpTo:(b,v,L)=>{hr(b,v,L)},onHighlightsChanged:()=>U(!0),onMutated:()=>Ve()},e);function Jt(){let b=pe.getBoundingClientRect(),v=b.width||640,L=b.height||480,I=v/Math.max(4,$.zoom)*.5,z=L/Math.max(4,$.zoom)*.5;return{minX:Math.max(1,Math.floor($.x-I)),maxX:Math.min(n.width,Math.ceil($.x+I)),minY:Math.max(1,Math.floor($.y-z)),maxY:Math.min(n.height,Math.ceil($.y+z))}}function E(){if(S&&P){let b=Jt();if(P.x>=b.minX&&P.x<=b.maxX&&P.y>=b.minY&&P.y<=b.maxY)return{x:Math.max(1,Math.min(n.width,Math.round(P.x))),y:Math.max(1,Math.min(n.height,Math.round(P.y))),z:n.z}}return{x:Math.max(1,Math.min(n.width,Math.round($.x))),y:Math.max(1,Math.min(n.height,Math.round($.y))),z:n.z}}function J(){if(m)return{x:Math.max(1,Math.min(n.width,m.x)),y:Math.max(1,Math.min(n.height,m.y)),z:n.z,width:Math.max(1,Math.min(64,m.width)),height:Math.max(1,Math.min(64,m.height))};let{minX:b,maxX:v,minY:L,maxY:I}=Jt();if(v-b+1>64){let z=Math.max(1,Math.min(n.width,Math.round($.x)));b=Math.max(1,Math.min(n.width-63,z-32)),v=Math.min(n.width,b+63)}if(I-L+1>64){let z=Math.max(1,Math.min(n.height,Math.round($.y)));L=Math.max(1,Math.min(n.height-63,z-32)),I=Math.min(n.height,L+63)}return{x:b,y:L,z:n.z,width:Math.max(1,Math.min(64,v-b+1)),height:Math.max(1,Math.min(64,I-L+1))}}let N=new Qn({getDoc:()=>n,getIndex:()=>r,getActiveBrush:()=>ue(y),getSelectedTile:()=>P?{...P}:null,isSelectedTileExplicit:()=>S,getControlTargetTile:()=>E(),getSelectionRect:()=>m?{...m}:null,getViewportCaptureBounds:()=>J(),onDocMutated:()=>Ve(),onStateChanged:()=>{Se(),U(!0)},onRequestVvFocus:()=>{A&&(A=!1,re.classList.remove("wb2-right-collapsed"),ei.setAttribute("aria-pressed","true")),or("live_vv")},onJumpToTile:(b,v,L)=>{hr(b,v,L)},onOpenWorkspaceMap:async b=>{n.dirty&&!await rt(h("discard"),{danger:!0,signal:e})||e.aborted||(await Tt(b,1),bt())},onAdoptVirtualDoc:async b=>{n.dirty&&!await rt(h("discard"),{danger:!0,signal:e})||e.aborted||(Ct(b),bt())},isWorkspaceReadonly:()=>ae},e),re=u("section","wb wb2"),ve=u("strong","wb-title"),Ce=u("span","wb2-chip mono"),De=dt([["1","Z1"]],"1");De.className="wb2-z-select mono",De.setAttribute("aria-label","Z-Level"),De.onchange=()=>{let b=Number(De.value);Number.isFinite(b)&&ba(b)};let Oe=u("button","wb2-chip-btn",Ee("layers",14),u("span","",h("multiZPreview")));Oe.type="button",Oe.dataset.action="multiZPreview",Oe.title=h("multiZPreviewTip"),Oe.hidden=n.zLevels.length<=1,Oe.onclick=()=>{d=!d,d&&Mn(),Se(),U(!1),ke()};let he=u("button","wb2-dme-badge mono",h("dmeIndexing"));he.type="button",he.title=h("reindexDme"),he.onclick=()=>{yi(!0)};let Fe=u("span","wb2-ro-badge mono");Fe.hidden=!0;let le=u("button","wb2-icon-btn",Ee("folder",15));le.type="button",le.dataset.action="switchWorkspace",le.title=h("switchWorkspace"),le.setAttribute("aria-label",h("switchWorkspace")),le.hidden=!!W.demo,le.onclick=()=>{pr()};let it=u("span","",h("saveMap")),Qe=u("button","wb2-cmd primary",Ee("save",15),it);Qe.type="button",Qe.dataset.action="save",Qe.title=`${h("saveMap")} (Ctrl+S)`,Qe.onclick=()=>{ma()};let pt=u("button","wb2-cmd",Ee("open",15),u("span","",h("openMap")));pt.type="button",pt.dataset.action="openMap",pt.title=`${h("openMap")} (Ctrl+O)`,pt.onclick=()=>ga();let Ot=u("button","wb2-cmd",Ee("new",15),u("span","",h("new")));Ot.type="button",Ot.dataset.action="newMap",Ot.onclick=()=>Eo();let Qt=u("button","wb2-cmd",Ee("export",15),u("span","",h("exportDmm")));Qt.type="button",Qt.dataset.action="export",Qt.onclick=()=>fr();let vt=u("button","wb2-cmd wb2-live-btn",Ee("play",14),u("span","",h("liveMode")));vt.type="button",vt.dataset.action="live",vt.onclick=()=>Ao();let jt=u("button","wb2-icon-btn",Ee("expand",16));jt.type="button",jt.dataset.action="expand",jt.title=h("expand"),jt.onclick=()=>{re.classList.toggle("wb-focus"),jt.setAttribute("aria-pressed",String(re.classList.contains("wb-focus"))),U(!1),ke()};let fi=u("button","wb2-icon-btn",Ee("panelLeft",16));fi.type="button",fi.title=h("toggleLeft"),fi.onclick=()=>{C=!C,re.classList.toggle("wb2-left-collapsed",C),fi.setAttribute("aria-pressed",String(!C)),U(!1)};let ei=u("button","wb2-icon-btn",Ee("panelRight",16));ei.type="button",ei.title=h("toggleRight"),ei.onclick=()=>{A=!A,re.classList.toggle("wb2-right-collapsed",A),ei.setAttribute("aria-pressed",String(!A)),U(!1)};let yo=u("header","wb2-topbar",u("div","wb2-top-left",fi,ve,Ce,De,Oe,he,Fe,le),u("div","wb2-top-right",pt,Ot,Qe,Qt,vt,jt,ei)),xo=[{id:"brush",icon:"brush",labelKey:"brush",key:"B"},{id:"line",icon:"line",labelKey:"line",key:"L"},{id:"connect",icon:"connect",labelKey:"connectTool",key:"C"},{id:"rect",icon:"rect",labelKey:"rect",key:"R"},{id:"rect_outline",icon:"rect_outline",labelKey:"rectOutline",key:""},{id:"fill",icon:"fill",labelKey:"fill",key:"F"},{id:"erase",icon:"erase",labelKey:"erase",key:"E"},{id:"select",icon:"select",labelKey:"selectBox",key:"S"},{id:"paste",icon:"paste",labelKey:"pasteSlot",key:"V"},{id:"inspect",icon:"inspect",labelKey:"inspect",key:"I"},{id:"pan",icon:"pan",labelKey:"pan",key:"Space"}],na=new Map,ra=u("div","wb2-tgroup");for(let b of xo){let v=u("button","wb2-tool-btn",Ee(b.icon,15));v.type="button",v.dataset.tool=b.id,v.title=`${h(b.labelKey)}${b.key?` (${b.key})`:""}`,v.setAttribute("aria-label",h(b.labelKey)),v.onclick=()=>{if(b.id==="paste"&&!M){O(h("blockHint"));return}Ze(b.id),ke()},na.set(b.id,v),ra.append(v)}let ti=u("button","wb2-tool-btn",Ee("undo",15));ti.type="button",ti.dataset.action="undo",ti.title=`${h("undo")} (Ctrl+Z)`,ti.onclick=()=>{n.undo()&&Ve(),ke()};let ii=u("button","wb2-tool-btn",Ee("redo",15));ii.type="button",ii.dataset.action="redo",ii.title=`${h("redo")} (Ctrl+Y)`,ii.onclick=()=>{n.redo()&&Ve(),ke()};let Ai=u("button","wb2-tool-btn",Ee("rotate",15));Ai.type="button",Ai.title=`${h("rotate")} (Q / R)`,Ai.onclick=()=>{mr(),ke()};let Ii=u("button","wb2-tool-btn",Ee("mirrorH",15));Ii.type="button",Ii.title=`${h("mirrorH")} (H)`,Ii.onclick=()=>{Pn("h"),ke()};let Ri=u("button","wb2-tool-btn",Ee("mirrorV",15));Ri.type="button",Ri.title=`${h("mirrorV")} (J)`,Ri.onclick=()=>{Pn("v"),ke()};let bi=u("button","wb2-chip-btn",h("pasteModeReplace"));bi.type="button",bi.hidden=!0,bi.onclick=()=>{g=g==="replace"?"overlay":"replace",Se()};let ni=u("button","wb2-chip-btn",Ee("smart",14),u("span","",h("smartReplace")));ni.type="button",ni.title=h("smartReplaceTip"),ni.onclick=()=>{c=!c,Se(),ke()};let ri=u("button","wb2-chip-btn",Ee("grid",14),u("span","",h("grid")));ri.type="button",ri.title=`${h("grid")} (G)`,ri.onclick=()=>{l=!l,Se(),U(!1),ke()};let Di=u("button","wb2-chip-btn",Ee("areaTint",14),u("span","",h("areaTint")));Di.type="button",Di.onclick=()=>{o.areaTint=!o.areaTint,o.areaLabels=o.areaTint,Se(),kn(),U(!1),ke()};let ct=u("div","wb2-layer-popover");ct.hidden=!0;let Mt=u("button","wb2-chip-btn",Ee("layers",14),u("span","",h("layerFilter")));Mt.type="button",Mt.onclick=b=>{b.stopPropagation(),ct.hidden=!ct.hidden,Mt.setAttribute("aria-pressed",String(!ct.hidden)),ct.hidden||kn()};let mi=u("button","wb2-chip-btn",Ee("search",14),u("span","",h("globalSearch")));mi.type="button",mi.title=`${h("globalSearch")} (Ctrl+F)`,mi.onclick=()=>{Xe.toggle(y.path)};let zi=u("button","wb2-chip-btn",Ee("lint",14),u("span","",h("lintMap")));zi.type="button",zi.dataset.action="lint",zi.onclick=()=>{ua()};let gi=u("button","wb2-tool-btn",Ee("fit",15));gi.type="button",gi.dataset.action="fit",gi.title=`${h("fit")} (0)`,gi.onclick=()=>{bt(),ke()};let wo=u("div","wb2-toolbar",ra,u("span","wb2-sep"),u("div","wb2-tgroup",ti,ii),u("span","wb2-sep"),u("div","wb2-tgroup",Ai,Ii,Ri,bi),u("span","wb2-sep"),u("div","wb2-tgroup",ni,ri,Di,Mt,mi,zi,gi)),hn=u("div","wb2-connect-bar");hn.hidden=!0;function Ht(){let b=[{id:"cable",labelKey:"connectKindCable"},{id:"pipe",labelKey:"connectKindPipe"},{id:"disposal",labelKey:"connectKindDisposal"}],v=u("div","wb2-connect-kinds");for(let X of b){let Q=u("button","wb2-connect-kind",h(X.labelKey));Q.type="button",Q.setAttribute("aria-pressed",String(ne===X.id)),Q.onclick=()=>{ne=X.id,Ht(),at(),U(!1),ke()},v.append(Q)}let L=oe[ne],I=Math.max(0,Math.min(L.length-1,K[ne]??0));K[ne]=I;let z=u("select","wb2-connect-preset mono");z.setAttribute("aria-label",h("connectPreset")),L.forEach((X,Q)=>{let Me=X.label?`${X.label} (${X.basePath.split("/").slice(-2).join("/")})`:X.basePath;z.add(new Option(Me,String(Q)))}),z.value=String(I),z.onchange=()=>{let X=Number(z.value)||0;K[ne]=X;let Q=L[X];ne==="pipe"&&Q?.pipingLayer&&(H=Q.pipingLayer),Ht(),at(),U(!1),ke()};let B=null;if(ne==="pipe"){B=u("div","wb2-connect-layers",u("span","wb2-connect-lbl",h("connectLayer")));for(let X of[1,2,3,4,5]){let Q=u("button","wb-pipe-pill"+(H===X?" is-active":""),`L${X}`);Q.type="button",Q.onclick=()=>{H=X,Ht(),at(),U(!1),ke()},B.append(Q)}}let Y=[u("span","wb2-connect-lbl",h("connectTool")),v,z];B&&Y.push(B),Y.push(u("span","wb2-connect-hint",h("connectHint"))),hn.replaceChildren(...Y)}Ht();let ai=u("span","wb2-tab-badge mono","");ai.hidden=!0;let Bi=u("button","wb2-tab is-active",h("tabTypes")),$i=u("button","wb2-tab",h("tabPrefabs")),Vi=u("button","wb2-tab",h("tabLint"),ai);Bi.type=$i.type=Vi.type="button";let fn=u("div","wb2-side-pane wb2-prefabs-pane"),bn=u("div","wb2-side-pane wb2-lint-pane");fn.hidden=!0,bn.hidden=!0;let mn=b=>{F=b,Bi.classList.toggle("is-active",b==="types"),$i.classList.toggle("is-active",b==="prefabs"),Vi.classList.toggle("is-active",b==="lint"),Ne.root.hidden=b!=="types",fn.hidden=b!=="prefabs",bn.hidden=b!=="lint",b==="prefabs"&&vi(),b==="lint"&&Wi()};Bi.onclick=()=>mn("types"),$i.onclick=()=>{mn("prefabs"),To()},Vi.onclick=()=>mn("lint");let ko=u("aside","wb2-left",u("div","wb2-side-tabs",Bi,$i,Vi),Ne.root,fn,bn),aa=u("div","wb2-resizer"),sa=u("div","wb2-resizer wb2-right-resizer");mo(aa,"--wb-left-w",210,460,1,e),mo(sa,"--wb-right-w",240,480,-1,e);let ft=u("canvas","wb2-minimap-canvas");ft.width=164,ft.height=164;let Oi=u("button","wb2-minimap-toggle","−");Oi.type="button",Oi.title="Minimap";let ar=u("div","wb2-minimap-bar",u("span","wb2-minimap-label",Xn(),u("span","mono","MAP")),Oi);ar.title=h("dragPanelTip");let oa=u("div","wb2-minimap",ar,ft);Oi.onclick=()=>{Z=!Z,ft.hidden=Z,Oi.textContent=Z?"+":"−",Z||U(!0)};let gn=!1,la=b=>{let v=ft.getBoundingClientRect();if(v.width<=0||v.height<=0)return;let L=Math.min(v.width/n.width,v.height/n.height),I=n.width*L,z=n.height*L,B=(v.width-I)*.5,Y=(v.height-z)*.5,X=Math.max(0,Math.min(1,(b.clientX-v.left-B)/Math.max(1,I))),Q=Math.max(0,Math.min(1,(b.clientY-v.top-Y)/Math.max(1,z)));$.x=1+X*Math.max(0,n.width-1),$.y=1+(1-Q)*Math.max(0,n.height-1),U(!1)};ft.addEventListener("pointerdown",b=>{b.button===0&&(gn=!0,ft.setPointerCapture(b.pointerId),la(b))},{signal:e}),ft.addEventListener("pointermove",b=>{gn&&la(b)},{signal:e}),ft.addEventListener("pointerup",()=>{gn=!1},{signal:e}),ft.addEventListener("pointercancel",()=>{gn=!1},{signal:e});let sr=u("div","wb2-viewport",pe,ct,Xe.root,oa,We.root);Hr(oa,ar,sr,pd,e),Hr(We.root,We.headEl,sr,hd,e);let ji=u("button","wb2-tab is-active",h("tabInspector")),vn=u("span","wb2-tab-badge mono","LIVE");vn.hidden=!0;let Hi=u("button","wb2-tab",h("tabLiveVv"),vn);ji.type=Hi.type="button",N.vvPanelEl.hidden=!0;function or(b){R=b,ji.classList.toggle("is-active",b==="inspector"),Hi.classList.toggle("is-active",b==="live_vv"),xe.root.hidden=b!=="inspector",N.vvPanelEl.hidden=b!=="live_vv",b==="live_vv"&&P&&N.isReady&&N.inspectLiveTile(P.x,P.y,n.z)}ji.onclick=()=>or("inspector"),Hi.onclick=()=>or("live_vv");let So=u("aside","wb2-right",u("div","wb2-side-tabs",ji,Hi),xe.root,N.vvPanelEl),Mo=u("div","wb2-workspace",ko,aa,sr,N.splitResizerEl,N.splitPaneEl,sa,So),ca=u("span","wb2-stat mono","X 1 Y 1 Z 1"),lr=u("button","wb2-stat-btn","−"),yn=u("button","wb2-stat-btn mono","100%"),cr=u("button","wb2-stat-btn","+");lr.type=yn.type=cr.type="button",lr.onclick=()=>br(1/1.25),cr.onclick=()=>br(1.25),yn.onclick=()=>{$.zoom=32,at(),U(!1)};let Ni=u("span","wb2-stat wb2-backend mono",$e.backend.toUpperCase());Ni.title=$e.backend==="webgl2"?h("backendWebgl2Tip"):h("backendCanvas2dTip");let xn=u("span","wb2-stat wb2-brush-stat mono",""),Pt=u("span","wb2-mod-pill","");Pt.hidden=!0;let dr=u("span","wb2-stat mono",""),da=u("span","wb2-stat mono",""),Po=u("footer","wb2-statusbar",u("div","wb2-stat-group",ca,u("div","wb2-zoom-ctrl",lr,yn,cr),Ni),u("div","wb2-stat-group",Pt,xn),u("div","wb2-stat-group",dr,da)),yt=u("div","wb-nodme-banner");yt.setAttribute("role","status"),yt.hidden=!0;let Zi=u("button","wb-nodme-dismiss","×");Zi.type="button",Zi.title=h("noDmeBannerDismiss"),Zi.setAttribute("aria-label",h("noDmeBannerDismiss")),Zi.onclick=()=>{nr=!0,yt.hidden=!0,U(!1)};let wn=u("button","wb-mini-btn primary",Ee("folder",13),u("span","",h("switchWorkspace")));wn.type="button",wn.hidden=!!W.demo,wn.onclick=()=>{pr()},yt.append(u("span","wb-nodme-pill mono",h("noDmeBannerTitle")),u("span","wb-nodme-msg",h("noDmeBannerBody")),wn,Zi),re.append(yo,wo,hn,N.barEl,yt,Mo,Po),a.replaceChildren(re);function kn(){let b=u("div","wb2-lp-presets"),v=["all","structure","atmos","power","areas","playview"];for(let B of v){let Y=u("button","wb-mini-btn",h(`preset_${B}`));Y.type="button",Y.onclick=()=>{o=os(B,o),kn(),Se(),U(!0)},b.append(Y)}let L=u("div","wb2-lp-table");L.append(u("div","wb2-lp-head",u("span","",h("layerFilter")),u("span","",h("visibleCol")),u("span","",h("lockedCol"))));for(let B of as){let Y=de("","checkbox");Y.checked=o.visible[B],Y.onchange=()=>{o.visible[B]=Y.checked,U(!0),xe.refresh()};let X=de("","checkbox");X.checked=o.locked[B],X.onchange=()=>{o.locked[B]=X.checked,xe.refresh()},L.append(u("div","wb2-lp-row",u("span","",h(`cat_${B}`)),Y,X))}let I=u("div","wb2-lp-pipes");for(let B of[1,2,3,4,5]){let Y=u("button","wb-pipe-pill"+(o.pipeLayers[B]?" is-active":""),`L${B}`);Y.type="button",Y.onclick=()=>{o.pipeLayers[B]=!o.pipeLayers[B],kn(),U(!1)},I.append(Y)}let z=u("button","wb-icon-mini","×");z.type="button",z.onclick=()=>{ct.hidden=!0,Mt.setAttribute("aria-pressed","false")},ct.replaceChildren(u("div","wb2-lp-top",u("strong","",h("layerFilter")),z),u("div","wb2-lp-sec-label",h("layerPreset")),b,L,u("div","wb2-lp-sec-label",h("pipeLayersLabel")),I)}document.addEventListener("pointerdown",b=>{!ct.hidden&&!ct.contains(b.target)&&!Mt.contains(b.target)&&(ct.hidden=!0,Mt.setAttribute("aria-pressed","false"))},{signal:e});async function To(){if(!W.demo)try{let b=await W.request("atelier/prefabs/list",{signal:e}),v=Array.isArray(b)?b:b?.prefabs;if(Array.isArray(v)){te=v,vi();return}}catch{}try{let b=localStorage.getItem(ea);te=b?JSON.parse(b):[]}catch{te=[]}vi()}async function Co(){if(!M){O(h("blockHint"),!0);return}let b=prompt(h("prefabNamePrompt"),M.label||`Prefab ${M.width}x${M.height}`);if(!b||!b.trim())return;let v={id:`pf-${Date.now()}-${Math.random().toString(36).slice(2,7)}`,name:b.trim(),width:M.width,height:M.height,created_at:Date.now(),tiles:M.tiles.map(I=>ot(I))},L=!1;if(!W.demo)try{let I=await W.request("atelier/prefabs/save",{method:"POST",body:{id:v.id,name:v.name,width:v.width,height:v.height,tiles:v.tiles},signal:e}),z=I&&"prefab"in I&&I.prefab?I.prefab:I;z?.id&&(v.id=z.id,v.created_at=z.created_at??v.created_at),L=!0}catch{}if(te.unshift(v),!L)try{localStorage.setItem(ea,JSON.stringify(te.slice(0,50)))}catch{}O(h("prefabSaved")),vi()}async function Lo(b){if(!W.demo)try{await W.request("atelier/prefabs/delete",{method:"POST",body:{id:b},signal:e})}catch{}te=te.filter(v=>v.id!==b);try{localStorage.setItem(ea,JSON.stringify(te.slice(0,50)))}catch{}O(h("prefabDeleted")),vi()}function vi(){let b=u("button","primary wb-mini-btn","+ "+h("savePrefabBtn"));b.type="button",b.disabled=!M,b.onclick=()=>{Co()};let v=u("div","wb2-prefab-list");if(!te.length)v.append(Ie(h("prefabsEmpty")));else for(let L of te){let I=u("button","wb-icon-mini danger","×");I.type="button",I.title=h("remove"),I.onclick=B=>{B.stopPropagation(),Lo(L.id)};let z=u("div","wb2-prefab-card",u("div","wb2-prefab-info",u("strong","",L.name),wt(`${L.width}×${L.height}`)),I);z.onclick=()=>{M={width:L.width,height:L.height,tiles:L.tiles.map(B=>ot(B)),label:L.name},Ze("paste"),ke()},v.append(z)}fn.replaceChildren(u("div","wb2-pane-head",b),v)}async function ua(){if(!ie){ie=!0,mn("lint"),C&&(C=!1,re.classList.remove("wb2-left-collapsed")),Wi();try{if(!W.demo&&n.path&&n.sha256&&!n.isMerged)try{G=(await W.request("atelier/dmm/lint",{method:"POST",body:{path:n.path,z:n.z,...r?.dme?{dme:r.dme}:{},max_issues:500},signal:e})).issues??[]}catch{G=bo(n,r)}else G=bo(n,r);ur()}finally{ie=!1,Wi()}}}function ur(){n.lintHighlights.clear();let b={info:1,warning:2,error:3};for(let v of G){if(v.z!==n.z||!n.contains(v.x,v.y))continue;let L=n.tileIndex(v.x,v.y),I=n.lintHighlights.get(L),z=v.severity==="error"||v.severity==="warning"?v.severity:"info";(!I||b[z]>b[I])&&n.lintHighlights.set(L,z)}G.length>0?(ai.textContent=String(G.length),ai.hidden=!1):ai.hidden=!0,U(!0)}function Wi(){let b=u("button","primary wb-mini-btn",ie?h("lintRunning"):h("lintMap"));b.type="button",b.disabled=ie,b.onclick=()=>{ua()};let v=u("button","wb-mini-btn",h("clearHighlight"));v.type="button",v.disabled=G.length===0,v.onclick=()=>{G=[],ur(),Wi()};let L=0,I=0,z=0;for(let X of G)X.severity==="error"?L++:X.severity==="warning"?I++:z++;let B=G.length===0?h("lintClean"):h("lintSummary").replace("{e}",String(L)).replace("{w}",String(I)).replace("{i}",String(z)),Y=u("div","wb2-lint-list");for(let X of G.slice(0,300)){let Q=u("button",`wb2-lint-item sev-${X.severity}`,u("div","wb2-lint-top",wt(`(${X.x},${X.y},Z${X.z})`),u("span","mono",X.code)),u("div","wb2-lint-msg",X.message));Q.type="button",Q.onclick=()=>{hr(X.x,X.y,X.z)},Y.append(Q)}bn.replaceChildren(u("div","wb2-pane-head",b,v),u("div","wb2-lint-summary mono",B),Y)}async function yi(b=!1){if(W.demo){yt.hidden=!0,he.textContent=h("dmeFallback"),Nt();return}if(!b&&qt&&qt.types&&typeof qt.types=="object"){let v=qt;r=v,yt.hidden=!0,Je.setIndex(v),he.textContent=h("dmeReady").replace("{n}",String(v.type_count??Object.keys(v.types).length)).replace("{ms}",String(v.parse_ms??0)),he.title=`${v.dme||".dme"} · ${h("reindexDme")}`,he.classList.add("is-ready"),oe=Jn(v),Ht(),Nt();return}b&&(nr=!1),he.textContent=h("dmeIndexing");try{let v=await W.request("atelier/project/dmes",{signal:e});if(e.aborted)return;if(Array.isArray(v?.dmes)&&v.dmes.length===0){r=void 0,qt=void 0,he.textContent=h("dmeFallback"),he.title=h("reindexDme"),he.classList.remove("is-ready"),yt.hidden=nr,Nt(),U(!1);return}yt.hidden=!0}catch{}try{let v=await W.request("atelier/project/index",{query:b?{refresh:1}:void 0,signal:e});if(e.aborted)return;if(v&&v.types&&typeof v.types=="object"){r=v,qt=v,yt.hidden=!0,Je.setIndex(v),xe.clearTypeVarsCache(),he.textContent=h("dmeReady").replace("{n}",String(v.type_count??Object.keys(v.types).length)).replace("{ms}",String(v.parse_ms??0)),he.title=`${v.dme||".dme"} · ${h("reindexDme")}`,he.classList.add("is-ready"),oe=Jn(v),K.cable=Math.min(K.cable,Math.max(0,oe.cable.length-1)),K.pipe=Math.min(K.pipe,Math.max(0,oe.pipe.length-1)),K.disposal=Math.min(K.disposal,Math.max(0,oe.disposal.length-1)),H=oe.pipe[K.pipe]?.pipingLayer??H,Ht(),Nt(),$e.invalidateAll(),U(!0);return}}catch{}e.aborted||(he.textContent=h("dmeFallback"),he.classList.remove("is-ready"),Nt())}function Nt(){let b=n.collectAllPaths();Ne.setData(r,b),Ne.setActivePath(y.path);let v=new Set(b);if(r?.types)for(let L of Object.keys(r.types))v.add(L);We.syncAvailablePaths(v)}async function Sn(b){let v=await W.request("system/workspace",{method:"POST",body:{path:b},signal:e});return r=void 0,qt=void 0,nr=!1,Je.setIndex(void 0),xe.clearTypeVarsCache(),$e.invalidateAll(),v}async function pr(b){try{let v=await rr({kind:"folder",title:h("switchWorkspace")},e);if(v===null)return O(h("pickerUnavailable"),!0),!1;if(v.cancelled||!v.path)return!1;let L=await Sn(v.path);return await yi(!0),O(h("workspaceSwitched").replace("{path}",L.workspace_root)),b?.(),!0}catch(v){return v instanceof DOMException&&v.name==="AbortError"||O(v.message||h("error"),!0),!1}}function pa(b){let v=de("","file");v.accept=".dmm",v.multiple=!0,v.hidden=!0,v.addEventListener("cancel",()=>v.remove(),{once:!0}),v.onchange=async()=>{let L=Array.from(v.files??[]);if(v.remove(),L.length!==0)try{if(n.dirty&&!await rt(h("discard"),{danger:!0,signal:e}))return;if(L.length===1){let I=L[0],z=await I.text(),B=Bn(z,I.name),Y=lt.fromFullMap(B[0]);for(let X=1;X<B.length;X++)Y.loadZLevel(B[X],{switchTo:!1,targetZ:B[X].z});Y.switchZ(B[0].z),Y.savedRevision=Y.revision,Ct(Y),bt(),O(`${I.name} (${n.width}×${n.height} · Z${n.z})`)}else{L.sort((B,Y)=>bd(B.name,Y.name));let I=await Promise.all(L.map(async B=>({name:B.name,text:await B.text()}))),z=lt.mergeParsedMaps(I);Ct(z),bt(),O(h("mergeOpenedToast").replace("{n}",String(L.length)).replace("{w}",String(n.width)).replace("{h}",String(n.height)).replace("{z}",String(n.zLevels.length)))}b?.()}catch(I){O(I.message||h("error"),!0)}},document.body.append(v),v.click()}let Fi=new Map;async function Ui(b){if(n.hasZLoaded(b))return!0;if(!n.zLevels.includes(b)||W.demo)return!1;let v=Fi.get(b);if(v)return v;let L=n,I=n.zSources?.get(b),z=I?I.path:n.path,B=I?I.sourceZ:b;if(!z)return!1;let Y;return Y=(async()=>{try{let X=await W.request("atelier/dmm/map",{method:"POST",body:{path:z,z:B},signal:e});return e.aborted||n!==L?!1:(I?n.loadZLevelPadded(X,b,!1):n.loadZLevel(X,{switchTo:!1,targetZ:b}),U(!0),!0)}catch{return!1}finally{Fi.get(b)===Y&&Fi.delete(b)}})(),Fi.set(b,Y),Y}function Mn(){if(!d||n.z<=1||W.demo)return;let b=n.z-1,v=n.z-2,L=n.zLevels.includes(b)&&!n.hasZLoaded(b),I=v>=1&&n.zLevels.includes(v)&&!n.hasZLoaded(v);!L&&!I||n.hasOpenspaceTurf(n.z)&&(L?Ui(b).then(z=>{z&&d&&n.z===b+1&&n.z>2&&n.zLevels.includes(v)&&!n.hasZLoaded(v)&&n.hasOpenspaceTurf(b)&&Ui(v)}):I&&n.hasOpenspaceTurf(b)&&Ui(v))}async function ha(){if(!(!n.zSources||n.zSources.size===0)){for(let b of n.zLevels)if(!n.hasZLoaded(b)&&!await Ui(b))throw new Error(`Failed to load Z${b}`)}}async function Tt(b,v=1,L){let I=await W.request("atelier/dmm/map",{method:"POST",body:{path:b,z:v},signal:e});e.aborted||(Ct(lt.fromFullMap(I)),L?($.x=Math.max(1,Math.min(n.width,L.centerX)),$.y=Math.max(1,Math.min(n.height,L.centerY)),$.zoom=L.zoom??32,U(!0)):bt(),O(`${b} (${n.width}×${n.height} · Z${n.z})`))}async function fa(b,v,L){if(b.length===0)return;if(b.length===1&&(!L||L.length===0)){await Tt(b[0],1);return}let I=await W.request("atelier/dmm/merge",{method:"POST",body:{paths:b},signal:e});e.aborted||(Ct(lt.fromMergedMap(I,v,L)),bt(),O(h("mergeOpenedToast").replace("{n}",String(b.length)).replace("{w}",String(n.width)).replace("{h}",String(n.height)).replace("{z}",String(n.zLevels.length))))}async function ba(b){if(n.hasZLoaded(b))n.switchZ(b);else if(!W.demo&&(n.zSources?.has(b)||n.path)){let v=await Ui(b);if(e.aborted)return;if(!v||!n.switchZ(b)){O(h("error"),!0),De.value=String(n.z);return}}else return;Mn(),Xe.syncHighlightsForActiveZ(),ur(),Nt(),xe.refresh(),N.onTileSelected(P),Se(),U(!0)}function Ct(b){Fi.clear(),n=b,St=b,d=b.zLevels.length>1,m=null,P={x:Math.ceil(n.width/2),y:Math.ceil(n.height/2)},S=!1,G=[],ai.hidden=!0,Xe.clearHighlights(),$e.invalidateAll(),Nt(),xe.setTile(P),N.onTileSelected(P),Se(),Mn(),U(!0)}async function hr(b,v,L){L!==n.z&&await ba(L),$.x=b,$.y=v,$.zoom=Math.max($.zoom,32),P={x:b,y:v},S=!0,xe.setTile(P),N.onTileSelected(P),at(),U(!0)}async function ma(){if(!ee){if(ae||n.isLiveSnapshot||!n.path||!n.sha256||n.isMerged||W.demo){fr();return}if(!n.dirty){O(h("saveNoChanges"));return}ee=!0,Qe.disabled=!0;try{let b=n.buildSavePayload({sanitize:p,pruneUnusedKeys:f,dme:r?.dme}),v=await W.request("atelier/dmm/save",{method:"POST",body:b,signal:e});if(e.aborted)return;n.markSaved(v.sha256);try{sessionStorage.removeItem(Kt)}catch{}Se(),xe.refresh(),U(!0),O(h("saveSuccess").replace("{path}",v.path).replace("{n}",String(v.edited_tiles)))}catch(b){b.status===409?(O(h("saveConflict"),!0),fr(h("saveConflict"))):O(b.message||h("error"),!0)}finally{ee=!1,Qe.disabled=!1}}}async function _o(){if(W.demo||!n.path||!n.sha256||n.isMerged){!W.demo&&n.isMerged&&await ha(),ia(`${pn(n)}.dmm`,n.serializeTgm());return}let b=n.buildExportFullPayload({sanitize:p,pruneUnusedKeys:f,dme:r?.dme}),v=await fetch("/api/v1/atelier/dmm/export-full",{method:"POST",cache:"no-store",credentials:"same-origin",signal:e,body:JSON.stringify(b),headers:{"Content-Type":"application/json",Accept:"application/octet-stream",...W.token&&{Authorization:"Bearer "+W.token},...W.bridgeToken&&{"X-DMRun-Token":W.bridgeToken}}});if(v.status===401&&W.onUnauthorized(),v.status===409)throw new Error(h("saveConflict"));if(!v.ok){let I=await v.json().catch(()=>({}));throw new Error(I.error??`HTTP ${v.status}`)}let L=await v.blob();ia(`${pn(n)}.dmm`,L)}function ga(){let b=de("","search");b.placeholder=h("openMapFilter");let v=u("div","wb2-modal-list"),L=u("div","wb2-modal-preview muted",h("loading")),I=dt([["1","Z1"]],"1"),z=u("button","primary",h("openFullMap"));z.type="button",z.disabled=!0;let B="",Y=0,X=[],Q=[],Me=u("div","stack");Me.hidden=!0,Me.style.gap="6px",Me.style.padding="8px 10px",Me.style.borderRadius="7px",Me.style.border="1px solid var(--bd)",Me.style.background="var(--s2)";let _e=u("div","stack");_e.hidden=!0,_e.style.gap="6px",_e.style.padding="9px 10px",_e.style.borderRadius="7px",_e.style.border="1px solid color-mix(in srgb, var(--tl) 42%, var(--bd))",_e.style.background="var(--s2)";let Ae=de("","file");Ae.accept=".json";let et=mt(h("browseLocalDmm"),async()=>{if(!W.demo){let ye=await rr({kind:"file",extensions:["dmm"],title:h("browseLocalDmm")},e);if(ye!==null){if(ye.cancelled||!ye.path||n.dirty&&!await rt(h("discard"),{danger:!0,signal:e})||!Ue.open||e.aborted)return;if(ye.in_workspace&&ye.relative_path){await Tt(ye.relative_path,1),Ue.close();return}let fe=await Sn(ye.path);if(await yi(!0),fe.relative_path){await Tt(fe.relative_path,1),O(h("workspaceSwitched").replace("{path}",fe.workspace_root)),Ue.close();return}}}pa(()=>Ue.close())},"wb2-open-browse-btn");et.prepend(Ee("open",15));let ht=mt(h("mergeLocalFiles"),()=>{pa(()=>Ue.close())});ht.prepend(Ee("layers",15));let Et=W.demo?null:mt(h("switchWorkspace"),async()=>{await pr(()=>{B="",Q.length=0,wi(),Ma(),gr()})});Et?.prepend(Ee("folder",15));let Ue=Ft(h("openMap"),st(et,ht,Et),Me,u("div","wb2-open-grid",u("div","stack",b,v),u("div","stack",L,Ge("Z-Level",I),z,u("hr","wb2-hr"),Ge(h("importDraftJson"),Ae))),_e);Ue.classList.add("wb-dialog","wb2-open-dialog");let Sa=async ye=>{B=ye,z.disabled=!0,L.textContent=h("loading");try{let fe=await W.request("atelier/dmm/summary",{query:{path:ye,z:1},wrap:"summary",signal:e});if(!Ue.open||B!==ye)return;I.replaceChildren(...fe.z_levels.map(Ye=>new Option(`Z${Ye}`,String(Ye))));let ze=u("img","wb2-open-minimap");ze.src=`data:image/png;base64,${fe.minimap_png_base64}`,L.replaceChildren(ze,u("div","mono",`${fe.width} × ${fe.height} · ${fe.z_levels.length} Z`)),z.disabled=!1}catch(fe){L.textContent=fe.message||h("error")}},wi=()=>{if(Q.length===0){_e.hidden=!0,_e.replaceChildren();return}_e.hidden=!1;let ye=u("button","wb-mini-btn",h("mergeClear"));ye.type="button",ye.onclick=()=>{Q.length=0,wi(),ki()};let fe=u("button","primary wb-mini-btn",h("mergeOpenBtn").replace("{n}",String(Q.length)));fe.type="button",fe.onclick=async()=>{if(Q.length!==0&&!(n.dirty&&!await rt(h("discard"),{danger:!0,signal:e}))&&!(!Ue.open||e.aborted)){fe.disabled=!0;try{await fa([...Q]),Ue.close()}catch(He){O(He.message||h("error"),!0),fe.disabled=!1}}};let ze=u("div","",u("strong","",h("mergeQueueTitle")),u("div","row",ye,fe));ze.style.display="flex",ze.style.alignItems="center",ze.style.justifyContent="space-between",ze.style.gap="8px",ze.style.flexWrap="wrap";let Ye=u("div","stack");Ye.style.gap="4px",Ye.style.maxHeight="156px",Ye.style.overflowY="auto",Q.forEach((He,je)=>{let nt=u("span","wb2-chip mono",`Z${je+1}`);nt.style.flex="none";let xt=u("span","mono",He);xt.title=He,xt.style.flex="1",xt.style.minWidth="0",xt.style.overflow="hidden",xt.style.textOverflow="ellipsis",xt.style.whiteSpace="nowrap",xt.style.fontSize="11px";let Yi=u("button","wb-icon-mini","↑");Yi.type="button",Yi.title=h("moveUpShort"),Yi.disabled=je===0,Yi.onclick=()=>{if(je<=0)return;let vr=Q[je-1];Q[je-1]=Q[je],Q[je]=vr,wi(),ki()};let Gi=u("button","wb-icon-mini","↓");Gi.type="button",Gi.title=h("moveDownShort"),Gi.disabled=je===Q.length-1,Gi.onclick=()=>{if(je>=Q.length-1)return;let vr=Q[je+1];Q[je+1]=Q[je],Q[je]=vr,wi(),ki()};let Tn=u("button","wb-icon-mini danger","×");Tn.type="button",Tn.title=h("remove"),Tn.onclick=()=>{Q.splice(je,1),wi(),ki()};let Wt=u("div","",nt,xt,Yi,Gi,Tn);Wt.style.display="flex",Wt.style.alignItems="center",Wt.style.gap="5px",Wt.style.padding="3px 6px",Wt.style.borderRadius="5px",Wt.style.background="var(--sf)",Wt.style.border="1px solid var(--bd)",Ye.append(Wt)}),_e.replaceChildren(ze,Ye)},ki=()=>{X.length&&v.replaceChildren(...X.map(ye=>{let fe=u("button","file-choice"+(ye.path===B?" current":""),ye.path);fe.type="button",fe.style.flex="1",fe.style.minWidth="0",fe.onclick=()=>{for(let je of v.querySelectorAll("button.file-choice"))je.classList.toggle("current",je===fe);Sa(ye.path)},fe.ondblclick=()=>{B||(B=ye.path),z.click()};let ze=Q.indexOf(ye.path),Ye=u("button","wb-mini-btn mono"+(ze>=0?" primary-ghost":""),ze>=0?`Z${ze+1} ✓`:h("mergeAddZ"));Ye.type="button",Ye.title=h("mergeAddZTip"),Ye.setAttribute("aria-pressed",String(ze>=0)),Ye.style.flex="none",Ye.onclick=je=>{je.stopPropagation();let nt=Q.indexOf(ye.path);nt>=0?Q.splice(nt,1):Q.length<32&&Q.push(ye.path),wi(),ki()};let He=u("div","",fe,Ye);return He.style.display="flex",He.style.alignItems="center",He.style.gap="4px",He}))},Ma=async()=>{if(W.demo){Me.hidden=!0;return}try{let ye=await W.request("atelier/dmm/stations",{signal:e});if(!Ue.open)return;let fe=ye?.stations??[];if(fe.length===0){Me.hidden=!0,Me.replaceChildren();return}Me.hidden=!1;let ze=u("div","");ze.style.display="flex",ze.style.flexWrap="wrap",ze.style.gap="6px",ze.style.maxHeight="112px",ze.style.overflowY="auto";for(let He of fe){let je=u("span","wb2-chip mono",He.files.length>1?`${He.files.length} files · ${He.z_levels_hint}Z`:`${He.z_levels_hint}Z`),nt=u("button","wb-mini-btn",u("strong","",He.name),je);nt.type="button",nt.title=`${He.json_path}
${He.files.join(`
`)}`,nt.style.display="inline-flex",nt.style.alignItems="center",nt.style.gap="6px",nt.onclick=async()=>{if(!(n.dirty&&!await rt(h("discard"),{danger:!0,signal:e}))&&!(!Ue.open||e.aborted)){nt.disabled=!0;try{await fa(He.files,He.name,He.z_names),Ue.close()}catch(xt){O(xt.message||h("error"),!0),nt.disabled=!1}}},ze.append(nt)}let Ye=u("div","wb2-lp-sec-label",h("stationPresetsTitle"));Me.replaceChildren(Ye,ze)}catch{Me.hidden=!0}},gr=async()=>{if(W.demo){X=[],v.replaceChildren(Ie(h("noAssets")));return}try{let ye=await W.request("atelier/dmm/list",{query:{q:b.value.trim(),limit:500},wrap:"files",signal:e});if(!Ue.open)return;if(X=ye,!ye.length){v.replaceChildren(Ie(h("noMatchingTypes")));return}ki(),!B&&ye[0]&&(v.querySelector("button.file-choice")?.classList.add("current"),Sa(ye[0].path))}catch(ye){X=[],v.replaceChildren(Ie(ye.message||h("error")))}};b.oninput=()=>{clearTimeout(Y),Y=window.setTimeout(()=>{gr()},150)},z.onclick=async()=>{if(B&&!(n.dirty&&!await rt(h("discard"),{danger:!0,signal:e}))&&!(!Ue.open||e.aborted)){z.disabled=!0;try{await Tt(B,Number(I.value)||1),Ue.close()}catch(ye){O(ye.message||h("error"),!0),z.disabled=!1}}},Ae.onchange=async()=>{let ye=Ae.files?.[0];if(ye)try{let fe=JSON.parse(await ye.text());if(fe.format!=="dmrun-world-doc-v2")throw new Error(h("invalid_draft"));if(n.dirty&&!await rt(h("discard"),{danger:!0,signal:e})||!Ue.open||e.aborted)return;fe.path&&!W.demo?await Tt(fe.path,fe.z||1):Ct(lt.createBlank(fe.width,fe.height,fe.z_levels?.length||1));let ze=n.applyDraftSnapshot(fe);Ve(),O(`${h("resume")} (${ze})`),Ue.close()}catch(fe){O(fe.message||h("invalid_draft"),!0)}},Ue.addEventListener("close",()=>clearTimeout(Y),{once:!0}),Ma(),gr()}function Eo(){let b=Ln(64,1,512),v=Ln(64,1,512),L=Ln(1,1,16),I=de("/turf/open/space"),z=de("/area/space"),B=de("");B.placeholder="maps/custom_station.dmm",I.className=z.className=B.className="mono";let Y=mt(h("browse"),async()=>{let Q=B.value.trim().split(/[\\/]/).at(-1)||"custom_station.dmm",Me=Ae=>/\.dmm$/i.test(Ae)?Ae:`${Ae}.dmm`,_e=await rr({kind:"save_file",extensions:["dmm"],default_name:Me(Q),title:h("newMapTitle")},e);if(_e===null){O(h("pickerUnavailable"),!0);return}if(!(_e.cancelled||!_e.path)){if(_e.in_workspace&&_e.relative_path)B.value=Me(_e.relative_path);else if(await rt(h("switchWorkspaceForSave").replace("{path}",_e.path),{signal:e})){if(e.aborted)return;let Ae=await Sn(Me(_e.path));await yi(!0),Ae.relative_path&&(B.value=Me(Ae.relative_path)),O(h("workspaceSwitched").replace("{path}",Ae.workspace_root))}}}),X=Ft(h("newMapTitle"),Pa(h("createAndOpen"),[xr(Ge(h("width"),b),Ge(h("height"),v)),Ge(h("zLevelsCount"),L),xr(Ge(h("turfDefault"),I),Ge(h("areaDefault"),z)),!W.demo&&!ae&&Ge(h("saveToWorkspace"),st(B,Y))],async()=>{if(n.dirty&&!await rt(h("discard"),{danger:!0,signal:e})||!X.open||e.aborted)return;let Q=Math.max(1,Math.min(512,Math.floor(b.valueAsNumber||32))),Me=Math.max(1,Math.min(512,Math.floor(v.valueAsNumber||32))),_e=Math.max(1,Math.min(16,Math.floor(L.valueAsNumber||1))),Ae=I.value.trim()||"/turf/open/space",et=z.value.trim()||"/area/space",ht=ae?"":yr(B.value);ht&&!W.demo&&!ae?(await W.request("atelier/dmm/create",{method:"POST",body:{path:ht,width:Q,height:Me,z_levels:_e,turf:Ae,area:et,tgm:!0},signal:e}),await Tt(ht,1)):(Ct(lt.createBlank(Q,Me,_e,Ae,et)),bt()),X.close()}),mt(h("demoStation"),async()=>{n.dirty&&!await rt(h("discard"),{danger:!0,signal:e})||!X.open||e.aborted||(Ct(lt.createStarterStation()),bt(),X.close())}));X.classList.add("wb-dialog")}function fr(b){let v=de("","checkbox");v.checked=p,v.onchange=()=>{p=v.checked};let L=de("","checkbox");L.checked=f,L.onchange=()=>{f=L.checked};let I=null,z=ae||n.isLiveSnapshot?u("div","wb-ro-export-note",n.isLiveSnapshot?Le()?"当前为实机拉回的虚拟快照，仅支持导出 .dmm 或通过「推送到实机」写入运行内存，不会覆盖服务器原图。":"This is a virtual live snapshot. Export as .dmm or push edits to live VM memory; workspace files on disk are never overwritten.":Le()?"当前服务器工作区已开启「生产服只读保护」，禁止直接写盘覆盖仓库地图。请点击下方「导出 .dmm」下载本地，或使用「推送到实机」修改运行内存。":"Production Read-Only Workspace protection is enabled. Direct disk saves are disabled to keep the server git repo clean; export .dmm locally or Push to Live."):null;if(!W.demo&&!ae&&!n.isLiveSnapshot&&(!n.path||!n.sha256||n.isMerged)){let Y=de(n.suggestedSavePath||`_maps/${pn(n)}.dmm`);Y.className="mono",Y.placeholder="_maps/merged_station.dmm";let X=de("","checkbox"),Q=Ae=>/\.dmm$/i.test(Ae)?Ae:`${Ae}.dmm`,Me=mt(h("browse"),async()=>{let Ae=Y.value.trim().split(/[\\/]/).at(-1)||`${pn(n)}.dmm`,et=await rr({kind:"save_file",extensions:["dmm"],default_name:Q(Ae),title:h("saveMergedWorkspace")},e);if(et===null){O(h("pickerUnavailable"),!0);return}if(!(et.cancelled||!et.path)){if(et.in_workspace&&et.relative_path)Y.value=Q(et.relative_path);else if(await rt(h("switchWorkspaceForSave").replace("{path}",et.path),{signal:e})){if(e.aborted)return;let ht=await Sn(Q(et.path));await yi(!0),ht.relative_path&&(Y.value=Q(ht.relative_path)),O(h("workspaceSwitched").replace("{path}",ht.workspace_root))}}}),_e=mt(h("saveMergedBtn"),async()=>{let Ae=yr(Y.value);if(!Ae){O(h("saveMergedPathHint"),!0);return}let et=Q(Ae);await ha();let ht=n.serializeTgm(),Et=await W.request("atelier/dmm/save-merged",{method:"POST",body:{path:et,content:ht,overwrite:X.checked},signal:e});if(!e.aborted){n.path=Et.path,n.sha256=Et.sha256,n.zSources=void 0,n.displayTitle=void 0,n.suggestedSavePath=Et.path,n.markSaved(Et.sha256);try{sessionStorage.removeItem(Kt)}catch{}Se(),xe.refresh(),U(!0),O(h("saveMergedSuccess").replace("{path}",Et.path).replace("{z}",String(Et.z_levels.length))),B.close()}},"primary");I=u("div","stack",Ge(h("saveMergedWorkspace"),st(Y,Me)),u("label","check",X,h("saveMergedOverwrite")),st(_e),u("hr","wb2-hr")),I.style.gap="8px"}let B=Ft(h("export"),b?u("div","wb-feedback",b):null,z,I,u("label","check",v,h("sanitizeOnSave")),u("label","check",L,h("pruneKeysOnSave")),st(mt(h("exportDmm"),async()=>{await _o(),B.close()},I?"":"primary"),mt(h("exportDraft"),()=>{go(n),B.close()})));B.classList.add("wb-dialog")}function Ao(){let b=window.__dmrunLiveMapping;if(b?.open){b.open({doc:n,camera:$});return}N.toggleBar()}function bt(){let b=pe.getBoundingClientRect(),v=b.width||640,L=b.height||480;$.x=n.width/2+.5,$.y=n.height/2+.5;let I=Math.min(v*.92/n.width,L*.92/n.height);$.zoom=Math.max(4,Math.min(64,I)),at(),U(!0)}function br(b,v,L){let I=pe.getBoundingClientRect(),z=Math.max(4,Math.min(192,$.zoom*b));if(z!==$.zoom){if(v!==void 0&&L!==void 0&&I.width>0&&I.height>0){let B=v-(I.left+I.width/2),Y=L-(I.top+I.height/2),X=$.x+B/$.zoom,Q=$.y-Y/$.zoom;$.zoom=z,$.x=X-B/z,$.y=Q+Y/z}else $.zoom=z;at(),U(!1)}}function Ze(b){s=b,re.dataset.tool=b,hn.hidden=b!=="connect",b==="connect"&&Ht(),Se(),U(!1)}function mr(){if(s==="paste"&&M){M=gs(M,r),U(!1),Se();return}if(x){x=x.map(L=>Dr(L,r)),Se(),U(!1);return}let b=qe(y,"dir")??r?.types[y.path]?.dir??2,v={1:4,4:2,2:8,8:1,5:6,6:10,10:9,9:5}[b]??2;y={...ue(y),vars:[...y.vars.filter(L=>L.key!=="dir"),{key:"dir",value:String(v)}]},Se(),U(!1)}function Pn(b){if(s==="paste"&&M){M=b==="h"?vs(M,r):ys(M,r),U(!1),Se();return}if(x){x=x.map(v=>b==="h"?On(v,r):jn(v,r)),Se(),U(!1);return}y=b==="h"?On(y,r):jn(y,r),Se(),U(!1)}function Xi(b,v){return n.contains(b,v)?x?n.setTileStack(b,v,x):n.paintPrefab(b,v,y,c?"replace_same":"add",r,o):!1}function va(b,v,L){if(n.contains(b,v)){if(L){let I=ot(n.getStack(b,v));if(!I)return;x=I,O(`${h("stamp")} (${b}, ${v})`)}else{let I=n.pickTopVisible(b,v,o,r);if(!I)return;x=null,y=I,Ne.revealPath(I.path)}s==="erase"||s==="inspect"||s==="pan"||s==="paste"||s==="connect"?Ze("brush"):Se(),U(!1)}}function Ve(){Mn(),Se(),xe.refresh(),N.notifyDocDirtyChanged(),hi(),U(!0)}let j=null,Lt=new Map,_t=null;function ya(b,v){let L=$e.screenToTile(b,v,$),I=pe.getBoundingClientRect();if(L.x===1&&L.y===1&&I.width>0&&I.height>0&&Math.hypot($.x-1,$.y-1)>1.5){let z=(b-(I.left+I.width/2))/$.zoom,B=(I.top+I.height/2-v)/$.zoom;return{x:Math.floor($.x+z+.5),y:Math.floor($.y+B+.5)}}return L}pe.addEventListener("contextmenu",b=>b.preventDefault(),{signal:e}),pe.addEventListener("wheel",b=>{b.preventDefault();let v=Math.pow(1.0018,-b.deltaY);br(v,b.clientX,b.clientY)},{passive:!1,signal:e}),pe.addEventListener("pointerdown",b=>{if(ke(),Lt.set(b.pointerId,b),Lt.size===2){j&&((j.kind==="brush"||j.kind==="erase_free")&&n.commitBatch(),j=null);let[I,z]=Array.from(Lt.values());_t={dist:Math.hypot(I.clientX-z.clientX,I.clientY-z.clientY)||1,zoom:$.zoom,midX:(I.clientX+z.clientX)/2,midY:(I.clientY+z.clientY)/2};return}pe.setPointerCapture(b.pointerId);let v=ya(b.clientX,b.clientY);if(w=n.contains(v.x,v.y)?v:null,b.button===1||b.button===2||b.button===0&&(k||s==="pan")){j={pointerId:b.pointerId,kind:"pan",startX:v.x,startY:v.y,lastX:v.x,lastY:v.y,startClientX:b.clientX,startClientY:b.clientY,startCamX:$.x,startCamY:$.y,moved:!1};return}if(b.button!==0)return;if(T||b.altKey){va(v.x,v.y,b.shiftKey);return}if(_){b.ctrlKey||b.metaKey?j={pointerId:b.pointerId,kind:"erase_rect",startX:v.x,startY:v.y,lastX:v.x,lastY:v.y,startClientX:b.clientX,startClientY:b.clientY,startCamX:$.x,startCamY:$.y,moved:!1}:(n.beginBatch("quick_erase"),n.eraseTopVisible(v.x,v.y,o,r)&&Ve(),j={pointerId:b.pointerId,kind:"erase_free",startX:v.x,startY:v.y,lastX:v.x,lastY:v.y,startClientX:b.clientX,startClientY:b.clientY,startCamX:$.x,startCamY:$.y,moved:!1}),U(!1);return}if(s==="inspect"){n.contains(v.x,v.y)&&(P={x:v.x,y:v.y},S=!0,xe.setTile(P),N.onTileSelected(P),U(!1));return}if(s==="connect"){j={pointerId:b.pointerId,kind:"connect",startX:v.x,startY:v.y,lastX:v.x,lastY:v.y,startClientX:b.clientX,startClientY:b.clientY,startCamX:$.x,startCamY:$.y,moved:!1,connectPoints:n.contains(v.x,v.y)?[{x:v.x,y:v.y}]:[]},U(!1);return}if(s==="paste"){M&&n.contains(v.x,v.y)&&(P={x:v.x,y:v.y},S=!0,xe.setTile(P),N.onTileSelected(P),n.pasteBlock(v.x,v.y,M,g,r)>0&&Ve());return}if(s==="fill"){if(!n.contains(v.x,v.y))return;P={x:v.x,y:v.y},S=!0,xe.setTile(P),N.onTileSelected(P);let I=n.getStack(v.x,v.y);if(!I)return;let z=x?"turf":y.kind,B=z==="area"?I.find(X=>X.kind==="area")?.path:I.find(X=>X.kind==="turf")?.path,Y=xs(n,v.x,v.y,X=>X?(z==="area"?X.find(Me=>Me.kind==="area")?.path:X.find(Me=>Me.kind==="turf")?.path)===B:!1);if(Y.length>0){n.beginBatch("fill");let X=0;for(let Q of Y)Xi(Q.x,Q.y)&&X++;n.commitBatch(),X>0&&Ve()}return}if(s==="select"){j={pointerId:b.pointerId,kind:"select",startX:v.x,startY:v.y,lastX:v.x,lastY:v.y,startClientX:b.clientX,startClientY:b.clientY,startCamX:$.x,startCamY:$.y,moved:!1},m={x:v.x,y:v.y,width:1,height:1},U(!1);return}if(s==="erase"){j={pointerId:b.pointerId,kind:"erase_rect",startX:v.x,startY:v.y,lastX:v.x,lastY:v.y,startClientX:b.clientX,startClientY:b.clientY,startCamX:$.x,startCamY:$.y,moved:!1},U(!1);return}let L=s==="line"||s==="brush"&&b.shiftKey?"line":s==="rect"||s==="brush"&&(b.ctrlKey||b.metaKey)?"rect":s==="rect_outline"?"rect_outline":"brush";L==="brush"&&(n.beginBatch("paint"),n.contains(v.x,v.y)&&(P={x:v.x,y:v.y},S=!0,xe.setTile(P),N.onTileSelected(P)),Xi(v.x,v.y)&&Ve()),j={pointerId:b.pointerId,kind:L,startX:v.x,startY:v.y,lastX:v.x,lastY:v.y,startClientX:b.clientX,startClientY:b.clientY,startCamX:$.x,startCamY:$.y,moved:!1},U(!1)},{signal:e}),pe.addEventListener("pointermove",b=>{if(Lt.has(b.pointerId)&&Lt.set(b.pointerId,b),_t&&Lt.size===2){let[z,B]=Array.from(Lt.values()),Y=Math.hypot(z.clientX-B.clientX,z.clientY-B.clientY)||1,X=(z.clientX+B.clientX)/2,Q=(z.clientY+B.clientY)/2,Me=Math.max(4,Math.min(192,_t.zoom*(Y/_t.dist))),_e=X-_t.midX,Ae=Q-_t.midY;$.zoom=Me,$.x-=_e/$.zoom,$.y+=Ae/$.zoom,_t.midX=X,_t.midY=Q,at(),U(!1);return}let v=ya(b.clientX,b.clientY),L=n.contains(v.x,v.y)?v:null,I=w?.x!==L?.x||w?.y!==L?.y;if(w=L,!j||j.pointerId!==b.pointerId){I&&(at(),U(!1));return}if(Math.hypot(b.clientX-j.startClientX,b.clientY-j.startClientY)>4&&(j.moved=!0),j.kind==="pan"){$.x=j.startCamX-(b.clientX-j.startClientX)/$.zoom,$.y=j.startCamY+(b.clientY-j.startClientY)/$.zoom,U(!1);return}if(!(v.x===j.lastX&&v.y===j.lastY)){if(j.kind==="brush"){let z=an(j.lastX,j.lastY,v.x,v.y),B=!1;for(let Y of z)Xi(Y.x,Y.y)&&(B=!0);j.lastX=v.x,j.lastY=v.y,B?Ve():U(!1);return}if(j.kind==="erase_free"){let z=an(j.lastX,j.lastY,v.x,v.y),B=!1;for(let Y of z)n.eraseTopVisible(Y.x,Y.y,o,r)&&(B=!0);j.lastX=v.x,j.lastY=v.y,B?Ve():U(!1);return}if(j.lastX=v.x,j.lastY=v.y,j.kind==="connect"){if(j.connectHorizFirst===void 0&&(v.x!==j.startX||v.y!==j.startY)&&(j.connectHorizFirst=Math.abs(v.x-j.startX)>=Math.abs(v.y-j.startY)),b.shiftKey)j.connectPoints=Yr(j.startX,j.startY,v.x,v.y,j.connectHorizFirst).filter(z=>n.contains(z.x,z.y));else{let z=j.connectPoints?.length?j.connectPoints:[{x:j.startX,y:j.startY}];j.connectPoints=ro(z,v.x,v.y).filter(B=>n.contains(B.x,B.y))}at(),U(!1);return}if(j.kind==="select"){let z=Math.max(1,Math.min(j.startX,j.lastX)),B=Math.min(n.width,Math.max(j.startX,j.lastX)),Y=Math.max(1,Math.min(j.startY,j.lastY)),X=Math.min(n.height,Math.max(j.startY,j.lastY));m={x:z,y:Y,width:B-z+1,height:X-Y+1}}at(),U(!1)}},{signal:e});let xa=(b,v)=>{if(Lt.delete(b.pointerId),Lt.size<2&&(_t=null),!j||j.pointerId!==b.pointerId)return;let L=j;if(j=null,v){(L.kind==="brush"||L.kind==="erase_free")&&(n.commitBatch(),Se()),U(!1);return}if(L.kind==="pan"){b.button===2&&!L.moved&&s==="paste"&&Ze("brush");return}if(L.kind==="brush"||L.kind==="erase_free"){n.commitBatch(),Se(),U(!0);return}if(L.kind==="line"){let I=an(L.startX,L.startY,L.lastX,L.lastY);n.beginBatch("line");let z=0;for(let B of I)Xi(B.x,B.y)&&z++;n.commitBatch(),n.contains(L.lastX,L.lastY)&&(P={x:L.lastX,y:L.lastY},S=!0,xe.setTile(P),N.onTileSelected(P)),z>0?Ve():U(!1);return}if(L.kind==="connect"){let I=L.connectPoints?.length?L.connectPoints:[{x:L.startX,y:L.startY}],z=q();uo(n,I,z,r)>0?(P={x:I[I.length-1].x,y:I[I.length-1].y},S=!0,xe.setTile(P),N.onTileSelected(P),Ve()):U(!1);return}if(L.kind==="rect"||L.kind==="rect_outline"){let I=Hn(L.startX,L.startY,L.lastX,L.lastY,L.kind==="rect");n.beginBatch(L.kind);let z=0;for(let B of I)Xi(B.x,B.y)&&z++;n.commitBatch(),n.contains(L.lastX,L.lastY)&&(P={x:L.lastX,y:L.lastY},S=!0,xe.setTile(P),N.onTileSelected(P)),z>0?Ve():U(!1);return}if(L.kind==="erase_rect"){let I=n.eraseRect(L.startX,L.startY,L.lastX,L.lastY,o,r);n.contains(L.lastX,L.lastY)&&(P={x:L.lastX,y:L.lastY},S=!0,xe.setTile(P),N.onTileSelected(P)),I>0?Ve():U(!1);return}if(L.kind==="select"&&m){let I=m.x,z=m.y,B=m.x+m.width-1,Y=m.y+m.height-1;M=n.copyRegion(I,z,B,Y),P={x:I,y:z},S=!0,xe.setTile(P),N.onTileSelected(P),Se(),F==="prefabs"&&vi(),O(h("clipboardReady").replace("{w}",String(M.width)).replace("{h}",String(M.height))),U(!1)}};pe.addEventListener("pointerup",b=>xa(b,!1),{signal:e}),pe.addEventListener("pointercancel",b=>xa(b,!0),{signal:e}),pe.addEventListener("pointerleave",()=>{j||(w=null,at(),U(!1))},{signal:e}),window.addEventListener("keydown",b=>{let v=b.ctrlKey||b.metaKey;if(v&&b.key.toLowerCase()==="s"){b.preventDefault(),ma();return}if(v&&b.key.toLowerCase()==="f"){b.preventDefault(),Xe.open(y.path);return}if(v&&b.key.toLowerCase()==="o"){b.preventDefault(),ga();return}if(!md(b.target)){if(b.key==="Alt"){T||(T=!0,xi(),U(!1));return}if(b.code==="Space"){b.preventDefault(),k||(k=!0,re.classList.add("wb2-panning"));return}if(!v&&b.key.toLowerCase()==="x"&&!b.repeat){_=!0,xi(),U(!1);return}if(v){let L=b.key.toLowerCase();if(L==="z"&&!b.shiftKey)b.preventDefault(),n.undo()&&Ve();else if(L==="y"||L==="z"&&b.shiftKey)b.preventDefault(),n.redo()&&Ve();else if(L==="c")b.preventDefault(),m?(M=n.copyRegion(m.x,m.y,m.x+m.width-1,m.y+m.height-1),O(h("clipboardReady").replace("{w}",String(M.width)).replace("{h}",String(M.height))),Se()):P&&(M=n.copyRegion(P.x,P.y,P.x,P.y),Se());else if(L==="x"){if(b.preventDefault(),m){let I=m.x,z=m.y,B=I+m.width-1,Y=z+m.height-1;M=n.copyRegion(I,z,B,Y),n.eraseRect(I,z,B,Y,o,r),Ve()}}else L==="v"&&M&&(b.preventDefault(),Ze("paste"));return}if(b.key>="1"&&b.key<="9"){b.preventDefault(),We.selectSlot(Number(b.key)-1);return}if(b.key==="["){b.preventDefault(),We.stepPage(-1);return}if(b.key==="]"){b.preventDefault(),We.stepPage(1);return}switch(b.key.toLowerCase()){case"b":Ze("brush");break;case"l":Ze("line");break;case"c":Ze("connect");break;case"r":s==="paste"||b.shiftKey?mr():Ze("rect");break;case"f":Ze("fill");break;case"e":Ze("erase");break;case"s":Ze("select");break;case"v":M&&Ze("paste");break;case"i":Ze("inspect");break;case"p":{let L=w??P;L&&va(L.x,L.y,b.shiftKey);break}case"q":mr();break;case"h":Pn("h");break;case"j":Pn("v");break;case"g":l=!l,Se(),U(!1);break;case"0":bt();break;case"delete":case"backspace":m&&(b.preventDefault(),n.eraseRect(m.x,m.y,m.x+m.width-1,m.y+m.height-1,o,r)>0&&Ve());break;case"escape":j?((j.kind==="brush"||j.kind==="erase_free")&&n.commitBatch(),j=null):Xe.isOpen?Xe.close():ct.hidden?s==="paste"?Ze("brush"):m?m=null:re.classList.contains("wb-focus")&&jt.click():(ct.hidden=!0,Mt.setAttribute("aria-pressed","false")),U(!1);break}}},{signal:e}),window.addEventListener("keyup",b=>{b.key==="Alt"?(T=!1,xi(),U(!1)):b.code==="Space"?(k=!1,re.classList.remove("wb2-panning")):b.key.toLowerCase()==="x"&&(_=!1,xi(),U(!1))},{signal:e}),window.addEventListener("blur",()=>{T=!1,_=!1,k=!1,re.classList.remove("wb2-panning"),xi(),U(!1)},{signal:e});function Io(){if(!w&&!j)return{hover:null,ghost:null};if(T&&w)return{hover:{x:w.x,y:w.y,color:"pick"},ghost:{points:[w],valid:!0,mode:"pick"}};if(j){if(j.kind==="line"){let b=an(j.startX,j.startY,j.lastX,j.lastY);return{hover:w?{x:w.x,y:w.y,color:"hover"}:null,ghost:{points:b,valid:!0,mode:"line",prefabs:x??[y]}}}if(j.kind==="connect"){let b=j.connectPoints?.length?j.connectPoints:[{x:j.startX,y:j.startY}],v=q(),L=qr(b,v,r),I=L.length?[L[Math.floor(L.length/2)]]:void 0;return{hover:w?{x:w.x,y:w.y,color:"hover"}:null,ghost:{points:b,valid:!0,mode:"line",prefabs:I}}}if(j.kind==="rect"||j.kind==="rect_outline"){let b=Hn(j.startX,j.startY,j.lastX,j.lastY,j.kind==="rect");return{hover:w?{x:w.x,y:w.y,color:"hover"}:null,ghost:{points:b,valid:!0,mode:"rect",prefabs:x??[y]}}}if(j.kind==="erase_rect"){let b=Hn(j.startX,j.startY,j.lastX,j.lastY,!0);return{hover:w?{x:w.x,y:w.y,color:"delete"}:null,ghost:{points:b,valid:!0,mode:"erase"}}}if(j.kind==="select")return{hover:w?{x:w.x,y:w.y,color:"select"}:null,ghost:null}}if(!w)return{hover:null,ghost:null};if(_||s==="erase")return{hover:{x:w.x,y:w.y,color:"delete"},ghost:{points:[w],valid:!0,mode:"erase"}};if(s==="paste"&&M)return{hover:{x:w.x,y:w.y,color:"hover"},ghost:{points:[w],valid:!0,mode:"paste",block:{width:M.width,height:M.height,tiles:M.tiles}}};if(s==="connect"){let b=q(),v=qr([w],b,r);return{hover:{x:w.x,y:w.y,color:"hover"},ghost:{points:[w],valid:!0,mode:"place",prefabs:v.length?[v[0]]:void 0}}}return s==="brush"||s==="line"||s==="rect"||s==="rect_outline"?{hover:{x:w.x,y:w.y,color:"hover"},ghost:{points:[w],valid:!0,mode:"place",prefabs:x??[y]}}:{hover:{x:w.x,y:w.y,color:s==="inspect"?"select":"hover"},ghost:null}}function Ro(){let b=document.documentElement.dataset.theme==="light",{hover:v,ghost:L}=Io(),I=m??(P?{x:P.x,y:P.y,width:1,height:1}:null),z=$e.render(n,{camera:$,filter:o,grid:l,lightTheme:b,multiZPreview:d&&n.zLevels.length>1,selection:I,hover:v,ghost:L});z&&!Z&&$e.renderMinimap(ft,n,$,z.cssW,z.cssH),at()}function xi(){T?(Pt.hidden=!1,Pt.className="wb2-mod-pill is-pick",Pt.textContent=`ALT · ${h("eyedropper")}`,re.dataset.mod="pick"):_?(Pt.hidden=!1,Pt.className="wb2-mod-pill is-erase",Pt.textContent=`X · ${h("quickErase")}`,re.dataset.mod="erase"):(Pt.hidden=!0,delete re.dataset.mod)}function Zt(b,v){b.textContent!==v&&(b.textContent=v)}function at(){let b=w??P;Zt(ca,b?`X ${b.x}  Y ${b.y}  Z ${n.z}`:`${n.width}×${n.height} Z${n.z}`),Zt(yn,`${Math.round($.zoom/32*100)}%`),Zt(Ni,$e.backend.toUpperCase());let v=$e.backend==="webgl2"?h("backendWebgl2Tip"):h("backendCanvas2dTip");if(Ni.title!==v&&(Ni.title=v),s==="connect"){let z=q(),B=z.kind==="pipe"?` · L${z.pipingLayer}`:"";Zt(xn,`CONNECT(${z.kind.toUpperCase()}) · ${z.basePath}${B}`)}else if(x)Zt(xn,`${h("stamp")} (${x.length} atoms)`);else{let z=qe(y,"dir")??r?.types[y.path]?.dir??2,B=fd[z]??"";Zt(xn,`${y.path}${B?` ${B}`:""} · ${c?"SMART":"ADD"}`)}let L=n.totalChangedTiles;Zt(dr,L>0?`${L} Δ`:h("editedBadge")+": 0"),dr.classList.toggle("has-edits",L>0);let I=Je.getStats();Zt(da,`${I.sheetsLoaded} DMI · ${I.spritesCached} spr${I.pending?` · ${I.pending}…`:""}`)}function Se(){let b=n.dirty;document.documentElement.dataset.worldDirty=re.dataset.dirty=String(b);let v=n.displayTitle?n.displayTitle:n.path?n.path.split(/[\\/]/).at(-1):h("untitled");ve.textContent=v,ve.title=n.path??n.displayTitle??h("untitled"),Ce.textContent=`${n.width}×${n.height}`;let L=n.zLevels.map(B=>`${B}:${n.zNames?.get(B)??""}`),I=Array.from(De.options).map(B=>`${B.value}:${B.dataset.zname??""}`);L.join(",")!==I.join(",")&&De.replaceChildren(...n.zLevels.map(B=>{let Y=n.zNames?.get(B),X=new Option(Y?`Z${B} · ${Y}`:`Z${B}`,String(B));return Y&&(X.dataset.zname=Y),X})),De.value=String(n.z),Oe.hidden=n.zLevels.length<=1,Oe.setAttribute("aria-pressed",String(d)),ti.disabled=!n.canUndo,ii.disabled=!n.canRedo;for(let[B,Y]of na)Y.setAttribute("aria-pressed",String(B===s)),B==="paste"&&(Y.disabled=!M);ni.setAttribute("aria-pressed",String(c)),ri.setAttribute("aria-pressed",String(l)),Di.setAttribute("aria-pressed",String(o.areaTint)),bi.hidden=!M,bi.textContent=g==="replace"?h("pasteModeReplace"):h("pasteModeOverlay");let z=ae||n.isLiveSnapshot;n.isLiveSnapshot?(Fe.hidden=!1,Fe.classList.add("is-snapshot"),Fe.textContent=Le()?"实机快照 · 仅导出":"LIVE SNAPSHOT · EXPORT ONLY",Fe.title=Le()?`来源：实机 Z${n.liveZ??1} 起点 (${n.liveOriginX}, ${n.liveOriginY})，不会污染服务器磁盘`:`Virtual snapshot from live Z${n.liveZ??1} origin (${n.liveOriginX}, ${n.liveOriginY}); export-only`):ae?(Fe.hidden=!1,Fe.classList.remove("is-snapshot"),Fe.textContent=Le()?"只读保护 · 仅导出":"READ-ONLY · EXPORT ONLY",Fe.title=Le()?"生产服工作区只读保护已启用：禁止覆盖服务器磁盘地图，仅支持导出 .dmm 与实时推送":"Workspace read-only guard active: disk writes blocked, export .dmm or push live edits"):Fe.hidden=!0,it.textContent=z?h("exportDmm"):h("saveMap"),Qe.title=z?`${h("exportDmm")} (Ctrl+S)`:`${h("saveMap")} (Ctrl+S)`,le.hidden=!!W.demo||ae,Qe.classList.toggle("is-dirty",b),vt.setAttribute("aria-pressed",String(N.isOpen||N.isActive)),vt.classList.toggle("is-live-ready",N.isReady),vt.classList.toggle("is-live-booting",N.currentPhase==="booting"),vn.hidden=!N.isReady,xi(),at()}let wa=new ResizeObserver(()=>U(!0));wa.observe(pe),window.addEventListener("resize",()=>U(!0),{signal:e}),pe.addEventListener("webglcontextrestored",()=>U(!0),{signal:e});let ka=new MutationObserver(()=>U(!1));ka.observe(document.documentElement,{attributes:!0,attributeFilter:["data-theme"]});let Do=()=>{let b=(v,L)=>{let I=v.querySelector("span");I&&(I.textContent=L)};b(Oe,h("multiZPreview")),Oe.title=h("multiZPreviewTip"),le.title=h("switchWorkspace"),le.setAttribute("aria-label",h("switchWorkspace")),b(pt,h("openMap")),pt.title=`${h("openMap")} (Ctrl+O)`,b(Ot,h("new")),b(Qt,h("exportDmm")),b(vt,h("liveMode")),jt.title=h("expand"),fi.title=h("toggleLeft"),ei.title=h("toggleRight"),b(ni,h("smartReplace")),ni.title=h("smartReplaceTip"),b(ri,h("grid")),ri.title=`${h("grid")} (G)`,b(Di,h("areaTint")),b(Mt,h("layerFilter")),b(mi,h("globalSearch")),mi.title=`${h("globalSearch")} (Ctrl+F)`,b(zi,h("lintMap")),ti.title=`${h("undo")} (Ctrl+Z)`,ii.title=`${h("redo")} (Ctrl+Y)`,Ai.title=`${h("rotate")} (Q / R)`,Ii.title=`${h("mirrorH")} (H)`,Ri.title=`${h("mirrorV")} (J)`,gi.title=`${h("fit")} (0)`,Bi.textContent=h("tabTypes"),$i.textContent=h("tabPrefabs"),Vi.replaceChildren(h("tabLint"),ai),ji.textContent=h("tabInspector"),Hi.replaceChildren(h("tabLiveVv"),vn),r?(he.textContent=h("dmeReady").replace("{n}",String(r.type_count??Object.keys(r.types).length)).replace("{ms}",String(r.parse_ms??0)),he.title=`${r.dme||".dme"} · ${h("reindexDme")}`):W.demo&&(he.textContent=h("dmeFallback")),Ht(),F==="lint"&&Wi(),N.refreshLocale(),Se()};if(window.addEventListener("dmrun-studio-lang-changed",Do,{signal:e}),e.addEventListener("abort",()=>{ir={...$},clearTimeout(Re),cancelAnimationFrame(Te),wa.disconnect(),ka.disconnect(),$e.dispose(),Je.dispose()},{once:!0}),Nt(),P={x:Math.ceil(n.width/2),y:Math.ceil(n.height/2)},S=!1,xe.setTile(P),N.onTileSelected(P),Se(),!t&&!n.dirty)try{let b=sessionStorage.getItem(Kt);if(b){let v=JSON.parse(b);v.format==="dmrun-world-doc-v2"&&v.edits?.length>0?wr(async()=>{if(await rt(h("draftRecovered"),{signal:e})){if(e.aborted)return;if(v.path&&!W.demo){if(await Tt(v.path,v.z||1),e.aborted)return;n.applyDraftSnapshot(v),Ve()}else Ct(lt.createBlank(v.width,v.height,v.z_levels?.length||1)),n.applyDraftSnapshot(v),Ve()}else e.aborted||sessionStorage.removeItem(Kt)}):sessionStorage.removeItem(Kt)}}catch{}yi(!1),W.demo||W.request("studio/info",{signal:e}).then(b=>{if(e.aborted)return;let v=!!b?.info?.workspace_readonly;v!==ae&&(ae=v,Se())}).catch(()=>{}),t&&!W.demo?wr(()=>Tt(t.path,t.z,{centerX:t.x+t.width/2,centerY:t.y+t.height/2,zoom:32})):requestAnimationFrame(!i||!ir?()=>bt():()=>U(!0))}function mo(a,e,t,i,n,r){let o=0,s=0,c=null,l=!1;a.addEventListener("pointerdown",p=>{if(p.button!==0||(c=a.closest(".wb2"),!c))return;l=!0,o=p.clientX;let f=n===1?a.previousElementSibling:a.nextElementSibling;s=f?f.getBoundingClientRect().width:260,a.setPointerCapture(p.pointerId),a.classList.add("is-dragging")},{signal:r}),a.addEventListener("pointermove",p=>{if(!l||!c)return;let f=(p.clientX-o)*n,g=Math.max(t,Math.min(i,Math.round(s+f)));c.style.setProperty(e,`${g}px`)},{signal:r});let d=()=>{l=!1,a.classList.remove("is-dragging")};a.addEventListener("pointerup",d,{signal:r}),a.addEventListener("pointercancel",d,{signal:r})}Si.mount=vo;typeof window<"u"&&(window.__dmrunWorld={mount:vo});})();
//! Built-in procedural 32x32 pixel-art sprite library for DMRun World Studio 2.0.
//! Provides original, zero-dependency, lazy-initialized SS13-style pixel art
//! whenever no workspace `.dme`/`.dmi` asset is loaded (or a sheet fails to load).
