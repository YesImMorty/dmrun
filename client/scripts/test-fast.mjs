import { execFile as execFileCb, spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { readdir, readFile } from 'node:fs/promises';
import { availableParallelism } from 'node:os';
import { dirname, join, relative, resolve } from 'node:path';
import { performance } from 'node:perf_hooks';
import { run as runNodeTests } from 'node:test';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { buildFast } from './build-fast.mjs';

const execFile = promisify(execFileCb);

const scriptPath = fileURLToPath(import.meta.url);
export const clientDir = resolve(dirname(scriptPath), '..');
export const repoDir = resolve(clientDir, '..');
const srcDir = resolve(clientDir, 'src');
const distDir = resolve(clientDir, 'dist');
const testDir = resolve(clientDir, 'test');
const scriptsDir = resolve(clientDir, 'scripts');
const bridgeEntryTest = resolve(repoDir, 'tests/native/bridge-entry.mjs');

// Longest-running suites scheduled first (LPT) so worker pools stay balanced.
const HEAVY_SUITE_PRIORITY = new Map([
  ['client/test/gpu-graph.mjs', 0],
  ['client/test/movement-telemetry.mjs', 1],
  ['client/test/sprites-assets.mjs', 2],
  ['client/test/maptext.mjs', 3],
  ['client/test/player-shell.mjs', 4],
  ['client/test/sanitize.mjs', 5],
  ['client/test/main-integration.mjs', 6],
  ['client/test/auth.mjs', 7],
  ['client/test/game-feel.mjs', 8],
  ['client/test/render-cache.mjs', 9],
]);

const roundMs = ms => Math.round(ms * 10) / 10;
const toRepoRel = absPath => relative(repoDir, absPath).replace(/\\/g, '/');

async function walkFiles(dir, predicate) {
  if (!existsSync(dir)) return [];
  const entries = await readdir(dir, { withFileTypes: true });
  const out = [];
  for (const entry of entries) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) {
      out.push(...await walkFiles(full, predicate));
    } else if (entry.isFile() && predicate(entry.name, full)) {
      out.push(full);
    }
  }
  return out;
}

export function classifyClientTestSource(source) {
  if (/^\s*import\s+[^;]*from\s+['"]playwright/m.test(source)) return false;
  const usesNodeTest = /^\s*import\s+[^;]*from\s+['"]node:test['"]/m.test(source);
  if (usesNodeTest) return true;
  if (/\bprocess\.argv\b|\bWS_PORT\b/.test(source)) return false;
  if (/\b(chromium|firefox|msedge|CHROME|FIREFOX)\b/.test(source)) return false;
  const usesNodeAssert = /^\s*import\s+[^;]*from\s+['"]node:assert/m.test(source);
  const importsDist = source.includes('../dist/');
  const exportsBindings = /^\s*export\s+/m.test(source);
  return usesNodeAssert && importsDist && !exportsBindings;
}

export async function discoverUnitTests() {
  const candidates = (await walkFiles(testDir, name => name.endsWith('.mjs'))).sort();
  const sources = await Promise.all(candidates.map(file => readFile(file, 'utf8')));
  const suites = [];
  for (let i = 0; i < candidates.length; i++) {
    if (classifyClientTestSource(sources[i])) suites.push(candidates[i]);
  }
  if (existsSync(bridgeEntryTest)) suites.push(bridgeEntryTest);
  return suites;
}

function isTypeOnlyNamedClause(clause) {
  const match = /^\s*\{([\s\S]*)\}\s*$/.exec(clause);
  if (!match) return false;
  const items = match[1].split(',').map(s => s.trim()).filter(Boolean);
  return items.length > 0 && items.every(item => /^type\s+/.test(item));
}

export function extractSpecifiers(source) {
  const specs = new Set();
  // Runtime ES imports (skip erased `import type` and all-type `{ type X }` clauses).
  const importRe = /(?:^|[\s;{}()])import\s+(?!type\b)(?:([^;'"]+)\s+from\s+)?['"]([^'"]+)['"]/g;
  for (let m; (m = importRe.exec(source)) !== null;) {
    if (m[1] && isTypeOnlyNamedClause(m[1])) continue;
    const clean = m[2].split(/[?#]/)[0].trim();
    if (clean.startsWith('./') || clean.startsWith('../')) specs.add(clean);
  }
  const exportRe = /(?:^|[\s;{}()])export\s+(?!type\b)(\*(?:\s+as\s+\w+)?|\{[^}]*\})\s+from\s+['"]([^'"]+)['"]/g;
  for (let m; (m = exportRe.exec(source)) !== null;) {
    if (isTypeOnlyNamedClause(m[1])) continue;
    const clean = m[2].split(/[?#]/)[0].trim();
    if (clean.startsWith('./') || clean.startsWith('../')) specs.add(clean);
  }
  const dynamicRe = /\bimport\s*\(\s*['"`]([^'"`${}]+)/g;
  for (let m; (m = dynamicRe.exec(source)) !== null;) {
    const clean = m[1].split(/[?#]/)[0].trim();
    if (clean.startsWith('./') || clean.startsWith('../')) specs.add(clean);
  }
  const urlRe = /\bnew\s+URL\s*\(\s*['"`](\.[^'"`${}]+)['"`]\s*,\s*import\.meta\.url\s*\)/g;
  for (let m; (m = urlRe.exec(source)) !== null;) {
    const clean = m[1].split(/[?#]/)[0].trim();
    if (clean.startsWith('./') || clean.startsWith('../')) specs.add(clean);
  }
  return [...specs];
}

function resolveDependencyTarget(fromFile, spec) {
  const resolved = resolve(dirname(fromFile), spec);
  // Map built client/dist/*.js imports back to client/src/*.ts source modules.
  const relDist = relative(distDir, resolved);
  if (!relDist.startsWith('..') && !relDist.startsWith('/')) {
    const tsPath = resolve(srcDir, relDist.replace(/\.js$/, '.ts'));
    if (existsSync(tsPath)) return tsPath;
  }
  // Map TS ESM .js imports inside client/src/ to their .ts source files.
  const relSrc = relative(srcDir, resolved);
  if (!relSrc.startsWith('..') && !relSrc.startsWith('/') && resolved.endsWith('.js')) {
    const tsPath = resolved.replace(/\.js$/, '.ts');
    if (existsSync(tsPath)) return tsPath;
  }
  if (existsSync(resolved)) return resolved;
  if (existsSync(`${resolved}.ts`)) return `${resolved}.ts`;
  if (existsSync(`${resolved}.mjs`)) return `${resolved}.mjs`;
  if (existsSync(`${resolved}.js`)) return `${resolved}.js`;
  return null;
}

export async function buildDependencyGraph(unitTests) {
  const [srcFiles, testFiles, scriptFiles] = await Promise.all([
    walkFiles(srcDir, name => name.endsWith('.ts') && !name.endsWith('.d.ts')),
    walkFiles(testDir, name => name.endsWith('.mjs') || name.endsWith('.js')),
    walkFiles(scriptsDir, name => name.endsWith('.mjs')),
  ]);
  const graphFiles = [...new Set([...srcFiles, ...testFiles, ...scriptFiles, ...unitTests])];
  const contents = await Promise.all(graphFiles.map(file => readFile(file, 'utf8')));

  const reverseDeps = new Map();
  const addReverseEdge = (dep, importer) => {
    let set = reverseDeps.get(dep);
    if (!set) {
      set = new Set();
      reverseDeps.set(dep, set);
    }
    set.add(importer);
  };

  for (let i = 0; i < graphFiles.length; i++) {
    const file = graphFiles[i];
    for (const spec of extractSpecifiers(contents[i])) {
      const target = resolveDependencyTarget(file, spec);
      if (target) addReverseEdge(target, file);
    }
  }
  return reverseDeps;
}

export function sortBySchedulePriority(files) {
  return [...files].sort((a, b) => {
    const ra = toRepoRel(a);
    const rb = toRepoRel(b);
    const pa = HEAVY_SUITE_PRIORITY.get(ra) ?? 1000;
    const pb = HEAVY_SUITE_PRIORITY.get(rb) ?? 1000;
    return pa !== pb ? pa - pb : ra.localeCompare(rb);
  });
}

export function selectAffectedTests(changedPaths, unitTests, reverseDeps) {
  const unitSet = new Set(unitTests);
  const visited = new Set();
  const queue = [];

  for (const raw of changedPaths) {
    const abs = resolve(raw);
    if (!visited.has(abs)) {
      visited.add(abs);
      queue.push(abs);
    }
  }

  while (queue.length > 0) {
    const current = queue.shift();
    const dependents = reverseDeps.get(current);
    if (!dependents) continue;
    for (const next of dependents) {
      if (!visited.has(next)) {
        visited.add(next);
        queue.push(next);
      }
    }
  }

  const affected = [];
  for (const suite of unitSet) {
    if (visited.has(suite)) affected.push(suite);
  }
  return sortBySchedulePriority(affected);
}

export async function getGitChangedFiles(base = 'HEAD') {
  const pathspecs = ['--', 'client', 'tests/native/bridge-entry.mjs'];
  const [diffRes, untrackedRes] = await Promise.all([
    execFile('git', ['diff', '--name-only', base, ...pathspecs], { cwd: repoDir }),
    execFile('git', ['ls-files', '--others', '--exclude-standard', ...pathspecs], { cwd: repoDir }),
  ]);
  const raw = [
    ...diffRes.stdout.split('\n'),
    ...untrackedRes.stdout.split('\n'),
  ];
  const files = new Set();
  for (const line of raw) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    if (trimmed.endsWith('.tsbuildinfo') || trimmed.startsWith('client/dist/')) continue;
    files.add(resolve(repoDir, trimmed));
  }
  return [...files];
}

export function runTypecheck() {
  const started = performance.now();
  const tscBin = resolve(clientDir, 'node_modules/.bin/tsc');
  return new Promise(resolvePromise => {
    const child = spawn(tscBin, ['--noEmit'], {
      cwd: clientDir,
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    let output = '';
    child.stdout.on('data', chunk => { output += chunk; });
    child.stderr.on('data', chunk => { output += chunk; });
    child.on('error', err => {
      resolvePromise({
        ok: false,
        ms: roundMs(performance.now() - started),
        output: err.message,
      });
    });
    child.on('close', code => {
      resolvePromise({
        ok: code === 0,
        ms: roundMs(performance.now() - started),
        output: output.trim(),
      });
    });
  });
}

function formatFailureMessage(err, stderrFallback) {
  const cause = err?.cause;
  const raw = cause?.message || err?.message || '';
  if (raw && raw !== 'test failed') return raw.trim();
  if (stderrFallback) return stderrFallback.trim().slice(-800);
  return raw || 'test failed';
}

export async function runSuites(files, concurrency) {
  if (files.length === 0) {
    return { ms: 0, passed: 0, failed: 0, skipped: 0, suites: 0, failures: [] };
  }
  const started = performance.now();
  const stream = runNodeTests({
    files,
    concurrency: Math.max(1, Math.min(files.length, concurrency)),
    isolation: 'process',
    execArgv: ['--max-old-space-size=1024'],
    timeout: 30_000,
  });

  const stderrByFile = new Map();
  const failures = [];
  const failedFilesWithLeaf = new Set();
  let summaryCounts = null;

  for await (const ev of stream) {
    if (ev.type === 'test:stderr' && ev.data?.file) {
      const prev = stderrByFile.get(ev.data.file) ?? '';
      if (prev.length < 4096) {
        stderrByFile.set(ev.data.file, (prev + ev.data.message).slice(-4096));
      }
    } else if (ev.type === 'test:fail') {
      const err = ev.data.details?.error;
      if (err?.failureType === 'subtestsFailed') continue;
      const file = ev.data.file ? toRepoRel(ev.data.file) : '';
      if (file) failedFilesWithLeaf.add(file);
      failures.push({
        file,
        name: ev.data.name === ev.data.file ? file : ev.data.name,
        message: formatFailureMessage(err, stderrByFile.get(ev.data.file)),
      });
    } else if (ev.type === 'test:summary' && !ev.data.file) {
      summaryCounts = ev.data.counts;
    }
  }

  const passed = summaryCounts?.passed ?? 0;
  const failed = (summaryCounts?.failed ?? 0) + (summaryCounts?.cancelled ?? 0);
  const skipped = summaryCounts?.skipped ?? 0;
  return {
    ms: roundMs(performance.now() - started),
    passed,
    failed,
    skipped,
    suites: files.length,
    failures,
  };
}

function parseCliArgs(argv) {
  const envConcurrency = Number(process.env.DMRUN_TEST_CONCURRENCY);
  const opts = {
    mode: 'all',
    noBuild: false,
    typecheck: false,
    json: false,
    list: false,
    base: 'HEAD',
    concurrency:
      Number.isInteger(envConcurrency) && envConcurrency > 0
        ? envConcurrency
        : Math.max(2, availableParallelism()),
    explicitChanged: null,
    explicitSuites: [],
  };

  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === '--all') opts.mode = 'all';
    else if (arg === '--changed') opts.mode = 'changed';
    else if (arg === '--no-build') opts.noBuild = true;
    else if (arg === '--typecheck') opts.typecheck = true;
    else if (arg === '--json') opts.json = true;
    else if (arg === '--list') opts.list = true;
    else if (arg === '--base' && argv[i + 1]) opts.base = argv[++i];
    else if ((arg === '--concurrency' || arg === '-j') && argv[i + 1]) {
      const n = Number(argv[++i]);
      if (Number.isInteger(n) && n > 0) opts.concurrency = n;
    } else if (arg === '--files' && argv[i + 1]) {
      opts.explicitChanged = argv[++i]
        .split(',')
        .map(s => s.trim())
        .filter(Boolean)
        .map(p => (existsSync(resolve(p)) ? resolve(p) : resolve(repoDir, p)));
    } else if (!arg.startsWith('-')) {
      opts.explicitSuites.push(existsSync(resolve(arg)) ? resolve(arg) : resolve(repoDir, arg));
    }
  }
  return opts;
}

async function main() {
  const totalStart = performance.now();
  const opts = parseCliArgs(process.argv.slice(2));

  const unitTests = await discoverUnitTests();
  let selected;
  let changedFiles = [];

  if (opts.explicitSuites.length > 0) {
    selected = sortBySchedulePriority(opts.explicitSuites);
  } else if (opts.mode === 'changed') {
    const [graph, changed] = await Promise.all([
      buildDependencyGraph(unitTests),
      opts.explicitChanged ? Promise.resolve(opts.explicitChanged) : getGitChangedFiles(opts.base),
    ]);
    changedFiles = changed;
    selected = selectAffectedTests(changed, unitTests, graph);
  } else {
    selected = sortBySchedulePriority(unitTests);
  }

  if (opts.list) {
    const relSelected = selected.map(toRepoRel);
    if (opts.json) {
      console.log(JSON.stringify({ mode: opts.mode, suites: relSelected.length, selected: relSelected }));
    } else {
      console.log(`Selected ${relSelected.length}/${unitTests.length} suites (${opts.mode}):`);
      for (const s of relSelected) console.log(`  ${s}`);
    }
    return;
  }

  // Overlap incremental tsc --noEmit with buildFast() + test execution.
  const typecheckPromise = opts.typecheck ? runTypecheck() : null;

  let buildMs = 0;
  if (!opts.noBuild && (selected.length > 0 || opts.mode === 'all')) {
    const built = await buildFast();
    buildMs = built.ms;
  }

  const testResult = await runSuites(selected, opts.concurrency);
  const typecheckResult = typecheckPromise ? await typecheckPromise : null;

  const failures = [...testResult.failures];
  let failed = testResult.failed;
  if (typecheckResult && !typecheckResult.ok) {
    failed += 1;
    failures.push({
      file: 'client/tsconfig.json',
      name: 'tsc --noEmit',
      message: typecheckResult.output.slice(0, 1500),
    });
  }

  const report = {
    build_ms: buildMs,
    test_ms: testResult.ms,
    typecheck_ms: typecheckResult ? typecheckResult.ms : null,
    total_ms: roundMs(performance.now() - totalStart),
    passed: testResult.passed,
    failed,
    skipped: testResult.skipped,
    suites: testResult.suites,
    failures,
  };
  if (opts.mode === 'changed') {
    report.selected = selected.map(toRepoRel);
    report.changed_files = changedFiles.length;
  }

  if (opts.json) {
    console.log(JSON.stringify(report));
  } else {
    const parts = [
      `mode=${opts.mode}`,
      `suites=${report.suites}`,
      `passed=${report.passed}`,
      `failed=${report.failed}`,
    ];
    if (report.skipped > 0) parts.push(`skipped=${report.skipped}`);
    const timings = [`build=${report.build_ms}ms`, `test=${report.test_ms}ms`];
    if (report.typecheck_ms !== null) timings.push(`typecheck=${report.typecheck_ms}ms`);
    timings.push(`total=${report.total_ms}ms`);
    console.log(`${failed === 0 ? 'PASS' : 'FAIL'} ${parts.join(' ')} (${timings.join(', ')})`);
    for (const f of failures) {
      console.error(`  FAIL ${f.file} :: ${f.name}\n    ${f.message.replace(/\n/g, '\n    ')}`);
    }
  }

  if (failed > 0) process.exitCode = 1;
}

if (process.argv[1] && resolve(process.argv[1]) === scriptPath) {
  await main();
}
