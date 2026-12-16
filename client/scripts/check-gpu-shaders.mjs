import { build } from 'esbuild';
import { chromium } from 'playwright-core';
import { execFileSync } from 'node:child_process';

const bundle = await build({
  stdin: { resolveDir: process.cwd(), contents: `
    import {GLCompositor} from './src/gl-compositor.ts';
    import {WebGPUCompositor} from './src/wgpu-compositor.ts';
    import {GLPlaneGraph} from './src/gl-graph.ts';
    import {colorMatrix} from './src/color.ts';
    import {buildFogGrid} from './src/sight-shade.ts';
    import {UltraWorld} from './src/ultra-pipeline.ts';
    import {qualityPreset} from './src/graphics-quality.ts';
    import {PostPass, ultraEntry} from './src/gpu-types.ts';
    import {SPRITE_WGSL, COMPOSITE_WGSL, COMPUTE_WGSL} from './src/wgpu-shaders.ts';
    import {postModuleWGSL,CASCADE_WGSL} from './src/ultra-wgsl.ts';
    window.check = async () => {
      const report = [];
      const gl = new GLCompositor();
      gl.useComposite(1);
      gl.useComposite(2);
      for (const entry of Object.values(ultraEntry)) gl.makeUltraProgram(entry);
      const wg = await WebGPUCompositor.create();
      const device = wg.device;
      const errors = [];
      device.addEventListener('uncapturederror', e => errors.push(e.error.message));
      device.pushErrorScope('validation');
      for (const code of [SPRITE_WGSL, COMPOSITE_WGSL, COMPUTE_WGSL, CASCADE_WGSL, postModuleWGSL()]) {
        const {messages} = await device.createShaderModule({code}).getCompilationInfo();
        for (const m of messages) if (m.type === 'error') throw Error(m.lineNum + ' ' + m.message);
      }
      for (const gpu of [gl, wg]) {
        const near = (actual, expected, description) => {
          if (!Number.isFinite(actual) || Math.abs(actual - expected) > 1)
            throw Error(gpu.kind + ' ' + description + ' expected ' + expected + ', got ' + actual);
        };
        const solid = (width, height, value) => {
          const src = gpu.create(width, height);
          gpu.clear(src, [value, value, value, 1]);
          return src;
        };
        const black = solid(1, 1, 0), gray = solid(1, 1, 0.5), lamp = solid(96, 32, 1);
        const base = gpu.create(96, 32), result = gpu.create(96, 32);
        const fill = (image, x) => ({image, x, y:0, width:32, height:32, alpha:1, blend:0});
        gpu.sprites(base, [fill(gray,0), fill(black,32), fill(gray,64)], true);
        const bytes = await gpu.readAsync(base);
        near(bytes[0],128,'first texture');
        near(bytes[32*4],0,'second texture');
        near(bytes[64*4],128,'reused texture');
        const intermediate = gpu.create(1,1), restored = gpu.create(1,1);
        const hide = colorMatrix('#fff0'), show = [...hide.slice(0,19),1];
        for (const preserve of [false,true]) {
          gpu.color(intermediate,gray,hide,undefined,preserve);
          gpu.color(restored,intermediate,show);
          const value = await gpu.readAsync(restored);
          near(value[0],preserve ? 128 : 0,'transparent RGB preservation');
          near(value[3],255,'restored alpha');
        }
        const bias = n => [...colorMatrix('#fff').slice(0,16),n,n,n,0];
        gpu.color(intermediate,black,bias(-.2));
        gpu.color(restored,intermediate,bias(.2));
        near((await gpu.readAsync(restored))[0],51,'intermediate color clamp');
        const world = new UltraWorld(gpu);
        world.shade(result, base, lamp, qualityPreset('ultra'));
        const pixels = await gpu.readAsync(result);
        near(pixels[4*16],128,'neutral surfaces preserve midtones');
        near(pixels[4*48],0,'black stays black');
        const walls = gpu.create(3,1);
        gpu.upload(walls,new Uint8Array([0,0,0,255, 255,255,0,255, 0,0,0,255]));
        gpu.post(result, base, walls, PostPass.Lighting, 1, undefined, [96,32,0,0]);
        const edge = await gpu.readAsync(result);
        near(edge[4*31],128,'floor boundary');
        near(edge[4*32],0,'wall boundary');
        const mask = gpu.create(96,32);
        gpu.clear(mask,[0,0,0,0]);
        gpu.post(result,lamp,mask,PostPass.PackLight);
        const packed = await gpu.readAsync(result);
        near(packed[0],255,'pre-cutout lighting');
        near(packed[3],0,'independent coverage');
        gpu.post(result, lamp, mask, PostPass.Extract, 1);
        near((await gpu.readAsync(result))[0],0,'no bloom from neutral white');
        // Drive the production plane graph, including the inverse emissive mask,
        // multiply blend, packed lamp, smoothing, GI, bloom, tone map and SMAA.
        const render = async (preset, w, h, light, channel = -1, wall = false, split = false) => {
          const graph = new GLPlaneGraph(gpu, w, h, undefined, undefined, qualityPreset(preset));
          const owned = [];
          const rect = (rgb, x = 0, width = w) => {
            const image = gpu.create(1, 1);
            owned.push(image);
            gpu.clear(image, [...rgb, 1]);
            return {image, x, y:0, width, height:h, alpha:1, blend:0};
          };
          const sprites = (...sprites) => [{ type:'sprites', sprites }];
          const gray = v => [v,v,v];
          try {
            // Vertical one-tile barrier. Only the turf channel marks the wall.
            if (wall) {
              const grid = gpu.create(5,3);
              owned.push(grid);
              gpu.upload(grid, buildFogGrid({rx:2, ry:1, sightOpaque:'2480', sightTurfOpaque:'0000', sightSolidOpaque:'2480'}));
              graph.walls = {grid, transform:[w,h,0,0], version:'wall'};
            }
            const consoleSprites = channel < 0 ? [] : [rect(gray(0).map((_,i) => Number(i === channel)),0,32)];
            const output = graph.render([
              {id:0, world:true, operations:sprites(rect(gray(.75)), ...consoleSprites)},
              {id:1, target:'*RENDER_PLANE_EMISSIVE', operations:channel < 0 ? [] : sprites(rect(gray(1),0,32))},
              {id:2, lighting:true, blend:4, operations:sprites(rect(gray(light)), ...(split ? [rect(gray(1),0,64)] : [])),
               filters:[{type:'mask', source:1, inverse:true}]},
            ]);
            const rgba = await gpu.readAsync(output);
            if (rgba.length !== w*h*4) throw Error('Incomplete readback');
            if (gpu === gl && (gl.gl.isContextLost() || gl.gl.getError())) throw Error('WebGL error: '+preset);
            return rgba;
          } finally {
            graph.dispose();
            for (const image of owned) gpu.destroy(image);
          }
        };
        const uniform = (rgba, expected, tolerance, label) => {
          for (let i = 0; i < rgba.length; i++) {
            if (i%4 === 3 ? rgba[i] !== 255 : Math.abs(rgba[i] - expected) > tolerance)
              throw Error(gpu.kind+' '+label+' byte '+i+' expected '+expected+', got '+rgba[i]);
          }
        };
        const pixel = (rgba, x) => [...rgba.slice((48*160+x)*4,(48*160+x)*4+3)];
        const sizes = [[67,35],[320,240],[800,600]];
        for (const preset of ['performance','original','high','ultra']) {
          uniform(await render(preset,160,96,0),0,4,preset+' shadow');
          for (const [w,h] of sizes) {
            uniform(await render(preset,w,h,.5),96,2,preset+' '+w+'x'+h+' neutral');
          }
          const blocked = await render(preset,160,96,0,-1,true,true);
          near(pixel(blocked,16)[0],191,preset+' illuminated side of wall');
          for (let i=0; i<blocked.length; i+=4) {
            if ((i/4)%160 >= 64 && Math.max(blocked[i],blocked[i+1],blocked[i+2]) > 4)
              throw Error(gpu.kind+' '+preset+' light leaked past wall at '+(i/4)%160);
          }
          const colors = [];
          for (const channel of [0,1]) {
            const open = await render(preset,160,96,.4,channel);
            const closed = await render(preset,160,96,.4,channel,true);
            const lit = pixel(open,16), bounce = pixel(open,48);
            if (lit[channel] < 215 || lit[1-channel] > 4 || lit[2] > 4)
              throw Error(gpu.kind+' '+preset+' emissive cutout '+lit);
            // The neighbor has nonzero dark albedo. GI cannot lift absolute black.
            if (preset === 'ultra' && bounce[channel] < Math.max(bounce[1-channel],bounce[2])+2)
              throw Error(gpu.kind+' '+preset+' missing colored bounce '+bounce);
            const far = pixel(open,68);
            if (preset === 'ultra' && far[channel] <= far[2]+1)
              throw Error(gpu.kind+' missing open-room control behind wall '+far);
            if (preset !== 'ultra') near(bounce[channel],76,preset+' GI disabled');
            if (Math.max(...bounce) > 78 || Math.abs(bounce[1-channel]-bounce[2]) > 1)
              throw Error(gpu.kind+' non-conserving tint '+bounce);
            for (let y=0;y<96;y++) for (let x=64;x<160;x++) {
              const i=(160*y+x)*4;
              if (Math.max(closed[i],closed[i+1],closed[i+2])-Math.min(closed[i],closed[i+1],closed[i+2]) > 1 ||
                  Math.max(closed[i],closed[i+1],closed[i+2]) > 78)
                throw Error(gpu.kind+' '+preset+' GI leak at '+x+','+y);
            }
            colors.push(bounce.join('/'));
          }
          report.push(gpu.kind+' '+preset+' shadow, neutral x3, wall, red/green neighbors '+colors.join(' '));
        }
        // Dispatch the compute filters at every size, including partial workgroups.
        if (gpu === wg) wg.enableLocalLighting();
        for (const [w,h] of sizes) {
          const input = solid(w,h,.5), target = gpu.create(w,h);
          const first = gpu.create(w,h), second = gpu.create(w,h);
          gpu.blur(target, first, input, .5);
          gpu.bloom(target, input, first, second, [0,0,0], 4, 1, .1);
          gpu.shadow(target, first, input, 4, 0, -2, [0,0,0,.5], 0, second);
          if (gpu === wg) {
            const shadow = { type:'shadow', x:0, y:-2, blur:4, color:[0,0,0,.5] };
            if (!wg.localFilter(target, input, shadow, 'shadow-'+w)) throw Error('No local shadow path');
          }
          const partial = await gpu.readAsync(target);
          near(partial.at(-1),255,w+'x'+h+' last texel');
          for (const surface of [input, target, first, second]) gpu.destroy(surface);
        }
        const flat = solid(160,160,.6), grid = gpu.create(5,5), shadow = gpu.create(160,160);
        const raw = solid(160,160,1), protectedLamp = gpu.create(160,160,true);
        const check = new UltraWorld(gpu);
        const trace = async (dir,cone,bulb,closed,protect=false,pos=[28,80]) => {
          gpu.upload(grid,buildFogGrid({rx:2,ry:2,sightOpaque:'0001000',sightTurfOpaque:'0000000',
            sightSolidOpaque:closed?'0001000':'0000000'}));
          check.beginFrame();
          check.walls = {grid,transform:[160,160,0,0],version:String(closed)};
          check.lighting = {origin:[0,0], transform:[160,160,0,0],lights:[[pos[0],pos[1],220,bulb,255,255,255,dir,cone]]};
          check.packedLight = protect;
          if (protect) gpu.post(protectedLamp,raw,raw,PostPass.PackLight);
          check.shade(shadow,flat,protect?protectedLamp:raw,{...qualityPreset('ultra'),volumetric:false});
          const data = await gpu.readAsync(shadow);
          if (data.some((v,i)=>i%4!==3 && v>154)) throw Error(gpu.kind+' direct washout');
          return (x,y)=>data[4*(x+y*160)];
        };
        const clear = await trace(0,180,8,false);
        const behindWall = await trace(0,180,12,true);
        const apcInWall = await trace(0,180,8,true,false,[80,80]);
        const away = await trace(180,25,8,true);
        const protectedAO = await trace(0,180,8,true,true);
        // Blocked lights, wall-embedded APCs, and directional cones must never carve black circles into lit rooms.
        if (clear(132,80)<151 || behindWall(132,80)<145 || apcInWall(48,80)<145 || away(132,80)<145)
          throw Error(gpu.kind+' black-circle regression '+[clear(132,80),behindWall(132,80),apcInWall(48,80),away(132,80)]);
        near(protectedAO(100,80),153,'emissive AO');
        report.push(gpu.kind+' open/behindWall/apcInWall/away '+[clear(132,80),behindWall(132,80),apcInWall(48,80),away(132,80)]+' protected '+protectedAO(100,80)+' black '+pixels[4*48]);
        // Isolate scattering from the already-tested direct shadow and bounce.
        const controls = new UltraWorld(gpu);
        const sampleAir = async (closed,enabled,base=flat,seconds=0,air=check) => {
          gpu.upload(grid,buildFogGrid({rx:2,ry:2,sightOpaque:'0001000',sightTurfOpaque:'0000000',
            sightSolidOpaque:closed?'0001000':'0000000'}));
          air.beginFrame(seconds);
          air.walls = {grid,transform:[160,160,0,0],version:String(closed)};
          air.lighting = {origin:[0,0],transform:[160,160,0,0],lights:[[28,80,220,8,255,120,0,0,25]]};
          air.packedLight = false;
          const quality = {...qualityPreset('ultra'),volumetric:enabled};
          const image = air.cachedShade(base,raw,quality,base===flat?'floor':'black',()=>shadow);
          return gpu.readAsync(image);
        };
        const dark = solid(160,160,0);
        const baseline = await sampleAir(false,false,flat,0,controls);
        const openAir = await sampleAir(false,true);
        const drift = await sampleAir(false,true,flat,1);
        const disabled = await sampleAir(false,false);
        const shut = await sampleAir(true,true);
        const shutBase = await sampleAir(true,false,flat,0,controls);
        const blackAir = await sampleAir(false,true,dark);
        const ahead = 4*(132+160*80);
        if (openAir[ahead] < baseline[ahead]+5 || openAir[ahead+1] <= baseline[ahead+1] ||
            openAir[ahead+2] !== baseline[ahead+2]) throw Error(gpu.kind+' missing colored scattering');
        if (!drift.some((v,i)=>v!==openAir[i])) throw Error(gpu.kind+' cached dust is static');
        const leak = shut.findIndex((v,i)=>((i>>2)%160)>=96 && v!==shutBase[i]);
        if (leak >= 0) throw Error(gpu.kind+' beam leaked beyond door '+[leak,shut[leak],shutBase[leak]]);
        if (disabled.some((v,i)=>v!==baseline[i])) throw Error(gpu.kind+' disabled beam changed baseline');
        uniform(blackAir,0,4,'beam over pure black');
        report.push(gpu.kind+' beam red '+baseline[ahead]+' -> '+openAir[ahead]+', dust drift, closed delta 0, black '+blackAir[ahead]+', disabled delta 0');
        controls.dispose();
        gpu.destroy(dark);
        check.dispose();
        for (const surface of [flat,grid,shadow,raw,protectedLamp]) gpu.destroy(surface);
        world.dispose();
        gpu.present(base);
        if (gpu === wg) await device.queue.onSubmittedWorkDone();
        if (gpu === gl && gl.gl.getError()) throw Error('WebGL error');
      }
      const error = await device.popErrorScope();
      if (error || wg.deviceLost || errors.length) throw Error(error?.message || wg.lossReason || errors.join(', '));
      return report;
    };
  ` }, bundle: true, write: false,
});
const browser = await chromium.launch({
  executablePath: process.env.CHROME_PATH || execFileSync('which', ['chromium'], { encoding: 'utf8' }).trim(),
  args: ['--enable-unsafe-swiftshader', '--enable-unsafe-webgpu', '--use-angle=swiftshader','--enable-features=Vulkan','--use-vulkan=swiftshader','--disable-vulkan-surface'],
});
try {
  const page = await browser.newPage();
  page.on('console', m => { if (m.type() === 'warning' && !m.text().includes('stall due to ReadPixels')) console.warn(m.text()); });
  await page.route('http://localhost/**', route => route.fulfill({ contentType: 'text/html', body: '<html></html>' }));
  await page.goto('http://localhost/');
  await page.addScriptTag({content: bundle.outputFiles[0].text});
  for (const line of await page.evaluate(() => window.check())) console.log(line);
  console.log('WebGL2 and WebGPU shader compilation passed');
} finally {
  await browser.close();
}
