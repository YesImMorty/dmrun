import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';

const clientDir = dirname(fileURLToPath(import.meta.url));
const outdir = process.argv[2] ? resolve(process.argv[2]) : resolve(clientDir, 'dist');

await build({
  entryPoints: [
    resolve(clientDir, 'src/entry.ts'),
    resolve(clientDir, 'src/atlas-inflate.ts'),
  ],
  bundle: true,
  format: 'esm',
  target: 'es2022',
  outdir,
  tsconfig: resolve(clientDir, 'tsconfig.json'),
});
