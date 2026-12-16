import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import test from "node:test";
import { demoTransport } from "../src/demo.ts";
import { hotProcedures, replayBadge } from "../src/replays.ts";

const require = createRequire(new URL("../../client/package.json", import.meta.url));
const { JSDOM } = require("jsdom");
const read = name => readFile(new URL("../dist/" + name, import.meta.url), "utf8");
const [app, tools] = await Promise.all([read("app.js"), read("tools.js")]);
const settle = () => new Promise(resolve => setImmediate(resolve));

async function studio(ctx, view, respond) {
  const { window } = new JSDOM('<div id="studio"></div>', {
    runScripts: "outside-only", url: "http://localhost/?lang=en&embed=1#" + view,
  });
  ctx.after(() => window.close());
  const { document } = window;
  // Execute both built bundles in the same realm, including the classic script's services.
  const append = document.head.append.bind(document.head);
  document.head.append = node => {
    append(node);
    if (node.tagName === "SCRIPT") {
      assert.match(node.src, /^http:\/\/localhost\/tools\.js(\?v=[0-9a-f]+)?$/);
      Object.defineProperty(document, "currentScript", { configurable: true, value: node });
      window.eval(tools);
      delete document.currentScript;
      node.onload();
    }
  };
  const calls = [];
  window.fetch = async (url, init) => {
    const path = url.split("?")[0].replace(/^\/api\/v1\//, "");
    calls.push([path, init.method, init.body]);
    const response = respond(path, init);
    if (response) return response;
    if (path === "studio/info") return Response.json({ ok: true });
    return Response.json(demoTransport(path, { method: init.method }));
  };
  window.eval(app);
  await settle();
  const button = text => [...document.querySelectorAll("button")].find(b => b.textContent === text);
  return { document, calls, button };
}

test("folded stacks combine leaf self time across callers without adding phase time", () => {
  assert.deepEqual(hotProcedures([
    "tick;vm;/a;/mob/Life 40", "tick;vm;/b;/mob/Life 60", "tick;vm;/proc/other task 80",
    "tick;gc 120", "tick;vm;(vm_overhead) 500", "garbled", "negative -3", "missing NaN",
  ].join("\n")), [["/mob/Life", 100], ["/proc/other task", 80]]);
  assert.deepEqual(hotProcedures(), []);
});

const base = "instances/nova-sector/";
const first = { id: "20261216T010203123Z-tick81", tick: 81, captured_unix_ms: 1797382923123,
  spike_ms: 123.75, budget_ms: 50, trigger_reason: "lag_spike", client_count: 27 };

test("Operator timeline loads trigger tick, lets users scrub history and requests manual capture", async ctx => {
  const incidents = [first];
  const { document, calls, button } = await studio(ctx, "operator", path => {
    if (path === base + "incidents") return Response.json(incidents);
    if (path === base + "incidents/capture") {
      incidents.push({ ...first, id: "next", captured_unix_ms: first.captured_unix_ms + 5000, trigger_reason: "manual" });
      return Response.json({ ok: true }, { status: 202 });
    }
    if (path === base + "incidents/" + first.id) return Response.json({
      manifest: first, ticks: [
        { tick: 80, vm_ms: 10, gc_ms: 0, view_ms: 4, input_ms: 1 },
        { tick: 81, vm_ms: 100, gc_ms: 10, view_ms: 12, input_ms: 1.75 },
      ],
      stacks_folded: "tick;vm;/datum/fire 8000",
      heap_summary: { total_objs: 147, live_lists: 22, gc_pending: 23, gc_collecting: 2,
        top_types: [["/turf", 90]] },
    });
  });
  button("Next-Round Standby & Replay").click();
  await settle();
  const entry = document.querySelector(".incident");
  assert.ok(entry, document.body.textContent);
  for (const value of ["Round tick 81", "123.75 / 50 ms", "lag_spike", "27 clients"]) {
    assert.ok(entry.textContent.includes(value));
  }
  entry.click();
  await settle();
  for (const value of ["VM 100 ms", "GC 10 ms", "View 12 ms", "Input 1.75 ms", "/datum/fire", "147 objects", "/turf × 90"]) {
    assert.ok(document.body.textContent.includes(value), value);
  }
  const slider = document.querySelector('input[type="range"]');
  slider.value = "0";
  slider.dispatchEvent(new document.defaultView.Event("input"));
  assert.match(document.body.textContent, /VM 10 ms/);
  await button("Capture Blackbox").onclick();
  assert.deepEqual(calls.filter(c => c[1] === "POST"), [[base + "incidents/capture", "POST", undefined]]);
  assert.match(document.querySelector(".incident").textContent, /manual/);
});

test("Developer handles old servers and recovers partials only on the selected instance", async ctx => {
  let recovered = false;
  const { document, calls, button } = await studio(ctx, "developer", path => {
    if (path === base + "incidents") return Response.json({ unsupported: true }, { status: 404 });
    if (path === "dev/replays") return Response.json({ replays: [{
      kind: "visual", path: recovered ? ".recovered/42.recovered.dmrec" : ".pending/42.dmrec.partial",
      status: recovered ? "recovered" : "partial", size_bytes: 4096, map_name: "Delta",
    }] });
    if (path === base + "replay/recover") {
      recovered = true;
      return Response.json({ recovered: [{ name: "42.recovered.dmrec", incomplete: true, discarded_tail_bytes: 64 }],
        skipped: 1, errors: [{ name: "bad", error: "no complete keyframe" }] });
    }
  });
  assert.match(document.body.textContent, /Upgrade the dmrun server/);
  assert.ok(button("Capture Blackbox").hidden);
  assert.equal(document.querySelector(".replay-list .badge.amber")?.textContent, ".dmrec.partial");
  assert.match(document.body.textContent, /Delta · 4.0 KiB/);
  const recover = button("Recover Partial");
  assert.equal(recover.parentElement.hidden, false);
  recover.click();
  recover.click();
  await settle();
  assert.deepEqual(calls.filter(c => c[1] === "POST"), [[base + "replay/recover", "POST", undefined]]);
  assert.equal(recover.parentElement.hidden, true);
  assert.equal(document.querySelector(".replay-list .badge.ok")?.textContent, ".recovered.dmrec");
  assert.match(document.body.textContent, /Recovered 1 · Skipped 1 · Failed 1/);
  assert.match(document.body.textContent, /64 B/);
  assert.match(document.body.textContent, /no complete keyframe/);
  assert.deepEqual(replayBadge({ kind: "deterministic", status: "final" }), [".dmreplay", ""]);
});
