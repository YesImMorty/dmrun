// Optional map compatibility sweep. Supply a dedicated directory of .dmm
// files. Only copies in a test Studio are opened, and no DM code is loaded.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readdir, readFile, stat, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { studioFixture } from './studio-fixture.mjs';

const [binary, directory] = process.argv.slice(2);
if (!directory || !binary) throw Error('usage: node tests/studio-corpus.mjs DMRun DMM-directory');
const maps = [];
async function collect(dir) {
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) await collect(path);
    else if (entry.isFile() && /\.dmm$/i.test(entry.name)) maps.push(path);
  }
}
await collect(directory);
assert.ok(maps.length, 'No .dmm files to check');
maps.sort();
const fixture = await studioFixture(binary);
const counts = { files: maps.length, byteExact: 0, editReopened: 0, outsideSample: 0, rejected: 0, failed: 0 };
const failures = new Map();
const timings = [];
const verbose = process.env.DMRUN_CORPUS_DETAILS === '1';
function record(reason, i, hard = false) {
  counts[hard ? 'failed' : 'rejected']++;
  failures.set(reason, (failures.get(reason) || 0) + 1);
  if (verbose) console.error(JSON.stringify({ index: i, hard, reason }));
}
const digest = (data) => createHash('sha256').update(data).digest('hex');
const region = async (crop) => {
  const r = await fixture.request('atelier/dmm/region', crop);
  const result = await r.json();
  if (r.status === 400 || r.status === 413) return { rejected: result.error || 'unsupported map' };
  assert.equal(r.status, 200, 'failed to read region');
  return result.data ?? result;
};
const download = async (sha256, edits) => {
  const r = await fixture.request('atelier/dmm/export', { path: 'test.dmm', sha256, edits });
  if (!r.ok) throw Error('export HTTP ' + r.status + ': ' + (await r.json()).error);
  return Buffer.from(await r.arrayBuffer());
};
try {
  for (const [i, file] of maps.entries()) {
    if ((await stat(file)).size > (64 << 20)) {
      record('file over 64 MiB', i);
      continue;
    }
    const bytes = await readFile(file);
    await writeFile(fixture.samplePath, bytes);
    const crop = { path: 'test.dmm', x: 1, y: 1, z: 1, width: 12, height: 12 };
    try {
      const start = performance.now();
      const src = await region(crop);
      timings.push(performance.now() - start);
      if (src.rejected) {
        record(src.rejected, i);
        continue;
      }
      assert.equal(src.sha256, digest(bytes), 'digest mismatch');
      assert.ok((await download(src.sha256, [])).equals(bytes), 'no-op export changed bytes');
      counts.byteExact++;
      const offset = src.keys.findIndex(k => k !== null);
      if (offset === -1) {
        counts.outsideSample++;
        continue;
      }
      const x = 1 + offset % crop.width, y = 1 + Math.floor(offset / crop.width);
      const edited = await download(src.sha256, [{x,y,z:1,area:'/area/dmrun_test_region'}]);
      await writeFile(join(fixture.root, 'copy.dmm'), edited);
      const after = await region({...crop, path: 'copy.dmm'});
      assert.ok(!after.rejected, 'copy rejected on readback');
      assert.equal(after.sha256, digest(edited), 'edited digest mismatch');
      const layers = m => m.dictionary[m.keys[offset]];
      assert.ok(layers(after).some(layer => layer.path === '/area/dmrun_test_region'), 'missing edited area');
      const rest = m => layers(m).filter(layer => layer.kind !== 'area');
      if (JSON.stringify(rest(after)) !== JSON.stringify(rest(src))) throw Error('non-area stack changed');
      assert.ok((await readFile(fixture.samplePath)).equals(bytes), 'source file modified');
      counts.editReopened++;
    } catch (error) {
      record(error.message.slice(0, 120), i, true);
    }
    if ((i+1) % 100 === 0) console.error('checked', i+1);
  }
} finally {
  await fixture.close();
}
timings.sort((a,b) => a-b);
const percentile = q => Math.round(timings[Math.ceil(timings.length*q)-1] || 0);
console.log(JSON.stringify({
  ...counts, regionMs:{p50:percentile(.5), p95:percentile(.95), max:percentile(1)},
  reasons: Object.fromEntries(failures),
},null,2));
if(counts.failed || !counts.byteExact || counts.rejected) process.exitCode=1;
