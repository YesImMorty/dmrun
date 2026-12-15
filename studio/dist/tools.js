"use strict";(()=>{var fe=document.currentScript,{action:re,api:P,area:at,badge:G,blankState:st,btn:j,buildAtelierImageUrl:lt,copy:Me,demoImage:dt,el:b,field:N,form:ve,grid:le,HttpError:de,imports:ct,input:Y,modal:He,mono:E,muted:S,numeric:ie,panel:H,poll:Pe,row:A,run:$,scoped:xe,segment:ut,select:Z,stack:D,t:s,toast:te,toggle:ke}=fe.services;var pt=`.pixel-board,
.gags-stage {
  background-color: var(--s2);
  background-image: repeating-conic-gradient(var(--bd) 0 25%,transparent 0 50%);
  background-size: 16px 16px;
  border-radius: 6px;
  border: 1px solid var(--bd);
  min-height: 220px;
  overflow: auto;
  display: grid;
  align-items: safe center;
  justify-content: safe center;
  padding: 12px;
  max-height: 65vh;
}
.pixel-layers {
  position: relative;
  isolation: isolate;
  outline: 1px solid var(--bs);
}
.pixel-layers canvas,
.pixel-grid {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
}
.pixel-layers canvas:first-child {
  opacity: .3;
  pointer-events: none;
}
.pixel-layers canvas {
  touch-action: none;
  cursor: crosshair;
}
.pixel-grid {
  pointer-events: none;
  background-image: linear-gradient(to right,#8695a64d 1px,transparent 1px),linear-gradient(to
    bottom,#8695a64d 1px,transparent 1px);
}
.pixel-image,
.map-image {
  image-rendering: pixelated;
}
.pixel-layout .stack > canvas {
  align-self: center;
  width: min(144px,100%);
  height: auto;
  background: var(--s2);
  border: 1px solid var(--bd);
  border-radius: 6px;
}
.frames {
  display: flex;
  gap: 4px;
  overflow-x: auto;
}
.frames button {
  flex-direction: column;
  padding: 4px;
  min-width: 44px;
}
.frames canvas {
  width: 32px;
}
.frames .mono {
  font-size: 10px;
}
.swatch {
  width: 21px;
  height: 21px;
  padding: 0;
  min-height: 0;
  border-radius: 4px;
}
.gags-stage .pixel-image {
  display: block;
  max-width: none;
}
.map-viewport {
  overflow: auto;
  max-height: 58vh;
  background: var(--bg);
  border: 1px solid var(--bd);
}
.map-sheet {
  width: 100%;
  position: relative;
  cursor: crosshair;
  touch-action: none;
}
.map-image {
  display: block;
  width: 100%;
}
.map-pins {
  position: absolute;
  inset: 0;
  pointer-events: none;
}
.pin {
  position: absolute;
  transform: translate(-50%,-50%);
  width: 8px;
  height: 8px;
  min-height: 0;
  border-radius: 50%;
  padding: 0;
  background: var(--ac);
  border: 1px solid #042428;
  pointer-events: auto;
}
.pin.focus {
  width: 14px;
  height: 14px;
  background: transparent;
  border: 2px solid white;
  box-shadow: 0 0 0 1px black;
}
.legend-color {
  width: 12px;
  height: 12px;
  border-radius: 2px;
}

.replay-list {
  display: grid;
  gap: 10px;
  max-height: 18rem;
  overflow: auto;
  overflow-wrap: anywhere;
}
.bookmark {
  flex: 1 1 19rem;
  max-width: 26rem;
}
.bookmark input {
  flex: 1 1 9rem;
}
.replay-list > .row {
  background: var(--s2);
  border-radius: 6px;
  padding: 8px 12px;
}
.replay-list .muted {
  margin-inline-end: auto;
}
.replay-list pre {
  max-height: 10rem;
  overflow: auto;
  white-space: pre-wrap;
}
.dev-grid > .panel:has(.replay-list) {
  grid-column: 1 / -1;
}
.incident {
  flex-wrap: wrap;
  justify-content: flex-start;
  gap: 8px 14px;
  padding: 9px 12px;
  text-align: start;
}
.incident[aria-expanded=true] {
  background: var(--as);
  border-color: var(--ac);
}
.incident .muted {
  margin: 0 0 0 auto;
}
.tick-history {
  display: flex;
  align-items: center;
  gap: 12px;
}
.tick-history input {
  min-width: 0;
  flex: 1;
}
.panel > .stack:empty {
  display: none;
}
.hot-procs > .row {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto;
  padding: 4px 0;
  border-bottom: 1px solid var(--bd);
}
`;function he(t){let r=t.trim();if(/^[a-z][a-z0-9+.-]+:\/\//i.test(r)&&!/^[a-z]:/i.test(r))return r;let n=r.replaceAll("\\","/").replace(/^\/\/\?\/UNC\//i,"//").replace(/^\/\/\?\/(?=[a-z]:\/)/i,"");return(n.startsWith("//")?"/":"")+n.replace(/\/{2,}/g,"/")}var Ut=[2],Ft=[2,1,4,8],Ht=[2,1,4,8,6,10,5,9];function je(t){return t===8?Ht:t===4?Ft:Ut}function mt(t,r,n,i){return t+i*r+n}function Ge(t,r,n,i){return{x:t%r*n,y:Math.floor(t/r)*i,width:n,height:i}}function ft(t,r,n){let i=Array.from({length:t},(a,e)=>e);return n&&i.push(...i.slice(1,-1).reverse()),i.map(a=>({frame:a,ms:(r[a]>0?r[a]:1)*100}))}function Ke(t,r,n,i,a,e){if(i<0||i>=r||a<0||a>=n)return 0;let o=a*r+i,l=t.slice(o*4,o*4+4);if(l.every((m,f)=>m===e[f]))return 0;let d=[o];t.set(e,o*4);let g=0;function c(m){l.every((f,x)=>f===t[m*4+x])&&(t.set(e,m*4),d.push(m))}for(;d.length;){let m=d.pop();g++,m%r&&c(m-1),m%r<r-1&&c(m+1),m>=r&&c(m-r),m<r*(n-1)&&c(m+r)}return g}function ht(t,r,n,i){let a=[],e=Math.abs(n-t),o=-Math.abs(i-r),l=Math.sign(n-t),d=Math.sign(i-r),g=e+o;for(;;){if(a.push([t,r]),t===n&&r===i)return a;let c=g*2;c>=o&&(g+=o,t+=l),c<=e&&(g+=e,r+=d)}}var Re=class{past=[];future=[];get undoTarget(){return this.past.at(-1)}get redoTarget(){return this.future.at(-1)}push(r){this.past.push(r),this.past.length>30&&this.past.shift(),this.future=[]}undo(r){if(this.past.length)return this.future.push(r),this.past.pop()}redo(r){if(this.future.length)return this.past.push(r),this.future.pop()}};function gt(t,r,n,i){let a=(e,o)=>Math.max(0,Math.min(o-1,Math.floor(e*o)));return{x:1+a(t,n),y:i-a(r,i)}}function bt(t,r,n,i){return{left:100*(t-.5)/n,top:100*(i-r+.5)/i}}function yt(t,r){let n=t?t.split(`
`):[],i=r?r.split(`
`):[],a=[],e=0,o=0,l=n.length,d=i.length;for(;e<l&&o<d&&n[e]===i[o];)a.push({kind:"same",text:n[e++]}),o++;for(;l>e&&d>o&&n[l-1]===i[d-1];)l--,d--;let g=l-e,c=d-o,m=c+1,f=e,x=o,y=g*c<=1e6?new Uint32Array((g+1)*m):null;if(y)for(let C=g-1;C>=0;C--)for(let w=c-1;w>=0;w--){let p=C*m+w;y[p]=n[f+C]===i[x+w]?1+y[p+m+1]:Math.max(y[p+1],y[p+m])}for(;e<l||o<d;){let C=(e-f)*m+o-x;e<l&&o<d&&n[e]===i[o]?(a.push({kind:"same",text:n[e++]}),o++):e<l&&(o===d||!y||y[C+m]>=y[C+1])?a.push({kind:"remove",text:n[e++]}):a.push({kind:"add",text:i[o++]})}for(;e<n.length;e++)a.push({kind:"same",text:n[e]});return a}function $e(t,r,n){let{x:i,y:a,width:e,height:o}=Ge(n,t.cols,t.width,t.height),l=new Uint8ClampedArray(e*o*4);for(let d=0;d<o;d++){let g=((a+d)*r.width+i)*4;l.set(r.data.subarray(g,g+e*4),d*e*4)}return{data:l,width:e,height:o}}function Ee(t,r,n,i){let{x:a,y:e,width:o,height:l}=Ge(n,t.cols,t.width,t.height);for(let d=0;d<l;d++)r.data.set(i.data.subarray(d*o*4,(d+1)*o*4),((e+d)*r.width+a)*4)}function wt(t,r,n,i){let a=0,e=n.map(c=>{let m=a;return a+=c.dirs*c.frames,{...c,first_slot:m}}),o=Math.min(Math.max(1,t.cols),a),l=Math.ceil(a/o),d={...t,states:e,cols:o,rows:l,sheet_width:o*t.width,sheet_height:l*t.height},g={width:d.sheet_width,height:d.sheet_height,data:new Uint8ClampedArray(d.sheet_width*d.sheet_height*4)};return d.states.forEach((c,m)=>{let f=t.states[m];if(f)for(let x=0;x<c.frames;x++)for(let y=0;y<Math.min(f.dirs,c.dirs);y++){let C=x+ +(i?.state===m&&x>=i.frame);C<f.frames&&Ee(d,g,c.first_slot+x*c.dirs+y,$e(t,r,f.first_slot+C*f.dirs+y))}}),{sheet:d,pixels:g}}function ge(t,r){let n=b("canvas");return n.width=t,n.height=r,n.getContext("2d").imageSmoothingEnabled=!1,n}function ae(t,r){let n=t.getContext("2d"),i=n.createImageData(r.width,r.height);i.data.set(r.data),n.putImageData(i,0,0)}function Gt(t){let r=n=>parseInt(t.slice(n,n+2),16);return[r(1),r(3),r(5),255]}function vt(t,r,n=3){return"#"+Array.from(t.subarray(r,r+n),i=>i.toString(16).padStart(2,"0")).join("")}var xt=["#f59e0b","#fcd594","#e7ebef","#64748b","#243347","#0b1018","#14b8a6","#79e4cc","#4d91cb","#e45b73"],We=new Map;function kt(t,r){let n=Y("icons/new.dmi"),i=Y("idle"),a=ie(32,1,512),e=ie(32,1,512),o=Z(["1","4","8"]),l=ie(1,1,128);n.required=a.required=e.required=l.required=!0,n.pattern=".+\\.[dD][mM][iI]";let d=He("newDmi",ve("create",[N("path",n),N("stateName",i),le(N("width",a),N("height",e),N("dirs",o),N("frames",l))],async()=>{if(a.valueAsNumber*e.valueAsNumber*Number(o.value)*l.valueAsNumber>16777216)throw Error(s("invalid"));let g=he(n.value);if((await P.request("atelier/dmi/tree",{query:{q:g,limit:500},wrap:"files",signal:r})).some(m=>he(m.path).toLowerCase()===g.toLowerCase()))throw Error(s("duplicate"));await P.request("atelier/dmi/create",{method:"POST",signal:r,body:{path:g,width:a.valueAsNumber,height:e.valueAsNumber,initial_state:i.value,dirs:Number(o.value),frames:l.valueAsNumber}}),d.close(),await t(g)}))}async function Kt(t,r){let n=await P.request("atelier/dmi/meta",{query:{path:t},signal:r,wrap:"meta"}),i=new Image;i.src=P.demo?dt(t):lt(t,P.token),await i.decode(),r.throwIfAborted();let a=ge(i.naturalWidth,i.naturalHeight),e=a.getContext("2d");return e.drawImage(i,0,0),{sheet:n,pixels:e.getImageData(0,0,a.width,a.height),history:new Re,state:0,frame:0,dir:0,dirty:!1}}async function _t(t,r,n,i){let a=(P.demo?"demo:":"live:")+n,e=We.get(a)??await Kt(n,i);i.throwIfAborted();let{width:o,height:l}=e.sheet,d=()=>e.sheet.states[e.state],g=(u=e.frame)=>mt(d().first_slot,d().dirs,e.dir,u),c=(u=e.frame)=>$e(e.sheet,e.pixels,g(u)),m=()=>{e.dirty=!0,We.set(a,e),f.textContent=n+" *"},f=E(n),x=A(),y=A(),C=D(),w=b("div","frames"),p=ge(o,l),z=b("div","pixel-layers"),k=b("div","pixel-board"),q=ge(o,l),I=ge(o,l),U=b("div","pixel-grid"),Q=E("—"),oe=D(),M=D(),L=new Map,B=Y(xt[0],"color"),v=ie(8,1,24);v.type="range",v.setAttribute("aria-label",s("zoom"));let T=E("8×"),_=()=>d(),O="pencil",V=!1,X=!1,ye=!0,pe=!0,me=0,Ie=0,Ne=0,ee;p.tabIndex=0,p.setAttribute("aria-label",s("editor")),q.setAttribute("aria-label",s("animation"));function Qe(u=!1){return{state:e.state,dir:e.dir,frame:e.frame,cell:u?{...e.pixels,width:e.pixels.width,height:e.pixels.height,data:e.pixels.data.slice()}:c(),sheet:u?structuredClone(e.sheet):void 0}}function Ce(u=!1){e.history.push(Qe(u)),m()}function ze(u){let h=u?e.history.redoTarget:e.history.undoTarget;if(!h)return;h.sheet||(e.state=h.state,e.frame=h.frame,e.dir=h.dir);let R=Qe(!!h.sheet),K=u?e.history.redo(R):e.history.undo(R);e.state=K.state,e.frame=K.frame,e.dir=K.dir,K.sheet?(e.sheet=K.sheet,e.pixels=K.cell):Ee(e.sheet,e.pixels,g(),K.cell),m(),se()}function Oe(u){O=u;for(let[h,R]of L)R.classList.toggle("selected",h===O),R.setAttribute("aria-pressed",String(h===O))}for(let u of["pencil","eraser","fill","dropper"]){let h=j(u,()=>Oe(u));y.append(h),L.set(u,h)}let Ze=ke("mirror",!1,u=>{V=u});Oe(O),y.append(Ze,j("undo",()=>ze(!1)),j("redo",()=>ze(!0)));function De(){let u=Number(v.value);z.style.width=o*u+"px",z.style.height=l*u+"px",U.style.backgroundSize=u+"px "+u+"px",U.hidden=!ye||u<3,T.textContent=u+"×"}v.oninput=De;let Se=255;B.oninput=()=>{Se=255},z.append(I,p,U),k.append(z);function Be(u=!1){if(ae(p,c()),I.hidden=!X||_().frames<2,I.hidden||ae(I,c((e.frame+_().frames-1)%_().frames)),u){let h=w.children[e.frame]?.querySelector("canvas");h&&ae(h,c())}else for(let[h,R]of Array.from(w.querySelectorAll("canvas")).entries())ae(R,c(h));pe||ae(q,c())}function we(){if(clearTimeout(Ie),i.aborted)return;if(!pe){ae(q,c());return}let u=ft(_().frames,_().delays,_().rewind),h=u[me%u.length];ae(q,c(h.frame)),Ie=window.setTimeout(()=>{if(me=(me+1)%u.length,!me&&++Ne>=_().loop_count&&_().loop_count>0){pe=!1,Ue.textContent=s("play");return}we()},h.ms)}let Ue=j("stopPlay",()=>{pe=!pe,Ne=0,Ue.textContent=s(pe?"stopPlay":"play"),we()});i.addEventListener("abort",()=>clearTimeout(Ie),{once:!0});function Te(u,h){Ce(!0),Object.assign(e,wt(e.sheet,e.pixels,u,h)),e.dir=Math.min(e.dir,_().dirs-1),e.frame=Math.min(e.frame,_().frames-1),se()}function Ot(){let u=Y(),h=Z(["1","4","8"]),R=He("newState",ve("add",[N("stateName",u),N("dirs",h)],()=>{if(e.sheet.states.some(K=>K.name===u.value))throw Error(s("duplicate"));Te([...e.sheet.states,st(u.value,Number(h.value))]),e.state=e.sheet.states.length-1,e.dir=e.frame=0,se(),R.close()}))}function se(){x.replaceChildren(...e.sheet.states.map((F,W)=>{let J=(F.name||s("blankState"))+" · "+F.dirs+"×"+F.frames,ne=re(J,()=>{e.state=W,e.frame=e.dir=0,se()},W===e.state?"selected":"");return ne.title=J,ne}),j("newState",Ot));let u=Z(["1","4","8"],String(_().dirs)),h=ie(_().delays[e.frame]??1,.01);h.step="any",u.onchange=()=>{let F=structuredClone(e.sheet.states);F[e.state].dirs=Number(u.value),Te(F)},h.onchange=()=>{!h.value||!h.reportValidity()||(Ce(!0),_().delays[e.frame]=h.valueAsNumber,we())};let R={1:"↑",2:"↓",4:"→",8:"←",5:"↗",6:"↘",9:"↖",10:"↙"};C.replaceChildren(N("dirs",u),A(...je(_().dirs).map((F,W)=>re(R[F]+" "+F,()=>{e.dir=W,se()},W===e.dir?"selected":"")))),w.replaceChildren(...Array.from({length:_().frames},(F,W)=>{let J=re("",()=>{e.frame=W,se()},W===e.frame?"selected":""),ne=ge(o,l);return J.title=s("frame",{n:W+1}),J.setAttribute("aria-label",J.title),J.append(ne,E(W+1)),J}));let K=j("delFrame",()=>{let F=structuredClone(e.sheet.states),W=F[e.state];W.frames--,W.delays.splice(e.frame,1),Te(F,{state:e.state,frame:e.frame})});K.disabled=_().frames===1,M.replaceChildren(N("delay",h),ke("rewind",_().rewind,F=>{Ce(!0),_().rewind=F,me=0,we()}),A(j("addFrame",()=>{let F=structuredClone(e.sheet.states);F[e.state].frames++,F[e.state].delays.push(1),Te(F)}),K)),me=e.frame,Ne=0,Be(),we(),De()}function Xe(u){let h=p.getBoundingClientRect();return{x:Math.min(o-1,Math.max(0,Math.floor((u.clientX-h.left)*o/h.width))),y:Math.min(l-1,Math.max(0,Math.floor((u.clientY-h.top)*l/h.height)))}}function Fe(u,h,R){Q.textContent="("+h+", "+R+")  "+vt(u.data,(R*o+h)*4,4).toUpperCase()}function et(u,h){if(!ee)return;let{cell:R}=ee,[K,F,W]=Gt(B.value),J=O==="eraser"?[0,0,0,0]:[K,F,W,Se];if(O==="fill")Ke(R.data,o,l,u,h,J),V&&Ke(R.data,o,l,o-1-u,h,J);else for(let[ne,it]of ht(ee.x,ee.y,u,h))R.data.set(J,(it*o+ne)*4),V&&R.data.set(J,(it*o+o-1-ne)*4);ee.x=u,ee.y=h,Ee(e.sheet,e.pixels,g(),R),Be(!0),Fe(R,u,h)}p.onpointerdown=u=>{if(u.button!==0||ee)return;let{x:h,y:R}=Xe(u),K=c();if(p.focus(),Fe(K,h,R),O==="dropper"){B.value=vt(K.data,(R*o+h)*4),Se=K.data[(R*o+h)*4+3];return}Ce(),p.setPointerCapture(u.pointerId),ee={id:u.pointerId,x:h,y:R,cell:K},et(h,R)},p.onpointermove=u=>{let{x:h,y:R}=Xe(u);ee?.id===u.pointerId&&O!=="fill"?et(h,R):Fe(ee?.cell??c(),h,R)},p.onlostpointercapture=()=>{ee=void 0},p.onpointerup=u=>{p.hasPointerCapture(u.pointerId)&&p.releasePointerCapture(u.pointerId)},window.addEventListener("keydown",u=>{if(document.querySelector("dialog[open]")||u.target instanceof Element&&u.target.closest("input,textarea,select,[contenteditable]"))return;let h=u.key.toLowerCase();if(u.ctrlKey||u.metaKey){(h==="z"||h==="y")&&(u.preventDefault(),ze(h==="y"||u.shiftKey));return}let R={b:"pencil",e:"eraser",g:"fill",i:"dropper"};R[h]&&Oe(R[h]),h==="m"&&Ze.querySelector("input").click()},{signal:i}),oe.append(q,Ue,w,M);let tt=t.instances.filter(u=>u.runtime.state==="running"),Ae=Z(tt.map(u=>[u.id,u.name]));async function rt(u){let h=ge(e.pixels.width,e.pixels.height);ae(h,e.pixels);let R={path:n,width:o,height:l,states:e.sheet.states,png_base64:h.toDataURL("image/png").split(",")[1],...u&&{live_push_target:Ae.value}},K=e.history.undoTarget,F=Ae.value,W=Ae.selectedOptions[0]?.text,J=await P.request("atelier/dmi/save",{method:"POST",body:R,signal:i,wrap:"result"});if(e.history.undoTarget===K&&(We.delete(a),e.dirty=!1,f.textContent=n),te(s("saved")+" · "+n),u)try{J.live_push||await P.request("dev/hot-reload",{method:"POST",body:{instance_id:F,paths:[n]},signal:i}),te(s("pushSent",{name:W}))}catch(ne){throw Error(s("partialPush",{error:String(ne)}))}}let nt=j("push",()=>rt(!0));nt.disabled=!tt.length;let Dt=A(...xt.map(u=>{let h=re("",()=>{B.value=u,Se=255},"swatch");return h.style.backgroundColor=u,h.title=s("color")+" "+u,h.setAttribute("aria-label",h.title),h})),ot=H("states",x);t.root.querySelector(".rail")?.append(ot),i.addEventListener("abort",()=>ot.remove(),{once:!0}),r.append(f,b("div","pixel-layout",H("editor",y,k,A(N("zoom",v),T,ke("grid",!0,u=>{ye=u,De()}),ke("onion",!1,u=>{X=u,Be()})),A(N("color",B),Dt),Q),H("animation",C,oe)),A(j("saveDmi",()=>rt(!1),"primary"),N("selectInstance",Ae),nt)),e.dirty&&(f.textContent+=" *"),se()}var Ct=(t,r)=>Math.max(1,Math.min(r,t));function St(t,r,n,i,a,e){let o=Math.min(a,35),l=Math.min(e,23);return{path:t,z:i,width:o,height:l,x:Ct(r-Math.floor(o/2),a-o+1),y:Ct(n-Math.floor(l/2),e-l+1)}}async function Tt(t,r,n,i){let a=await P.request("atelier/gags/config",{query:{path:n},wrap:"config",signal:i}),e=Z(a.states.map(k=>[k,k||s("blankState")])),o=Z(je(8).map(k=>String(k))),l=Z(["4","8","12"].map(k=>[k,k+"×"]),"8"),d=Y(a.inferred_icon_path??""),g=ie(0),c=b("img","pixel-image"),m=D(),f=S("");c.alt=s("preview");let x=b("div","gags-stage",c),y=32,C=0;function w(){c.style.width=y*Number(l.value)+"px"}let p=Array.from({length:a.color_slots},(k,q)=>Y(["#d19345","#f5d6a0","#65e6d3","#7099ba"][q%4],"color"));async function z(){let k=++C,q=await P.request("atelier/gags/render",{method:"POST",signal:i,wrap:"result",body:{config_path:n,icon_state:e.value,dir:Number(o.value),frame:g.valueAsNumber||0,icon_path:d.value||void 0,colors:p.map(I=>I.value)}});k!==C||i.aborted||(y=q.width,c.src="data:image/png;base64,"+q.png_base64,w(),f.textContent=q.missing_icon??"",m.replaceChildren(...q.layers.map(I=>A(G(s(I.found?"detected":"missing"),I.found?"ok":"bad"),E(I.layer_type),E(I.icon_state),E(I.blend_mode),E(I.applied_color)))))}for(let k of[e,o,d,g,...p])k.onchange=()=>$(z);l.onchange=w,r.append(E(n),b("div","inspector-grid",H("palette",N("path",d),le(N("states",e),N("dirs",o),N("frames",g),N("zoom",l)),A(...p.map((k,q)=>N(s("color")+" "+(a.color_ids[q]??q+1),k))),j("random",async()=>{for(let k of p)k.value="#"+Math.floor(Math.random()*16777216).toString(16).padStart(6,"0");await z()})),H("preview",x,f)),H("layers",m)),await z()}async function At(t,r,n,i,a){let e=Z(["1"]),o=Z(["1","2","4","8"].map(v=>[v,v+"×"])),l=D(),d=E(""),g=D(S(s("tileHint"))),c=b("div","hit-list"),m=Y("","search"),f=b("img","map-image"),x=b("div","map-pins"),y=b("div","map-sheet",f,x),C=b("div","map-viewport",y);f.draggable=!1,f.alt=s("dmm"),C.tabIndex=0;let w,p,z=[],k=0,q=0;function I(v,T,_,O){let V=bt(v,T,w.width,w.height),X=re("",()=>Q(v,T),"pin"+(O?" focus":""));return X.style.left=V.left+"%",X.style.top=V.top+"%",X.title=_,X.setAttribute("aria-label",_),X}function U(){if(!w)return;let v=Number(e.value);x.replaceChildren(...z.filter(T=>T.z===v).map(T=>I(T.x,T.y,T.path+" ("+[T.x,T.y,T.z].join(",")+")",!1))),p?.z===v&&x.append(I(p.x,p.y,s("tile")+" "+[p.x,p.y,v].join(","),!0))}async function Q(v,T,_=Number(e.value)){let O=++q;if(_!==Number(e.value)&&(e.value=String(_),await oe(_)),O!==q||i.aborted)return;p={x:v,y:T,z:_},U();let V=await P.request("atelier/dmm/tile",{query:{path:n,x:v,y:T,z:_},signal:i,wrap:"tile"});O!==q||i.aborted||g.replaceChildren(E("("+[v,T,_].join(", ")+") · "+(V.key??"—")),...V.prefabs.map(X=>b("div","record",A(G(s(X.kind)),E(X.path)),...(X.vars??[]).map(ye=>E(ye.key+" = "+ye.value)))))}async function oe(v){let T=++k,_=await P.request("atelier/dmm/summary",{query:{path:n,z:v},wrap:"summary",signal:i});T!==k||i.aborted||(w=_,e.replaceChildren(...w.z_levels.map(O=>new Option(String(O),String(O)))),e.value=String(w.z_level),f.src="data:image/png;base64,"+w.minimap_png_base64,d.textContent=w.width+" × "+w.height+" · Z "+w.z_level,l.replaceChildren(...w.legend.map(O=>{let V=b("i","legend-color");return V.style.backgroundColor=O.color,A(V,E(O.label),G(String(O.count)))})),U())}e.onchange=()=>{q++,p=void 0,g.replaceChildren(S(s("tileHint"))),$(()=>oe(Number(e.value)))},o.onchange=()=>{y.style.width=Number(o.value)*100+"%"};let M;y.onpointerdown=v=>{v.button!==0||v.target.closest("button")||!w||(y.setPointerCapture(v.pointerId),M={x:v.clientX,y:v.clientY,left:C.scrollLeft,top:C.scrollTop,moved:!1})},y.onpointermove=v=>{if(!M)return;let T=v.clientX-M.x,_=v.clientY-M.y;Math.hypot(T,_)>4&&(M.moved=!0),M.moved&&(C.scrollLeft=M.left-T,C.scrollTop=M.top-_)},y.onpointerup=v=>{if(!M)return;let T=M.moved;if(M=void 0,!T){let _=y.getBoundingClientRect(),O=gt((v.clientX-_.left)/_.width,(v.clientY-_.top)/_.height,w.width,w.height);$(()=>Q(O.x,O.y))}},y.onpointercancel=()=>{M=void 0},C.onkeydown=v=>{if(!w||!["ArrowLeft","ArrowRight","ArrowUp","ArrowDown","Enter"].includes(v.key))return;v.preventDefault();let T=(p?.x??1)+ +(v.key==="ArrowRight")-+(v.key==="ArrowLeft"),_=(p?.y??1)+ +(v.key==="ArrowUp")-+(v.key==="ArrowDown");$(()=>Q(Math.max(1,Math.min(w.width,T)),Math.max(1,Math.min(w.height,_))))};let L=S(""),B=ve("search",[N("mapSearch",m)],async()=>{if(!m.value.trim()){z=[],c.replaceChildren(),L.textContent="",U();return}let v=await P.request("atelier/dmm/search",{query:{path:n,q:m.value,limit:200},signal:i,wrap:"result"});z=v.matches,L.textContent=s("hits",{n:v.total_matches})+(v.truncated?" · "+z.length:""),U(),c.replaceChildren(...z.map(T=>re("("+[T.x,T.y,T.z].join(", ")+") "+T.path,async()=>{await Q(T.x,T.y,T.z),x.querySelector(".focus")?.scrollIntoView({block:"nearest",inline:"nearest"})},"file-choice")))});r.append(E(n),H("dmm",A(N("level",e),N("zoom",o),d,!P.demo&&j("editRegion",()=>{w&&a(St(n,p?.x??Math.ceil(w.width/2),p?.y??Math.ceil(w.height/2),w.z_level,w.width,w.height))},"primary")),C),le(H("tile",g),H("legend",l)),H("mapSearch",B,L,c)),await oe(1)}var Ve;async function Mt(t,r,n){Ve??=new Promise((a,e)=>{let o=document.createElement("script");o.services=fe.services,o.src=fe.services.withBridgeToken("./world.js"),o.onload=o.onerror=()=>{o.remove(),o.mount?a(o.mount):(Ve=void 0,e(Error(s("error"))))},document.head.append(o)});let i=S(s("loading"));t.replaceChildren(i);try{let a=await Ve;r.aborted||a(t,r,n)}finally{i.remove()}}var Je="world",Pt={};function Rt(t){t.initialTool&&(Je=t.initialTool);let r=b("div",t.embedded?"embed-subtabs":""),n=b("div","atelier-layout"),i=b("div","atelier-top row",!t.embedded&&b("h1","",s("atelier")),r);t.root.append(i,n);let a=xe(t.signal);function e(o,l){a.abort(),a=xe(t.signal),Je=o;let d=a.signal;if(r.replaceChildren(ut(["world","dmm","dmi","gags"],o,e)),n.className=o==="world"?"world-root":"atelier-layout",o==="world"){$(()=>Mt(n,d,l));return}let g=b("aside","rail stack"),c=b("div","atelier-editor stack"),m=D(),f=Y("","search");n.replaceChildren(g,c),g.append(b("h3","",s("paths")),N("search",f),m);let x=xe(a.signal),y=0,C="",w=0;function p(k){x.abort(),x=xe(a.signal),c.replaceChildren(),C=Pt[o]=k;for(let q of m.querySelectorAll("button"))q.classList.toggle("current",q.dataset.path===k);$(()=>o==="dmm"?At(t,c,k,x.signal,q=>e("world",q)):(o==="dmi"?_t:Tt)(t,c,k,x.signal))}async function z(){let k=++y,q=o==="dmi"?"dmi/tree":o+"/list",I=await P.request("atelier/"+q,{query:{q:he(f.value),limit:500},wrap:o==="gags"?"configs":"files",signal:d});if(!(k!==y||d.aborted)){for(let U of I)U.path=he(U.path);if(m.replaceChildren(...I.map(U=>{let Q=j(U.name,()=>p(U.path),"file-choice");return Q.title=U.path,Q.dataset.path=U.path,Q.classList.toggle("current",U.path===C),Q})),!I.length){m.append(S(s("noAssets")));return}C||p(I.find(U=>U.path===Pt[o])?.path??I[0].path)}}o==="dmi"&&g.append(j("newDmi",()=>kt(async k=>{f.value="",await z(),p(k)},a.signal))),f.oninput=()=>{clearTimeout(w),y++,w=window.setTimeout(()=>$(z),150)},a.signal.addEventListener("abort",()=>clearTimeout(w),{once:!0}),$(z)}e(Je)}function jt(t){return t.status==="partial"?[".dmrec.partial","amber"]:t.status==="recovered"?[".recovered.dmrec","ok"]:[t.kind==="visual"?".dmrec":".dmreplay",""]}function Et(t=""){let r=new Map;for(let n of t.split(`
`)){let i=n.trimEnd(),a=i.lastIndexOf(" ");if(a<1)continue;let e=i.slice(0,a).split(";"),o=e.at(-1).trim();if(!o||o==="(vm_overhead)"||e[0]==="tick"&&e.length<=2)continue;let l=Number(i.slice(a+1));l>0&&Number.isFinite(l)&&r.set(o,(r.get(o)??0)+l)}return[...r].sort((n,i)=>i[1]-n[1]).slice(0,8)}function Lt(t){let r=t?.next_round_standby??t?.warm_standby??t?.warmStandby??t?.prewarm_next_round??t?.next_round??t?.warm_standby_state,n=typeof r=="object"&&r?r.state??r.status??r.ready:r;return typeof n=="number"?["idle","warming","snapshotReady","liveReady"][n]??"missing":n===!0?"ready":n===!1?"idle":n||"missing"}function ce(t){if(t==null)return"—";if(t<1024)return t+" B";let r=t<1048576?1:t<1073741824?2:3;return(t/1024**r).toFixed(1)+[""," KiB"," MiB"," GiB"][r]}function _e(t){let r=Math.floor((t.duration_ms??0)/1e3),n=t.duration_ms==null?"":Math.floor(r/60)+":"+String(r%60).padStart(2,"0");return[t.map_name||t.header?.map_name||t.world_name||t.header?.world_name,n,ce(t.size_bytes??t.byte_len)].filter(Boolean).join(" · ")}function qt(t,r){let n=encodeURIComponent(r.id??r.round_id??r.filename??""),i=new URL(t).origin;function a(e,o){if(e)try{let l=new URL(e,t);if(l.origin===i&&!l.username&&!l.password&&/^https?:$/.test(l.protocol))return l.href}catch{}return new URL(o,t).href}return{download:a(r.download_url||(r.path?.startsWith("/api/replays/")?r.path:void 0),"/api/replays/"+n+"/file"),watch:a(r.watch_url,"/?replay="+n)}}function Ye(t){let r=0,n=b("div","phase-bar"),i=A();return Object.entries(t??{}).forEach(([a,e],o)=>{let l=typeof e=="number"?e:e.total_ms,d=b("i","phase-"+o),g=a+" "+l+" ms";r+=l,d.style.flex=String(l),d.title=g,n.append(d),i.append(b("span","phase-label phase-"+o,g))}),{total:r,bar:n,labels:i}}function ue(t){return t instanceof de&&t.status===404?s("unsupportedRound"):t instanceof Error?t.message:s("error")}var be=t=>+t.toFixed(3);function $t(t){let{ticks:r,heap_summary:n}=t,i=D(),a=D();if(r?.length){let d=function(){let g=r[l.valueAsNumber],{bar:c,labels:m}=Ye({VM:be(g.vm_ms),GC:be(g.gc_ms),View:be(g.view_ms),Input:be(g.input_ms)}),f=s("roundTick",{n:g.tick});l.setAttribute("aria-valuetext",f),a.replaceChildren(A(G(f),m),c)};var o=d;let l=Y("","range");l.setAttribute("aria-label",s("tickHistory")),l.min="0",l.max=String(r.length-1),l.value=l.max,l.oninput=d,d(),i.append(a),r.length>1&&i.append(b("label","tick-history",S(s("tickHistory")),l))}else i.append(S(s("missing")));let e=Et(t.stacks_folded);return D(i,b("h4","",s("hotProcedures")+" · stacks.folded"),e.length?b("div","hot-procs",...e.map(([l,d])=>A(E(l),S(d/1e3+" ms")))):S(s("emptyStacks")),b("h4","",s("heapSummary")),n?A(G(s("objectsCount",{n:n.total_objs})),G(s("listsCount",{n:n.live_lists})),S(s("gcQueue",{pending:n.gc_pending,active:n.gc_collecting}))):S(s("missing")),n?.top_types?.length?A(...n.top_types.slice(0,5).map(([l,d])=>E(l+" × "+d))):null)}function Le(t,r){let n=t+"/incidents",i=b("div","replay-list",S(s("loading"))),a=D();a.setAttribute("aria-live","polite");let e=0,o=0,l="",d="";function g(f){let x=new Date(f.captured_unix_ms).toLocaleString(),y=re("",async()=>{let w=++e;if(i.querySelector('[aria-expanded="true"]')?.setAttribute("aria-expanded","false"),d===f.id){d="",a.replaceChildren();return}d=f.id,y.setAttribute("aria-expanded","true"),a.replaceChildren(S(s("loading")));try{if(!/^[a-zA-Z0-9_-]{1,128}$/.test(f.id))throw Error(s("invalid"));let p=await P.request(n+"/"+f.id,{signal:r,wrap:"incident"});w===e&&a.replaceChildren($t(p))}catch(p){!r.aborted&&w===e&&a.replaceChildren(S(p instanceof de&&p.status===404?s("incidentGone"):ue(p)))}},"incident");y.setAttribute("aria-expanded",String(d===f.id));let C=G(be(f.spike_ms)+" / "+be(f.budget_ms)+" ms",f.spike_ms>f.budget_ms?"amber":"");return C.title=s("spikeBudget"),y.append(E(x),E(s("roundTick",{n:f.tick})),C,b("span","",f.trigger_reason),S(s("clientsCount",{n:f.client_count}))),y}async function c(){let f=++o;try{let x=await P.request(n,{signal:r,wrap:"incidents"});if(f!==o)return;if(!Array.isArray(x))throw Error(s("missing"));m.hidden=!1;let y=x.map(C=>C.id).join(",")||"empty";if(l===y)return;d&&!x.some(C=>C.id===d)&&(++e,d="",a.replaceChildren()),x.sort((C,w)=>w.captured_unix_ms-C.captured_unix_ms),i.replaceChildren(...x.map(g)),x.length||i.append(S(s("none"))),l=y}catch(x){if(f!==o||r.aborted)return;l="",m.hidden=x instanceof de&&x.status===404,i.replaceChildren(S(ue(x)))}}let m=j("captureBlackbox",async()=>{try{await P.request(n+"/capture",{signal:r,method:"POST"}),te(s("roundQueued")),await new Promise(f=>setTimeout(f,500)),r.aborted||await c()}catch(f){r.aborted||te(f instanceof de&&f.status===503?s("captureUnavailable"):ue(f),!0)}},"primary");return $(c),Pe(r,15e3,async()=>{m.hidden||await c()}),H("blackbox",A(m,j("refresh",c,"text-btn")),i,a)}var qe={arithmetic:"world.log << 6 * 7",list:`var/list/deck = list("Bridge", "Engineering")
world.log << deck[2]`,coords:`var/turf/T = locate(1, 1, 1)
world.log << "[T.x],[T.y],[T.z]"`};function It(t){let{total:r,bar:n,labels:i}=Ye(t.phases_ms),a=typeof t.ticks=="object"?t.ticks.count:t.ticks,e=D(E((a??0)+" ticks · "+r.toFixed(2)+" ms"),n,i);for(let[o,l]of[["top_procs",t.top_procs],["top_natives",t.top_natives]]){e.append(b("h4","mono",s(o)));for(let d of[...l??[]].sort((g,c)=>c.share_pct-g.share_pct)){let g=b("i");g.style.width=Math.max(0,Math.min(100,d.share_pct))+"%",e.append(b("div","flame",g,A(E(d.name),S(s("calls",{n:d.calls})+" · "+(d.self_ms??d.total_ms)+" ms · "+d.share_pct+"%"))))}}return e}function Wt(t){let r=Z(Object.keys(qe)),n=at(qe.arithmetic),i=D();r.onchange=()=>{n.value=qe[r.value]};async function a(){let e=await P.request("dev/repro",{method:"POST",body:{code:n.value,vs_byond:!0,ticks:2},wrap:"result",allowFailure:!0,signal:t}),o=e.dmrun_stdout??e.dmrun_log??"",l=e.byond_stdout??e.byond_log??"",d=yt(o,l),g=(m,f,x)=>D(A(E(m),S((f??"—")+" ms")),b("pre","diff",...d.filter(y=>y.kind!==x).map(y=>b("div",y.kind,y.text||" ")))),c=e.matched??e.match;i.replaceChildren(G(s(e.byond_available===!1?"missing":c?"matched":"mismatch"),c?"ok":"bad"),le(g("DMRun",e.dmrun_ms,"add"),g("BYOND 516",e.byond_ms,"remove")));for(let m of[e.error,e.dmrun_stderr,e.byond_stderr])m&&i.append(b("pre","diagnostic",m))}return P.demo&&$(a),H("lab",N("preset",r),N("code",n),j("compare",a,"primary"),i)}async function Vt(t,r){let n=await P.request("dev/toolchain",{signal:r,wrap:"toolchain"});for(let[i,a]of[["dmrun-lsp","dmrun_lsp"],["dmrun-dap","dmrun_dap"],["dmrun-pack","dmrun_pack"],["./dm","dm_cli"],["BYOND 516","byond"]]){let e=n[a]??n[i],o=Array.isArray(e)?e.length>0:e?.available,l=G(s(o?"detected":"missing"),o?"ok":""),d=A(E(i),l);t.append(d),d.title=Array.isArray(e)?e.join(`
`):e?.path??e?.version??""}}function Jt(t,r,n){let i=b("div","replay-list"),a=D();a.setAttribute("role","status");let e=j("recoverPartial",async()=>{a.replaceChildren(S(s("loading")));try{let c=await P.request(r+"/replay/recover",{method:"POST",signal:t}),{recovered:m,skipped:f,errors:x}=c;a.replaceChildren(G(s("recoveryResult",{n:m.length,skip:f,errors:x.length}),x.length||f?"amber":"ok"),...m.map(y=>A(E(y.name),y.incomplete&&S(s("lostTail",{size:ce(y.discarded_tail_bytes)})))),...x.map(y=>b("span","bad mono",y.name+" · "+y.error))),await g()}catch(c){t.aborted||a.replaceChildren(b("span","bad",ue(c)))}},"primary"),o=n?A(e,S(s("recoverTarget",{name:n}))):S(s("recoverOffline"));o.hidden=!0;function l(c){let m=c.kind==="visual",f=[m?_e(c):ce(c.size_bytes)];c.markers_count!=null&&f.push(s(c.markers_count===1?"oneMarker":"markers",{n:c.markers_count}));let[x,y]=jt(c),C=A(G(x,y),E(c.path),S(f.join(" · "))),w=D();return w.setAttribute("role","status"),c.error&&w.append(S(c.error)),m||C.append(j("verifyReplay",async()=>{w.replaceChildren(G(s("verifyingReplay"),"amber"));try{let p=await P.request("dev/replays/verify",{method:"POST",body:{path:c.path},signal:t,allowFailure:!0}),z=p.timed_out?"verifyTimeout":p.passed?"verifyPass":"verifyFail";w.replaceChildren(A(G(s(z),p.passed?"ok":"bad"),E(p.elapsed_ms+" ms · "+s("exitCode",{n:p.exit_code}))));let k=[p.stdout,p.stderr].filter(Boolean).join(`
`);k&&w.append(b("pre","",k))}catch(p){t.aborted||w.replaceChildren(b("span","bad",String(p)))}})),b("div","detail",C,w)}let d=0;async function g(){let c=++d;o.hidden=!0,i.replaceChildren(S(s("loading")));try{let m=await P.request("dev/replays",{signal:t,wrap:"replays"});if(c!==d)return;o.hidden=!m.some(f=>f.status==="partial"),i.replaceChildren(...m.map(l)),m.length||i.append(S(s("none")))}catch(m){!t.aborted&&c===d&&i.replaceChildren(S(String(m)))}}return $(g),H("replays",o,a,i,j("refresh",g))}function Nt(t){let{signal:r}=t,n=Z(t.instances.map(l=>[l.id,l.name]),t.selected);n.onchange=()=>t.navigate("developer",n.value),t.embedded?t.root.append(A(N("selectInstance",n))):t.root.append(A(b("h1","",s("developer")),N("selectInstance",n)));let i=b("div","dev-grid"),a=D(),e="instances/"+encodeURIComponent(t.selected);if(t.root.append(i),!t.selected)i.append(H("newInstance",S(s("emptyFleet")),ct(t)));else{let l={instance:t.selected,instance_id:t.selected},d={instance_id:t.selected},g=D(),c=D(),m=G(s("waiting")),f=!1;async function x(){let p=await P.request("dev/hot-reload",{signal:r,query:l,wrap:"status"}),z=b("div","stat-grid");for(let k of["watched_files","reload_count","failed_reload_count","rsc_rev","skin_rev","client_rev","last_reload_ms","total_procs_reloaded","total_assets_reloaded"])z.append(b("div","stat",S(s(k)),E(p[k])));g.replaceChildren(A(G(s(p.enabled?"enabled":"disabled"),"ok"),S(s("watch")+" · "+s(p.watch?"enabled":"disabled"))),z);for(let[k,q]of[["changes",p.last_changed_files],["procs",p.recompiled_procs],["errors",p.errors]])g.append(b("div","detail",S(s(k)),b("pre","",q?.length?q.map(I=>typeof I=="string"?I:JSON.stringify(I)).join(`
`):s("none"))))}async function y(){let p=await P.request("dev/profile/status",{signal:r,query:l,wrap:"status"});m.textContent=s(p.active?"sampling":"idle"),p.phases_ms&&!c.childElementCount&&c.append(It(p))}let C=p=>P.request("dev/profile/stop",{method:"POST",query:{format:p},body:d,signal:r,wrap:p==="json"?"summary":"trace"});i.append(H("hot",g,j("reload",async()=>{await P.request("dev/hot-reload",{method:"POST",body:d,signal:r}),await x(),te(s("reload")+" · "+s("done"))},"primary")),H("profile",m,A(j("sample",async()=>{await P.request("dev/profile/start",{method:"POST",body:{...d,max_ticks:600,max_seconds:60},signal:r}),await y()}),j("analyze",async()=>{let p=await C("json");c.replaceChildren(It(p)),await y()}),j("trace",async()=>{let p=await C("chrome"),z=URL.createObjectURL(new Blob([JSON.stringify(p)],{type:"application/json"})),k=b("a");k.href=z,k.download="dmrun-trace.json",k.click(),setTimeout(()=>URL.revokeObjectURL(z),1e3),await y()})),c));async function w(){if(!f){f=!0;try{let p=await Promise.allSettled([x(),y()]);!r.aborted&&p[0].status==="rejected"&&g.replaceChildren(S(String(p[0].reason))),!r.aborted&&p[1].status==="rejected"&&(m.textContent=s("missing"))}finally{f=!1}}}$(w),Pe(r,5e3,w)}let o=t.instances.find(l=>l.id===t.selected&&l.runtime.state==="running");o&&i.append(Le(e,r)),i.append(Jt(r,e,o?.name),Wt(r),H("tools",a,j("vscode",()=>Me(JSON.stringify({"dmrun.studioUrl":location.protocol==="file:"?"http://127.0.0.1:8400":location.origin,"dmrun.lspPath":"dmrun-lsp","dmrun.defines":["CBT"]},null,2))))),$(()=>Vt(a,r))}function zt(t,r,n){let i=G(""),a=G(s("waiting")),e=E(""),o=Y();o.placeholder=s("bookmarkName"),o.setAttribute("aria-label",o.placeholder),o.maxLength=120;let l=b("div","replay-list",S(s("loading"))),d=b("div","replay-list");d.hidden=!0;function g(M){return M instanceof Error&&M.message==="warm standby disabled"?s("standbyDisabled"):ue(M)}let c=0,m=0,f=!1,x=!1,y=0,C;async function w(){let M=++m;y=Date.now();try{let L=await P.request(t+"/replays",{signal:n,wrap:"replays"});if(M!==m)return;let B=Array.isArray(L)?L:L.items;if(!Array.isArray(B))throw Error(s("missing"));l.replaceChildren(...B.map(v=>{let T=qt(r,v),_=b("a","button",s("downloadReplay"));_.href=T.download,_.download=v.filename||(v.id??v.round_id)+".dmrec";let O=b("a","button",s("watchReplay"));O.href=T.watch;for(let V of[_,O])V.target="_blank",V.rel="noopener noreferrer";return A(E(v.round_id??v.id??v.filename),S(_e(v)),_,O,j("copyReplay",()=>Me(_.href),"text-btn"))})),B.length||l.append(S(s("none")))}catch(L){M===m&&!n.aborted&&l.replaceChildren(S(L instanceof de&&L.status===404?s("unpublished"):g(L)))}}async function p(){let M=++c;x=!0;try{let L=await P.request(t+"/replay/status",{signal:n});if(M!==c)return;if(typeof L.recording!="boolean")throw Error(s("missing"));let B=L.recording;d.hidden=!L.recovered?.length,d.replaceChildren(...(L.recovered??[]).map(_=>A(G(".recovered.dmrec","ok"),E(_.name),S(_e(_))))),a.className="badge "+(B?"ok":""),a.textContent=s(B?"recording":"idle");let v=L.ticks??L.total_ticks,T=L.bytes??L.bytes_written??L.size_bytes;e.textContent=[v!=null?v+" ticks":C!=null?s("roundTick",{n:C}):"— ticks",T==null?"— B":ce(T),L.dropped&&s("replayDropped",{n:L.dropped})].filter(Boolean).join(" · "),k.hidden=!1,k.textContent=s(B?"stopReplay":"startReplay"),I.hidden=!B}catch(L){if(M!==c||n.aborted)return;d.hidden=!0,a.className="muted",a.textContent=g(L),e.textContent="",k.hidden=I.hidden=!0}finally{M===c&&(x=!1)}}async function z(M,L){if(!f){f=U.inert=!0,++c;try{let B=await P.request(t+"/"+M,{method:"POST",signal:n,body:L});L&&(o.value=""),M==="replay/stop"&&$(w),te(B.message||s("roundQueued")),(M==="replay/start"||M==="replay/stop")&&await new Promise(v=>setTimeout(v,250))}catch(B){n.aborted||te(g(B),!0)}finally{n.aborted||await p(),f=U.inert=!1}}}let k=j("startReplay",()=>z(I.hidden?"replay/start":"replay/stop")),q=j("addBookmark",()=>{if(o.value.trim())return z("replay/bookmark",{label:o.value.trim()});o.focus()});o.onkeydown=M=>{M.key==="Enter"&&!M.isComposing&&q.click()};let I=A(o,q);I.classList.add("bookmark"),k.hidden=I.hidden=!0;let U=D(A(S(s("standby")),i,j("warmNext",()=>z("prewarm-next-round"),"primary")),A(S(s("liveReplay")),a,e,k,I)),Q=D(H("roundControls",U,A(b("h4","",s("archives")),j("refresh",w,"text-btn")),d,l),Le(t,n));function oe(M){let L=M?.raw_status?.warm_standby_bytes;C=M?.tick;let B=Lt(M?.raw_status);i.textContent=s(B)+(L?" · "+ce(L):""),i.className="badge "+(B==="warming"?"amber":/ready/i.test(B)?"ok":""),!f&&!x&&$(p),Date.now()-y>3e4&&$(w)}return{card:Q,update:oe}}document.head.append(b("style","",pt));fe.tools={atelier:Rt,developer:Nt,roundControls:zt};})();
