import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const require = createRequire(new URL('../../client/package.json', import.meta.url));
const { buildSync } = require('esbuild');

const { outputFiles } = buildSync({
  stdin: {
    contents:
      'export { isRemoteStudioOrigin, isUnreachableRemoteLoopback, buildLiveClientUrl, resolveLiveClientDisplayUrl } from "./live-mode";',
    resolveDir: fileURLToPath(new URL('../src/world/', import.meta.url)),
    loader: 'ts',
  },
  bundle: true,
  write: false,
  format: 'esm',
  target: 'es2022',
  banner: {
    js: 'const document = globalThis.__TEST_DOC__ ?? { currentScript: { services: {} } };',
  },
});

const moduleUrl =
  'data:text/javascript;base64,' + Buffer.from(outputFiles[0].text + '\n//# sourceURL=live-mode-test.js').toString('base64');

function withMockBrowserEnv({ hostname, origin, remoteMetaContent }, fn) {
  const prevWin = globalThis.window;
  const prevDoc = globalThis.document;
  globalThis.window = {
    location: {
      hostname,
      origin: origin ?? `http://${hostname}:41234`,
    },
  };
  globalThis.document = {
    currentScript: { services: {} },
    querySelector(selector) {
      if (selector === 'meta[name="dmrun-studio-remote"]' && remoteMetaContent !== undefined) {
        return {
          getAttribute(name) {
            return name === 'content' ? remoteMetaContent : null;
          },
        };
      }
      return null;
    },
  };
  try {
    return fn();
  } finally {
    if (prevWin === undefined) delete globalThis.window;
    else globalThis.window = prevWin;
    if (prevDoc === undefined) delete globalThis.document;
    else globalThis.document = prevDoc;
  }
}

test('isRemoteStudioOrigin detects proxied remote Studio via dmrun-studio-remote meta tag on 127.0.0.1', async () => {
  globalThis.__TEST_DOC__ = { currentScript: { services: {} } };
  // Load module with globalThis.document accessed dynamically (no shadowed const)
  const { outputFiles: liveOut } = buildSync({
    stdin: {
      contents:
        'export { isRemoteStudioOrigin, isUnreachableRemoteLoopback, buildLiveClientUrl, resolveLiveClientDisplayUrl } from "./live-mode";',
      resolveDir: fileURLToPath(new URL('../src/world/', import.meta.url)),
      loader: 'ts',
    },
    bundle: true,
    write: false,
    format: 'esm',
    target: 'es2022',
  });
  globalThis.document = { currentScript: { services: {} }, querySelector: () => null };
  const mod = await import(
    'data:text/javascript;base64,' + Buffer.from(liveOut[0].text + '\n//# sourceURL=live-mode-dyn.js').toString('base64')
  );
  delete globalThis.__TEST_DOC__;

  // 1. Local Studio served on 127.0.0.1 without remote meta tag -> local origin.
  withMockBrowserEnv({ hostname: '127.0.0.1', remoteMetaContent: undefined }, () => {
    assert.equal(mod.isRemoteStudioOrigin(), false);
    assert.equal(mod.isUnreachableRemoteLoopback('http://127.0.0.1:8380'), false);
    assert.equal(
      mod.buildLiveClientUrl('http://127.0.0.1:8380'),
      'http://127.0.0.1:8380/?autoconnect=1&player=Mapper',
    );
  });

  // 2. Proxied remote Studio served on 127.0.0.1 WITH <meta name="dmrun-studio-remote" content="1"> -> remote origin!
  withMockBrowserEnv({ hostname: '127.0.0.1', remoteMetaContent: '1' }, () => {
    assert.equal(mod.isRemoteStudioOrigin(), true);
    assert.equal(mod.isUnreachableRemoteLoopback('http://127.0.0.1:8380'), true);
    assert.equal(mod.buildLiveClientUrl('http://127.0.0.1:8380'), '');
    assert.equal(mod.isUnreachableRemoteLoopback('https://spacestation14cn.com/play/'), false);
    assert.equal(
      mod.buildLiveClientUrl('https://spacestation14cn.com/play/'),
      'https://spacestation14cn.com/play/',
    );

    // Prefer valid remote public_url from response or matched instance over loopback http_url.
    assert.equal(
      mod.resolveLiveClientDisplayUrl(
        { http_url: 'http://127.0.0.1:8380', public_url: 'https://spacestation14cn.com/play/' },
        null,
      ),
      'https://spacestation14cn.com/play/',
    );
    assert.equal(
      mod.resolveLiveClientDisplayUrl(
        { http_url: 'http://127.0.0.1:8380', public_url: null },
        { public_url: 'https://spacestation14cn.com/play/' },
      ),
      'https://spacestation14cn.com/play/',
    );
    assert.equal(
      mod.resolveLiveClientDisplayUrl(
        { http_url: 'http://127.0.0.1:8380', public_url: 'http://127.0.0.1:8380' },
        { public_url: 'https://spacestation14cn.com/play/' },
      ),
      'https://spacestation14cn.com/play/',
    );
    // Falls back to loopback only when no public_url exists so UI can warn clearly.
    assert.equal(
      mod.resolveLiveClientDisplayUrl({ http_url: 'http://127.0.0.1:8380' }, null),
      'http://127.0.0.1:8380/',
    );
  });

  // 3. Explicit content="0" on loopback stays local.
  withMockBrowserEnv({ hostname: 'localhost', remoteMetaContent: '0' }, () => {
    assert.equal(mod.isRemoteStudioOrigin(), false);
  });

  // 4. Direct remote Studio hostname without meta tag -> remote origin.
  withMockBrowserEnv({ hostname: 'studio.spacestation14cn.com', origin: 'https://studio.spacestation14cn.com', remoteMetaContent: undefined }, () => {
    assert.equal(mod.isRemoteStudioOrigin(), true);
  });
});

// Keep moduleUrl referenced to verify static bundle compiles cleanly as well.
test('live-mode standalone bundle builds cleanly', () => {
  assert.ok(moduleUrl.startsWith('data:text/javascript;base64,'));
});
