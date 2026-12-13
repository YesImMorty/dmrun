// All drawing coordinates are in final-image pixels. The working surface stores
// unrounded sRGB channel values at twice the output resolution in both axes.
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';

const W = 1600, H = 520, S = 2, stride = W * S, rows = H * S;
const surface = new Float32Array(stride * rows * 3);
const radians = Math.PI / 180;
const rgb = hex => [0, 2, 4].map(i => parseInt(hex.slice(i, i + 2), 16));
const amber = rgb('f59e0b'), gold = rgb('fcd34d'), copper = rgb('c2640a');
const teal = rgb('14b8a6'), mint = rgb('5eead4'), emerald = rgb('10b981');
const ivory = rgb('f6f4ee'), rail = rgb('64748b'), grid = rgb('334155');
const steel = rgb('91a5b0'), slate = rgb('344b5a'), dark = rgb('101b27');
const cx = 1150, cy = 260;
const mix = (a, b, k) => a.map((v, i) => v + (b[i] - v) * k);
const clamp = x => Math.max(0, Math.min(1, x));
function blend(index, color, alpha) {
  for (let k = 0; k < 3; k++) surface[index+k] += (color[k]-surface[index+k])*alpha;
}
function atmosphere() {
  const left = rgb('080b11'), middle = rgb('0d1422'), right = rgb('090d16');
  for (let x = 0; x < stride; x++) {
    const px = (x + .5) / S;
    const base = px < cx ? mix(left, middle, px / cx) : mix(middle, right, (px-cx)/(W-cx));
    const horizontal = ((px-cx)/335)**2;
    for (let y = 0; y < rows; y++) {
      const py = (y + .5) / S;
      const light = Math.exp(-horizontal - ((py-cy)/230)**2);
      const i = 3 * (y*stride+x);
      surface[i] = base[0] + 2*light;
      surface[i+1] = base[1] + 12*light;
      surface[i+2] = base[2] + 15*light;
    }
  }
}
// Fractional coverage across one working pixel also preserves the finest
// instrument graduations when a stroke falls between sample centers.
function line(a, b, width, color, opacity = 1) {
  const dx = b[0]-a[0], dy = b[1]-a[1], len2 = dx*dx+dy*dy;
  const reach = width/2 + .5/S;
  const x0 = Math.max(0, Math.floor((Math.min(a[0],b[0])-reach)*S));
  const x1 = Math.min(stride, Math.ceil((Math.max(a[0],b[0])+reach)*S));
  const y0 = Math.max(0, Math.floor((Math.min(a[1],b[1])-reach)*S));
  const y1 = Math.min(rows, Math.ceil((Math.max(a[1],b[1])+reach)*S));
  for (let y = y0; y < y1; y++) {
    const v = (y+.5)/S-a[1];
    for (let x = x0; x < x1; x++) {
      const u = (x+.5)/S-a[0];
      const t = len2 ? clamp((dx*u+dy*v)/len2) : 0;
      const edge = reach - Math.hypot(u-t*dx,v-t*dy);
      if (edge > 0) blend(3*(y*stride+x), color, opacity*clamp(edge*S));
    }
  }
}
function trace(points, width, color, opacity = 1) {
  for (let i=1; i<points.length; i++) line(points[i-1],points[i],width,color,opacity);
}
function polygon(points, fill, outline, width = .9) {
  const ys = points.map(p=>p[1]);
  const low = Math.max(0,Math.ceil(Math.min(...ys)*S-.5));
  const high = Math.min(rows,Math.ceil(Math.max(...ys)*S-.5));
  for (let y=low; y<high; y++) {
    const py=(y+.5)/S, hits=[];
    for (let i=0; i<points.length; i++) {
      const a=points[i], b=points[(i+1)%points.length];
      if ((a[1]>py)!==(b[1]>py)) hits.push(a[0]+(py-a[1])*(b[0]-a[0])/(b[1]-a[1]));
    }
    hits.sort((a,b)=>a-b);
    for (let i=0; i+1<hits.length; i+=2) {
      const start=Math.max(0,Math.ceil(hits[i]*S-.5));
      const end=Math.min(stride,Math.ceil(hits[i+1]*S-.5));
      for (let x=start; x<end; x++) surface.set(fill,3*(y*stride+x));
    }
  }
  if (outline) trace([...points,points[0]],width,outline);
}
function disc(x,y,r,color) { line([x,y],[x,y],2*r,color); }
function ellipsePoint(x,y,rx,ry,angle,tilt=0) {
  const a=angle*radians, t=tilt*radians;
  const u=rx*Math.cos(a), v=ry*Math.sin(a);
  return [x+u*Math.cos(t)-v*Math.sin(t), y+u*Math.sin(t)+v*Math.cos(t)];
}
function arc(x,y,rx,ry,start,end,tilt,width,color,opacity=1) {
  const segments=Math.max(1,Math.ceil((end-start)*radians*Math.max(rx,ry)/4));
  let last=ellipsePoint(x,y,rx,ry,start,tilt);
  for(let i=1;i<=segments;i++) {
    const p=ellipsePoint(x,y,rx,ry,start+(end-start)*i/segments,tilt);
    line(last,p,width,color,opacity);
    last=p;
  }
}
function ring(radius,start,end,width,color,opacity=1) {
  arc(cx,cy,radius,radius,start,end,0,width,color,opacity);
}
function halo(x,y,sigma,color,strength) {
  const limit=3.5*sigma;
  for(let j=Math.max(0,Math.floor((y-limit)*S));j<Math.min(rows,(y+limit)*S);j++) {
    const dy=(j+.5)/S-y;
    for(let i=Math.max(0,Math.floor((x-limit)*S));i<Math.min(stride,(x+limit)*S);i++) {
      const dx=(i+.5)/S-x;
      const alpha=strength*Math.exp(-(dx*dx+dy*dy)/(2*sigma*sigma));
      const idx=3*(j*stride+i);
      for(let k=0;k<3;k++) surface[idx+k]+=color[k]*alpha;
    }
  }
}
function cross(x,y,size,color,opacity) {
  line([x-size,y],[x+size,y],.8,color,opacity);
  line([x,y-size],[x,y+size],.8,color,opacity);
}
function blueprint() {
  for (let y=0; y<H; y+=20) {
    for (let x=0; x<W; x+=20) {
      const fade=.075+.52*Math.exp(-((x-cx)**2/(660**2)+(y-cy)**2/(330**2)));
      line([x,y],[x+20,y],y%80===0?.86:.6,grid,fade*(y%80===0?1:.56));
      line([x,y],[x,y+20],x%80===0?.86:.6,grid,fade*(x%80===0?1:.56));
      if(x%160===0 && y%160===80) cross(x,y,3.4,rail,fade*.87);
    }
  }
}
function orbits() {
  for (const [r,alpha] of [[95,.63],[155,.77],[218,.85],[295,.65],[390,.45]]) {
    ring(r,0,360,.85,rail,alpha);
  }
  for (const [r,period,span] of [[99,5,1.8],[159,3,1],[213,2.5,.7],[288,3,1.05],[395,4,.7]]) {
    for(let a=0;a<360;a+=period) ring(r,a,a+span,.85,rail,.58);
  }
  for (const [r,amount] of [[155,.7],[218,.78],[390,.48]]) {
    for(let a=0;a<360;a+=5) {
      const len=a%45===0?11:a%15===0?6.5:2.8;
      line(ellipsePoint(cx,cy,r,r,a),ellipsePoint(cx,cy,r+len,r+len,a),
        a%15===0?1:.7,a%45===0?steel:rail,amount);
    }
  }
  const arcs=[
    [218,193,241,2.3,teal,.9],[223,197,222,.85,mint,.73],
    [218,21,57,2.1,teal,.8],[155,268,320,2.3,amber,.95],
    [151,283,315,.8,gold,.8],[155,76,115,1.8,teal,.77],
    [295,322,354,1.6,teal,.57],[295,144,167,1.65,copper,.7],
    [95,108,151,1.6,amber,.76],[390,8,27,1.2,rail,.75],
  ];
  for(const a of arcs) ring(...a);
  for(const [radius,from,to,step] of [[225,194,235,1.35],[162,274,316,1.85]]) {
    for(let a=from;a<to;a+=step) ring(radius,a,a+step*.48,2.8,radius===225?teal:amber,.54);
  }
  // Survey axes break before the command torus.
  for(const a of [0,90,180,270]) {
    line(ellipsePoint(cx,cy,137,137,a),ellipsePoint(cx,cy,321,321,a),.75,rail,.46);
  }
}
function beacon(x,y,color,r=2.5) {
  halo(x,y,12,color,.14); halo(x,y,4.1,color,.42);
  disc(x,y,r+1.3,dark); disc(x,y,r,color); disc(x,y,r*.4,ivory);
}
function transfers() {
  const tracks=[
    [1161,254,433,122,-18,teal,.55],
    [1198,272,385,127,22,copper,.57],
  ];
  for (const [x,y,rx,ry,tilt,color,opacity] of tracks) {
    arc(x,y,rx,ry,0,360,tilt,.9,color,opacity);
  }
  arc(1161,254,433,122,156,191,-18,1.4,teal,.75);
  arc(1198,272,385,127,342,368,22,1.4,amber,.77);
  for(const [i,angle] of [[0,161],[0,326],[1,212],[1,5]]) {
    const [x,y,rx,ry,tilt]=tracks[i], p=ellipsePoint(x,y,rx,ry,angle,tilt);
    arc(...p,6.3,6.3,0,360,0,.8,i?copper:teal,.8);
    beacon(...p,i?amber:mint,2.1);
  }
}
// Station parts use a local axial frame: x runs outboard, y across the dock.
function moduleFrame(angle, x=cx, y=cy) {
  const c=Math.cos(angle*radians), s=Math.sin(angle*radians);
  const point=([u,v])=>[x+u*c-v*s,y+u*s+v*c];
  return {
    point,
    panel: (pts,fill,edge,w)=>polygon(pts.map(point),fill,edge,w),
    stroke: (pts,w,col,alpha)=>trace(pts.map(point),w,col,alpha),
    lamp: (u,v,r,col)=>disc(...point([u,v]),r,col),
  };
}
function chamfer(x1,y1,x2,y2,cut=2) {
  return [[x1+cut,y1],[x2-cut,y1],[x2,y1+cut],[x2,y2-cut],
    [x2-cut,y2],[x1+cut,y2],[x1,y2-cut],[x1,y1+cut]];
}
function solarWing(angle, warm) {
  const f=moduleFrame(angle);
  const edge=warm?rgb('a29273'):rgb('729d9f');
  const cells=warm?[rgb('49423a'),rgb('393735')]:[rgb('254447'),rgb('223840')];
  f.panel([[37,-3],[120,-3],[128,0],[120,3],[37,3]],slate,steel,.85);
  for (let u=46;u<120;u+=8) f.stroke([[u,-2.4],[u+4,2.4],[u+8,-2.4]],.7,steel);
  for(const side of [-1,1]) {
    for (const [start,end] of [[60,86],[90,119]]) {
      const y1=5*side, y2=21*side;
      f.panel([[start,y1],[end,y1],[end,y2],[start+2,y2],[start,y2-2*side]],cells[0],edge,1);
      f.panel([[start+2,y1+2*side],[end-2,y1+2*side],[end-2,y2-2*side],[start+2,y2-2*side]],cells[1]);
      for(let u=start+4;u<end-1;u+=4) f.stroke([[u,y1+1.4*side],[u,y2-1.4*side]],.65,edge,.8);
      f.stroke([[start+1,13*side],[end-1,13*side]],.72,edge);
      f.stroke([[start,y2],[end,y2]],1.15,warm?rgb('c4a366'):rgb('6dbab4'));
      f.stroke([[start+1,4*side],[start+1,1.5*side]],1.7,steel);
    }
  }
  f.lamp(125,0,1.2,warm?gold:mint);
}
function dockingArm(angle,longDock) {
  const f=moduleFrame(angle), end=longDock?117:105;
  f.panel(chamfer(30,-8,end,8,3),rgb('273844'),rail,1.2);
  for (const side of [-1,1]) {
    f.stroke([[40,side*7],[52,side*13],[82,side*13],[89,side*7]],1.7,rail);
    for(let u=54;u<79;u+=8) f.stroke([[u,side*12],[u+6,side*7]],.9,steel);
  }
  f.panel(chamfer(51,-9,82,9,3),rgb('546673'),steel,1);
  f.panel(chamfer(55,-5.5,77,5.5,2),rgb('394d5c'),rail,.8);
  for(let u=57;u<=75;u+=4.3) f.stroke([[u,-4],[u,4]],.85,rgb('92a3a6'));
  f.stroke([[54,-8],[76,-8]],1.4,rgb('b5c0c1'));
  f.panel(chamfer(84,-6,end-4,6,2),slate,steel,.85);
  for(let u=88;u<end-5;u+=5) f.stroke([[u,-5.5],[u,5.5]],1.4,dark);
  f.panel(chamfer(end-4,-10,end+2,10,1.5),rgb('5b6c72'),steel,.9);
  f.stroke([[end,-6],[end,6]],1.9,dark);
  f.lamp(end,-8,1.25,emerald);
  f.lamp(end,8,1.25,amber);
}
function shuttle(angle,x,y) {
  const f=moduleFrame(angle,x,y);
  f.panel([[-15,-3],[-7,-5],[-11,-13],[-6,-13],[6,-6],[12,-4],[18,0],[12,4],[6,6],[-6,13],[-11,13],[-7,5],[-15,3]],
    rgb('778b96'),rgb('cad0c9'),.9);
  for(const s of [-1,1]) {
    f.stroke([[-8,11*s],[0,5*s],[8,3*s]],1.4,slate);
    f.stroke([[-10,12*s],[-7,12*s]],1.4,amber);
    f.panel(chamfer(-16,s*2-1,-11,s*2+1,.5),dark,rail,.6);
  }
  f.panel([[-11,-2],[5,-3],[12,0],[5,3],[-11,2]],rgb('3b5361'));
  f.panel([[4,-2],[7,-2],[11,0],[7,2],[4,2]],rgb('102c37'),mint,.6);
  f.stroke([[-10,0],[-3,0]],1.4,ivory);
}
function octagon(r) {
  return Array.from({length:8},(_,i)=>ellipsePoint(cx,cy,r,r,i*45+22.5));
}
function hub() {
  polygon(octagon(53),dark,rail,1.2);
  const outer=octagon(49), inner=octagon(30);
  for(let i=0;i<8;i++) {
    const j=(i+1)%8;
    polygon([outer[i],outer[j],inner[j],inner[i]],
      [rgb('40515a'),rgb('667278'),rgb('384854'),rgb('768183')][i%4],steel,1);
    const f=moduleFrame(45+i*45);
    f.panel(chamfer(31,-12,43,12,2),rgb('253640'),rgb('819198'),.75);
    if(i%2===0) {
      f.panel(chamfer(33,-9,40,9,1),rgb('465b60'),rail,.7);
      for(let t=-6;t<=6;t+=3) f.stroke([[34,t],[39,t]],.82,rgb('a5b4b3'));
    } else {
      f.stroke([[39,-8],[39,8]],1.5,i===1||i===3?amber:teal);
      f.lamp(34,-5,1,steel); f.lamp(34,5,1,steel);
    }
  }
  polygon(octagon(28),rgb('0f1d29'),steel,1.1);
  polygon(octagon(21.5),rgb('465a63'),rgb('c2c8bf'),1);
  polygon(octagon(17.8),rgb('202d35'),rgb('a38b64'),1);
  for(let a=0;a<360;a+=45) {
    line(ellipsePoint(cx,cy,18,18,a),ellipsePoint(cx,cy,23,23,a),1.3,slate);
    disc(...ellipsePoint(cx,cy,25,25,a+22.5),.9,gold);
  }
  ring(13,0,360,1.1,copper); ring(10,190,325,1.6,gold);
  polygon(octagon(7),rgb('674c30'),amber,1.2);
  beacon(cx,cy,amber,3.6);
}
function station() {
  for(const a of [45,135,225,315]) solarWing(a,a===135||a===315);
  for(const a of [0,90,180,270]) dockingArm(a,a===90||a===270);
  shuttle(180,cx+122,cy); shuttle(90,cx,cy-135);
  hub();
  for(const [x,y,c] of [[cx-105,cy-8,emerald],[cx,cy+117,amber]]) {
    halo(x,y,5,c,.22);
  }
}
function instrumentation() {
  // Corner rails and broken rulers leave space around the outer orbit.
  const trim=rgb('526274');
  for(const [y,side] of [[26,1],[494,-1]]) {
    trace([[1421,y],[1559,y],[1574,y+15*side],[1574,y+43*side]],1,trim,.82);
    line([1542,y],[1558,y],1.65,teal,.85);
    for(let i=0;i<22;i++) {
      const x=1423+i*5;
      line([x,y+4*side],[x,y+(i%5===0?9:6.5)*side],.8,rail,.77);
    }
    cross(1558,y+19*side,3,steel,.75);
  }
  const y=465;
  trace([[1330,y+7],[1338,y],[1553,y]],.75,rail,.57);
  const samples=[];
  for(let x=1340;x<=1548;x+=1) {
    const t=x-1340;
    const amp=2+6*Math.exp(-((t-63)**2)/210)+3*Math.exp(-((t-134)**2)/330);
    samples.push([x,y-Math.sin(t*.17)*Math.cos(t*.04)*amp]);
  }
  trace(samples,1,teal,.76);
  for(let i=0;i<21;i++) {
    const x=1341+i*10;
    line([x,y+9],[x,y+(i%5===0?14:11)],.7,rail,.65);
  }
  disc(1549,y,1.6,mint);
}
let noiseState=0x416c7461;
function grain() {
  noiseState ^= noiseState << 13; noiseState ^= noiseState >>> 17; noiseState ^= noiseState << 5;
  return ((noiseState>>>0)/4294967296-.5)*1.6;
}
function scanlines() {
  const rowSize=1+4*W, raw=Buffer.alloc(rowSize*H);
  for(let y=0;y<H;y++) {
    let out=y*rowSize+1;
    for(let x=0;x<W;x++) {
      const a=3*((2*y)*stride+2*x), b=a+3*stride;
      const dither=grain();
      for(let k=0;k<3;k++) {
        const v=(surface[a+k]+surface[a+3+k]+surface[b+k]+surface[b+3+k])*.25;
        raw[out++]=Math.max(0,Math.min(255,Math.round(v+dither)));
      }
      raw[out++]=255;
    }
  }
  return raw;
}
function pngChunk(type,data) {
  const chunk=Buffer.alloc(12+data.length);
  chunk.writeUInt32BE(data.length); chunk.write(type,4,'ascii'); data.copy(chunk,8);
  let crc=0xffffffff;
  for(const b of chunk.subarray(4,-4)) {
    crc ^= b;
    for(let i=0;i<8;i++) crc=(crc>>>1)^((crc&1)?0xedb88320:0);
  }
  chunk.writeUInt32BE((crc^0xffffffff)>>>0,chunk.length-4);
  return chunk;
}
atmosphere();
blueprint();
orbits();
transfers();
station();
instrumentation();

const header=Buffer.alloc(13);
header.writeUInt32BE(W); header.writeUInt32BE(H,4);
header[8]=8; header[9]=6; // 8-bit RGBA
const png=Buffer.concat([
  Buffer.from([137,80,78,71,13,10,26,10]), pngChunk('IHDR',header),
  pngChunk('sRGB',Buffer.from([0])),pngChunk('IDAT',zlib.deflateSync(scanlines(),{level:9})),
  pngChunk('IEND',Buffer.alloc(0)),
]);
const root=path.resolve(import.meta.dirname,'..');
for(const directory of ['assets','public/assets']) {
  const dest=path.join(root,directory);
  fs.mkdirSync(dest,{recursive:true});
  fs.writeFileSync(path.join(dest,'hero-orbital-blueprint.png'),png);
}
console.log(`Generated ${W}×${H} RGBA orbital blueprint (${png.length} bytes per copy).`);
