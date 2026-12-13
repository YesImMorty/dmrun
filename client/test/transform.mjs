import assert from 'node:assert/strict';
import { compose, inversePoint } from '../dist/transform.js';

const rotate = [0, 1, 0, -1, 0, 0];
const translate = [1, 0, 3, 0, 1, 4];
assert.deepEqual(compose(rotate, translate), [0, 1, 3, -1, 0, 4]);
assert.deepEqual(inversePoint(compose(rotate, translate), 5, 3), [1, 2]);
assert.equal(inversePoint([0, 0, 0, 0, 0, 0], 1, 2), null);

// The same authored north-facing tracer passes through the Canvas CTM and the
// vertex packer used by both WebGL2 and WebGPU. Check a non-square display, too.
const { withTransform } = await import('../dist/transform.js');
const { packSpriteVertices, scaleGPUSprite, SPRITE_FLOATS, SPRITE_STRIDE } = await import('../dist/gpu-types.js');
for (const theta of [0,45,90,180,270]) {
  const sin = Math.sin(theta*Math.PI/180), cos = Math.cos(theta*Math.PI/180);
  const tr = [2*cos,3*sin,4,-2*sin,3*cos,-7]; // Scale, then Turn, then Translate.
  const sprite = { x:64,y:32,width:16,height:32,alpha:1,transform:tr };
  const sx = 1094/672, sy = 781/480;
  const vertices = new Float32Array(SPRITE_FLOATS);
  packSpriteVertices(vertices,0,scaleGPUSprite(sprite,sx,sy),0,2/1094,2/781);
  const close = (a,b) => assert.ok(Math.abs(a-b)<0.0001,`${a} vs ${b}, angle ${theta}`);
  let pivot, ctm, origin;
  withTransform({save(){}, restore(){}, translate(x,y){pivot=[x,y];}, transform(...v){ctm=v;}},
    tr,64,480-32-32,16,32,(x,y)=>{origin=[x,y];});
  for (const [vertex,dx,dy] of [[0,-8,-16],[1,8,-16],[2,-8,16],[5,8,16]]) {
    const x = 72+4+2*cos*dx+3*sin*dy, y = 48-7-2*sin*dx+3*cos*dy;
    close((vertices[vertex*SPRITE_STRIDE]+1)*336,x);
    close((vertices[vertex*SPRITE_STRIDE+1]+1)*240,y);
    const [a,b,c,d,e,f]=ctm;
    const lx=origin[0]+8+dx, ly=origin[1]+16-dy;
    close(pivot[0]+a*lx+c*ly+e,x);
    close(480-(pivot[1]+b*lx+d*ly+f),y);
  }
}
console.log('PASS sprite transforms');
