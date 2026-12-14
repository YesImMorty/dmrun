// Start an isolated loopback-only Studio, never a configured operator instance.
import { spawn } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { once } from 'node:events';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { setTimeout as sleep } from 'node:timers/promises';

export const sample = [
  '// Retain formatting, private types and untouched levels',
  '"a" = (/turf/open/floor,/area/research)',
  '"b" = (/obj/crate{dir = 8; name = "箱子"},/obj/effect/unlisted{tag = "Q"; dir = 5},/turf/open/floor,/area/research)',
  '"c" = (/turf/closed/wall,/area/research)',
  '',
  '(1,1,1) = {"',
  'ccccc',
  'aabac',
  'aaaaa',
  '"}',
  '',
  '(1,1,2) = {"',
  'aabca',
  '"}',
  '',
].join('\r\n');

export async function studioFixture(binary) {
  const host = '127.0.0.1';
  const listener = createServer().listen(0, host);
  await once(listener, 'listening');
  const port = String(listener.address().port);
  await new Promise((r) => listener.close(r));
  const root = await mkdtemp(join(tmpdir(), 'atelier-world-'));
  const token = randomUUID();
  const origin = 'http://' + host + ':' + port;
  const samplePath = join(root, 'test.dmm');
  await writeFile(samplePath, sample);
  const env = Object.fromEntries(Object.entries(process.env).filter(([key]) => !key.startsWith('DMRUN_')));
  const studio = spawn(resolve(binary), [
    'studio',
    '--bind',
    host,
    '--port',
    port,
    '--workspace',
    root,
    '--data',
    join(root, 'operator'),
    '--web',
    fileURLToPath(new URL('../studio/dist/', import.meta.url)),
  ], { cwd: root, env: { ...env, DMRUN_STUDIO_TOKEN: token }, stdio: 'ignore' });
  const stopped = once(studio, 'close');
  const close = async () => {
    if (studio.exitCode == null && studio.signalCode == null) studio.kill('SIGTERM');
    await stopped;
    await rm(root, { recursive: true, force: true });
  };
  const request = (path, body, auth = true) =>
    fetch(origin + '/api/v1/' + path, {
      method: body === undefined ? 'GET' : 'POST',
      headers: { ...(auth && { Authorization: 'Bearer ' + token }), 'Content-Type': 'application/json' },
      body: body === undefined ? undefined : JSON.stringify(body),
      signal: AbortSignal.timeout(15000),
    });
  try {
    for (let i = 0; i < 160; i++) {
      if (studio.exitCode != null) throw Error('Studio exited before ready');
      if (await request('instances').then((r) => r.ok, () => false)) {
        return { origin, token, root, samplePath, close, request };
      }
      await sleep(75);
    }
    throw Error('Studio readiness timeout');
  } catch (e) {
    await close();
    throw e;
  }
}
