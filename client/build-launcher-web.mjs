import { existsSync } from 'node:fs';
import { copyFile, mkdir, readFile, stat, writeFile } from 'node:fs/promises';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';

const clientDir = dirname(fileURLToPath(import.meta.url));
const defaultOutdir = resolve(clientDir, 'dist/launcher-web');
const outdir = process.argv[2] ? resolve(process.argv[2]) : defaultOutdir;
const brandOut = resolve(outdir, 'brand');

await mkdir(brandOut, { recursive: true });

const cssParts = await Promise.all([
  readFile(resolve(clientDir, 'src/theme-tokens.css'), 'utf8'),
  readFile(resolve(clientDir, 'src/launcher-app.css'), 'utf8'),
  readFile(resolve(clientDir, 'src/settings-overlay.css'), 'utf8'),
  readFile(resolve(clientDir, 'src/custom-select.css'), 'utf8'),
  readFile(resolve(clientDir, 'src/flat-theme.css'), 'utf8'),
]);

const baseCss = `
* { box-sizing: border-box; scrollbar-width: thin; scrollbar-color: var(--line-2) transparent; }
*::-webkit-scrollbar { width: 7px; height: 7px; }
*::-webkit-scrollbar-thumb { background: var(--line-2); border-radius: 999px; }
html, body { height: 100%; margin: 0; overflow: hidden; background: var(--bg); color: var(--fg); font: 14px/1.5 var(--font); -webkit-font-smoothing: antialiased; }
button, input, select, textarea { font: inherit; color: inherit; }
:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
[hidden] { display: none !important; }
.muted { color: var(--muted); }
`;

const iconOut = resolve(brandOut, 'dmrun-icon.png');
const defaultIcon = resolve(defaultOutdir, 'brand/dmrun-icon.png');
const iconTasks = [];
if (outdir !== defaultOutdir) {
  const srcIcon = existsSync(defaultIcon) ? defaultIcon : resolve(clientDir, 'brand/dmrun-icon.png');
  iconTasks.push(copyFile(srcIcon, iconOut));
} else if (!existsSync(iconOut)) {
  iconTasks.push(copyFile(resolve(clientDir, 'brand/dmrun-icon.png'), iconOut));
}
const svgSrc = resolve(clientDir, 'src/brand/dmrun-icon.svg');
if (existsSync(svgSrc)) {
  iconTasks.push(copyFile(svgSrc, resolve(brandOut, 'dmrun-icon.svg')));
}
const heroWebpSrc = resolve(clientDir, 'src/brand/hero-station.webp');
if (existsSync(heroWebpSrc)) {
  iconTasks.push(copyFile(heroWebpSrc, resolve(brandOut, 'hero-station.webp')));
}

await Promise.all([
  build({
    entryPoints: [resolve(clientDir, 'src/launcher-app.ts')],
    outfile: resolve(outdir, 'app.js'),
    bundle: true,
    format: 'esm',
    target: 'es2022',
    minify: true,
    legalComments: 'none',
    tsconfig: resolve(clientDir, 'tsconfig.json'),
  }),
  copyFile(resolve(clientDir, 'src/launcher-web.html'), resolve(outdir, 'index.html')),
  writeFile(resolve(outdir, 'style.css'), [cssParts[0], baseCss, cssParts[1], cssParts[2], cssParts[3], cssParts[4]].join('\n\n'), 'utf8'),
  ...iconTasks,
]);

const [htmlStat, jsStat, cssStat] = await Promise.all([
  stat(resolve(outdir, 'index.html')),
  stat(resolve(outdir, 'app.js')),
  stat(resolve(outdir, 'style.css')),
]);

const kb = (bytes) => `${(bytes / 1024).toFixed(1)} KiB`;
console.log(
  `build:launcher-web -> ${outdir} (index.html ${kb(htmlStat.size)}, app.js ${kb(jsStat.size)}, style.css ${kb(cssStat.size)})`,
);

// Ship the same GPU renderer in a disposable read-only game frame.
await writeFile(resolve(outdir,'replay.html'),await readFile(resolve(clientDir,'index.html')));
await build({
  entryPoints:['entry.ts','atlas-inflate.ts'].map(n=>resolve(clientDir,'src',n)),
  outdir:resolve(outdir,'dist'),bundle:true,format:'esm',loader:{'.css':'text'},target:'es2022',minify:true,
});
await copyFile(heroWebpSrc,resolve(outdir,'dist/hero-station.webp'));
