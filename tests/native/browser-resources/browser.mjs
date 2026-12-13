import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';

const require = createRequire(new URL('../../../client/package.json', import.meta.url));
const { chromium } = require('playwright-core');
const base = new URL(process.argv[2]);
assert.equal(base.protocol, 'http:');
assert.equal(base.hostname, '127.0.0.1');
const reference = JSON.parse(readFileSync(new URL('report.json', import.meta.url), 'utf8'));

const windows = process.platform === 'win32';
const executablePath = process.env.CHROMIUM || (windows ? undefined :
    execFileSync('which', ['chromium'], { encoding: 'utf8' }).trim());
const browser = await chromium.launch({
    executablePath,
    channel: windows && !executablePath ? 'msedge' : undefined,
    headless: !windows,
    args: ['--disable-background-networking'],
});
try {
    const page = await browser.newPage();
    await page.route('**/*', route => {
        if (new URL(route.request().url()).origin === base.origin) return route.continue();
        return route.abort();
    });
    const response = await page.goto(new URL('fixture-page.html', base).href);
    assert.equal(response.status(), 200);
    if (windows) {
        const renderer = await page.evaluate(() => {
            const gl = document.createElement('canvas').getContext('webgl');
            const info = gl?.getExtension('WEBGL_debug_renderer_info');
            return info ? gl.getParameter(info.UNMASKED_RENDERER_WEBGL) : '';
        });
        assert.match(renderer, /NVIDIA/i, `Expected the guest NVIDIA renderer, got ${renderer || 'unknown'}`);
        console.log('Active WebGL renderer:', renderer);
    }
    const observed = await page.evaluate(async () => {
        const image = document.querySelector('img');
        await image.decode();
        return [window.dmrtBrowseFixture, getComputedStyle(document.querySelector('p')).color,
                image.naturalWidth, image.naturalHeight];
    });
    assert.deepEqual(observed, ['public-script-516', 'rgb(49, 90, 117)', 8, 8]);
    // The page displays the small PNG. Check the bundled JS and split atlas over HTTP too.
    assert.equal(reference.length, 6);
    for (const { alias, bytes, sha256 } of reference) {
        const url = new URL(alias, base).href;
        const [response] = await Promise.all([
            page.waitForResponse(url),
            page.evaluate(async name => {
                const res = await fetch(name, { cache: 'no-store', redirect: 'error', signal: AbortSignal.timeout(10000) });
                if (res.status !== 200) throw Error(`${name}: HTTP ${res.status}`);
                await res.arrayBuffer();
            }, alias),
        ]);
        const body = await response.body();
        assert.equal(body.length, bytes, alias);
        assert.equal(createHash('sha256').update(body).digest('hex'), sha256, alias);
    }
    for (const path of ['../other-session/fixture-page.html', 'page.html']) {
        assert.equal((await page.request.get(new URL(path, base).href)).status(), 404);
    }
    console.log('PASS six native resource digests, JS, CSS, PNG and session HTTP 404 checks');
} finally {
    await browser.close();
}
