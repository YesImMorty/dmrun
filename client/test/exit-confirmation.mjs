import assert from 'node:assert/strict';
import test from 'node:test';
import { protectGameExit, reloadGamePage } from '../dist/exit-confirmation.js';

test('only the live top-level session asks for exit confirmation', t => {
  const prevWindow = globalThis.window;
  const prevLocation = globalThis.location;
  t.after(() => {
    if (prevWindow === undefined) delete globalThis.window;
    else globalThis.window = prevWindow;
    if (prevLocation === undefined) delete globalThis.location;
    else globalThis.location = prevLocation;
  });

  const page = new EventTarget();
  globalThis.window = page;
  page.top = page;
  let reloads = 0;
  const canUnload = () => page.dispatchEvent(new Event('beforeunload', { cancelable: true }));
  globalThis.location = { reload() { assert.equal(canUnload(), true); reloads++; } };

  assert.equal(canUnload(), true); // login
  protectGameExit(true);
  assert.equal(canUnload(), false);
  assert.equal(canUnload(), false); // the first browser prompt was declined
  reloadGamePage();
  assert.equal(reloads, 1);
  protectGameExit(true);
  protectGameExit(false); // world disconnected
  assert.equal(canUnload(), true);

  page.top = {};
  protectGameExit(true);
  assert.equal(canUnload(), true); // embedded page has no competing listener
});

test('headless Node environments without window or location are safe no-ops', t => {
  const prevWindow = globalThis.window;
  const prevLocation = globalThis.location;
  t.after(() => {
    if (prevWindow === undefined) delete globalThis.window;
    else globalThis.window = prevWindow;
    if (prevLocation === undefined) delete globalThis.location;
    else globalThis.location = prevLocation;
  });

  delete globalThis.window;
  delete globalThis.location;
  assert.doesNotThrow(() => protectGameExit(true));
  assert.doesNotThrow(() => protectGameExit(false));
  assert.doesNotThrow(() => reloadGamePage());
});
