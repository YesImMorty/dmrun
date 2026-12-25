import { existsSync } from 'node:fs';
import { copyFile, mkdir, readFile, stat, writeFile } from 'node:fs/promises';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';

const clientDir = dirname(fileURLToPath(import.meta.url));
const outdir = process.argv[2] ? resolve(process.argv[2]) : resolve(clientDir, 'dist/native-shell');

await mkdir(outdir, { recursive: true });

const cssParts = await Promise.all([
  readFile(resolve(clientDir, 'src/theme-tokens.css'), 'utf8'),
  readFile(resolve(clientDir, 'src/launcher-app.css'), 'utf8'),
  readFile(resolve(clientDir, 'src/settings-overlay.css'), 'utf8'),
  readFile(resolve(clientDir, 'src/inspector.css'), 'utf8'),
  readFile(resolve(clientDir, 'src/native-shell.css'), 'utf8'),
  readFile(resolve(clientDir, 'src/custom-select.css'), 'utf8'),
  readFile(resolve(clientDir, 'src/flat-theme.css'), 'utf8'),
]);

const assetTasks = [];
const heroWebpSrc = resolve(clientDir, 'src/brand/hero-station.webp');
if (existsSync(heroWebpSrc)) {
  assetTasks.push(copyFile(heroWebpSrc, resolve(outdir, 'hero-station.webp')));
}

await Promise.all([
  build({
    entryPoints: [resolve(clientDir, 'src/native-shell.ts')],
    outfile: resolve(outdir, 'app.js'),
    bundle: true,
    format: 'esm',
    target: 'es2022',
    minify: true,
    legalComments: 'none',
    tsconfig: resolve(clientDir, 'tsconfig.json'),
  }),
  copyFile(resolve(clientDir, 'src/native-shell.html'), resolve(outdir, 'index.html')),
  writeFile(resolve(outdir, 'style.css'), cssParts.join('\n\n'), 'utf8'),
  ...assetTasks,
]);

const [htmlStat, jsStat, cssStat] = await Promise.all([
  stat(resolve(outdir, 'index.html')),
  stat(resolve(outdir, 'app.js')),
  stat(resolve(outdir, 'style.css')),
]);

const kb = (bytes) => `${(bytes / 1024).toFixed(1)} KiB`;
console.log(
  `build:native-shell -> ${outdir} (index.html ${kb(htmlStat.size)}, app.js ${kb(jsStat.size)}, style.css ${kb(cssStat.size)})`,
);
