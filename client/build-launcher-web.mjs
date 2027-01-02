import { existsSync } from 'node:fs';
import { copyFile, mkdir, readFile, stat, writeFile } from 'node:fs/promises';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';

const clientDir = dirname(fileURLToPath(import.meta.url));
const defaultOutdir = resolve(clientDir, 'dist/launcher-web');
const cliArgs = process.argv.slice(2);
let outArg;
for (let i = 0; i < cliArgs.length; i++) {
  if (cliArgs[i] === '--out' && cliArgs[i + 1]) {
    outArg = cliArgs[++i];
  } else if (cliArgs[i].startsWith('--out=')) {
    outArg = cliArgs[i].slice('--out='.length);
  } else if (!cliArgs[i].startsWith('-') && !outArg) {
    outArg = cliArgs[i];
  }
}
const outdir = outArg ? resolve(outArg) : defaultOutdir;
const brandOut = resolve(outdir, 'brand');
const distOut = resolve(outdir, 'dist');

await Promise.all([
  mkdir(brandOut, { recursive: true }),
  mkdir(distOut, { recursive: true }),
]);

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
for (const [srcRel, dstRel] of [
  ['brand/favicon.ico', 'favicon.ico'],
  ['brand/apple-touch-icon.png', 'apple-touch-icon.png'],
  ['brand/dmrun-icon-48.png', 'brand/dmrun-icon-48.png'],
  ['brand/dmrun-icon-192.png', 'brand/dmrun-icon-192.png'],
  ['brand/dmrun-mark.png', 'brand/dmrun-mark.png'],
  ['brand/og-cover.png', 'brand/og-cover.png'],
]) {
  const src = resolve(clientDir, srcRel);
  if (existsSync(src)) {
    iconTasks.push(copyFile(src, resolve(outdir, dstRel)));
  }
}
const heroWebpSrc = resolve(clientDir, 'src/brand/hero-station.webp');
if (existsSync(heroWebpSrc)) {
  iconTasks.push(copyFile(heroWebpSrc, resolve(brandOut, 'hero-station.webp')));
}
const webManifest = JSON.stringify(
  {
    name: 'DMRun — Space Station 13 & DreamMaker Client',
    short_name: 'DMRun',
    description: 'Modern cross-platform engine, web client, and live server directory for Space Station 13 & DreamMaker worlds.',
    start_url: '/',
    display: 'standalone',
    background_color: '#181818',
    theme_color: '#181818',
    icons: [
      { src: '/brand/dmrun-icon-48.png', sizes: '48x48', type: 'image/png' },
      { src: '/brand/dmrun-icon-192.png', sizes: '192x192', type: 'image/png', purpose: 'any' },
      { src: '/brand/dmrun-mark.png', sizes: '512x512', type: 'image/png', purpose: 'any' },
    ],
  },
  null,
  2,
);
iconTasks.push(writeFile(resolve(outdir, 'site.webmanifest'), `${webManifest}\n`, 'utf8'));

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
  // Ship the same GPU renderer in a disposable read-only game frame.
  build({
    entryPoints: ['entry.ts', 'atlas-inflate.ts'].map(n => resolve(clientDir, 'src', n)),
    outdir: distOut,
    bundle: true,
    format: 'esm',
    loader: { '.css': 'text' },
    target: 'es2022',
    minify: true,
  }),
  copyFile(resolve(clientDir, 'src/launcher-web.html'), resolve(outdir, 'index.html')),
  copyFile(resolve(clientDir, 'index.html'), resolve(outdir, 'replay.html')),
  copyFile(heroWebpSrc, resolve(distOut, 'hero-station.webp')),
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
