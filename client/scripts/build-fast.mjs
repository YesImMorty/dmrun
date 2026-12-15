import { copyFile, readdir } from 'node:fs/promises';
import { dirname, join, relative, resolve } from 'node:path';
import { performance } from 'node:perf_hooks';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';

const scriptPath = fileURLToPath(import.meta.url);
const clientDir = resolve(dirname(scriptPath), '..');
const srcDir = resolve(clientDir, 'src');
const tsconfigPath = resolve(clientDir, 'tsconfig.json');

const BUNDLED_ENTRIES = new Set(['entry.ts', 'atlas-inflate.ts']);

async function collectTsFiles(dir) {
  const entries = await readdir(dir, { withFileTypes: true });
  const files = [];
  for (const entry of entries) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) {
      files.push(...await collectTsFiles(full));
    } else if (entry.isFile() && entry.name.endsWith('.ts') && !entry.name.endsWith('.d.ts')) {
      files.push(full);
    }
  }
  return files;
}

export async function buildFast(options = {}) {
  const started = performance.now();
  const outdir = options.outdir ? resolve(options.outdir) : resolve(clientDir, 'dist');
  const allTs = await collectTsFiles(srcDir);
  const bundled = [];
  const modules = [];

  for (const file of allTs) {
    const rel = relative(srcDir, file).replace(/\\/g, '/');
    if (BUNDLED_ENTRIES.has(rel)) bundled.push(file);
    else modules.push(file);
  }

  await Promise.all([
    build({
      entryPoints: modules,
      bundle: false,
      format: 'esm',
      target: 'es2022',
      outdir,
      outbase: srcDir,
      tsconfig: tsconfigPath,
      logLevel: 'warning',
    }),
    build({
      entryPoints: bundled,
      bundle: true,
      loader: { '.css': 'text' },
      format: 'esm',
      target: 'es2022',
      outdir,
      outbase: srcDir,
      tsconfig: tsconfigPath,
      logLevel: 'warning',
    }),
  ]);

  await copyFile(resolve(srcDir, 'brand/hero-station.webp'), resolve(outdir, 'hero-station.webp'));
  const ms = Math.round((performance.now() - started) * 10) / 10;
  return { ms, modules: modules.length, bundles: bundled.length, outdir };
}

if (process.argv[1] && resolve(process.argv[1]) === scriptPath) {
  const args = process.argv.slice(2);
  let json = false;
  let quiet = false;
  let outdir;
  for (const arg of args) {
    if (arg === '--json') json = true;
    else if (arg === '--quiet') quiet = true;
    else if (!arg.startsWith('-')) outdir = arg;
  }
  const result = await buildFast({ outdir });
  if (json) {
    console.log(JSON.stringify(result));
  } else if (!quiet) {
    console.log(`build:fast ${result.modules} modules + ${result.bundles} bundles in ${result.ms} ms`);
  }
}
