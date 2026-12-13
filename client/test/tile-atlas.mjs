import assert from 'node:assert/strict';
import test from 'node:test';
import { deflateRawSync, constants } from 'node:zlib';
import { TileAtlas } from '../dist/tile-atlas.js';
import { readAtlasBatch, TILE_BATCH_TYPE, TILE_SINGLE } from '../dist/atlas-batch.js';

function index() {
  const word = n => { const v = Buffer.alloc(4); v.writeUInt32BE(n); return v; };
  const chunk = (tag, bytes) => {
    const data = Buffer.concat([Buffer.from(tag), bytes]);
    let crc = 0xffffffff;
    for (const byte of data) {
      crc ^= byte;
      for (let i = 0; i < 8; i++) crc = (crc >>> 1) ^ ((crc & 1) ? 0xedb88320 : 0);
    }
    return Buffer.concat([word(bytes.length), data, word((~crc) >>> 0)]);
  };
  const w = 64, h = 32, stride = w*4+1;
  const scanlines = Buffer.alloc(stride * h);
  for (let y=0;y<h;y++) for(let x=0;x<w;x++) {
    const i=y*stride+1+x*4;
    scanlines.set([x, y, 255-x, (x+y)%4 ? 255 : 0], i);
  }
  const segments=[];
  for(let y=0;y<h;y+=16) {
    const compressed=deflateRawSync(scanlines.subarray(y*stride,(y+16)*stride), {finishFlush:constants.Z_SYNC_FLUSH});
    const first=y===0?Buffer.from([120,156]):Buffer.alloc(0);
    const last=y===16?Buffer.from([3,0,0,0,0,0]):Buffer.alloc(0);
    segments.push(chunk('IDAT',Buffer.concat([first,compressed,last])));
  }
  return new Uint8Array(Buffer.concat([Buffer.from('44504e311000000089504e470d0a1a0a','hex'),
    chunk('IHDR',Buffer.concat([word(w),word(h),Buffer.from([8,6,0,0,0])])),...segments,chunk('IEND',Buffer.alloc(0))]));
}

test('a GPU crop reads the two intersected native PNG bands with straight RGBA before the Canvas upload', t => {
  const imageData=globalThis.ImageData, document=globalThis.document;
  let painted;
  globalThis.ImageData=class {constructor(w,h){this.data=new Uint8ClampedArray(w*h*4);}};
  globalThis.document={createElement:()=>({getContext:()=>({putImageData(image){painted=image.data;}})})};
  t.after(()=>{globalThis.ImageData=imageData;globalThis.document=document;});
  const atlas=TileAtlas.parse(index());
  const canvas=atlas.canvas(7,9,39,21);
  assert.deepEqual([canvas.width,canvas.height],[39,21]);
  for(let y=0;y<21;y++) for(let x=0;x<39;x++) {
    const i=(y*39+x)*4;
    assert.deepEqual([...painted.subarray(i,i+4)],[x+7,y+9,248-x,(x+y+16)%4?255:0]);
  }
});

test('a malformed band index cannot publish as a usable image', () => {
  const wrong=index();
  wrong[4]=0;
  assert.throws(()=>TileAtlas.parse(wrong),/Unsupported/);
  assert.throws(()=>TileAtlas.parse(index().subarray(0,50)),/Short/);
  const damaged = index();
  damaged[55] ^= 127;
  assert.throws(()=>TileAtlas.parse(damaged),/CRC/);
});

test('a negotiated batch preserves original PNG slots and defers the individual request until the tail', async () => {
  const arrived = [];
  const member = (bytes) => {
    const header = Buffer.alloc(4); header.writeUInt32LE(bytes.length);
    return Buffer.concat([header, Buffer.from(bytes)]);
  };
  let sink;
  const response = new Response(new ReadableStream({start(c) { sink = c; }}), { headers: {'Content-Type': TILE_BATCH_TYPE} });
  const reading = readAtlasBatch(response, 3, (i, item) => arrived.push([i, item]));
  sink.enqueue(Buffer.concat([member(index()), member(Buffer.from('SING'))]));
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(arrived.map(row=>row[0]), [0]);
  assert.ok(arrived[0][1] instanceof TileAtlas);
  sink.enqueue(member([137, 80, 78, 71]));
  sink.close();
  await reading;
  assert.deepEqual(arrived.map(row=>row[0]), [0, 2, 1]);
  assert.ok(arrived[1][1] instanceof Blob);
  assert.equal(arrived[2][1], TILE_SINGLE);
});
