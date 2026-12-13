#!/usr/bin/env node
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import Module from "node:module";
import os from "node:os";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const extDir = path.resolve(__dirname, "..");
const repoRoot = path.resolve(extDir, "..", "..");

let passed = 0;
let failed = 0;

async function test(name, fn) {
  try {
    await fn();
    passed += 1;
    console.log(`  PASS  ${name}`);
  } catch (err) {
    failed += 1;
    console.error(`  FAIL  ${name}`);
    console.error(`        ${err instanceof Error ? err.stack : String(err)}`);
  }
}

function findEsbuild() {
  const candidates = [
    path.join(repoRoot, "client", "node_modules", ".bin", "esbuild"),
    path.join(repoRoot, "client", "node_modules", ".bin", "esbuild.cmd"),
    "esbuild"
  ];
  for (const c of candidates) {
    if (c === "esbuild" || fs.existsSync(c)) {
      return c;
    }
  }
  throw new Error("esbuild not found");
}

function findLiveDmrunLsp() {
  const exe = process.platform === "win32" ? "dmrun-lsp.exe" : "dmrun-lsp";
  const candidates = [
    path.join(repoRoot, "target", "release", exe),
    path.join(repoRoot, "target", "fast-release", exe),
    path.join(repoRoot, "target", "dev-fast", exe),
    path.join(repoRoot, "target", "debug", exe),
    path.join(repoRoot, "tools", "dm-lsp", "target", "fast-release", exe),
    path.join(repoRoot, "tools", "dm-lsp", "target", "debug", exe)
  ];
  for (const c of candidates) {
    if (fs.existsSync(c)) {
      return c;
    }
  }
  return null;
}

console.log("Running vscode-dmrun automated test suite...\n");

// ---------------------------------------------------------------------------
// 1. Manifest, Language Configuration & TextMate Grammar
// ---------------------------------------------------------------------------

await test("package.json schema, contributions, settings, commands & DAP attributes", () => {
  const pkgPath = path.join(extDir, "package.json");
  const pkg = JSON.parse(fs.readFileSync(pkgPath, "utf8"));

  assert.equal(pkg.name, "vscode-dmrun");
  assert.equal(pkg.publisher, "dmrun");
  assert.equal(pkg.main, "./dist/extension.js");
  assert.ok(pkg.engines?.vscode, "engines.vscode must be set");

  // Language contribution
  const dmLang = pkg.contributes.languages.find((l) => l.id === "dm");
  assert.ok(dmLang, "must contribute 'dm' language");
  for (const ext of [".dm", ".dme", ".dmf", ".dms"]) {
    assert.ok(dmLang.extensions.includes(ext), `language 'dm' must include ${ext}`);
  }
  assert.ok(fs.existsSync(path.join(extDir, dmLang.configuration)));

  // Grammar contribution
  const dmGrammar = pkg.contributes.grammars.find((g) => g.language === "dm");
  assert.ok(dmGrammar, "must contribute 'dm' grammar");
  assert.equal(dmGrammar.scopeName, "source.dm");
  assert.ok(fs.existsSync(path.join(extDir, dmGrammar.path)));

  // Debugger contribution matching dmrun-dap
  const dbg = pkg.contributes.debuggers.find((d) => d.type === "dmrun");
  assert.ok(dbg, "must contribute 'dmrun' debugger");
  const launchProps = dbg.configurationAttributes.launch.properties;
  for (const prop of [
    "program",
    "dmrunBin",
    "defines",
    "lenient",
    "headless",
    "fast",
    "ticks",
    "httpPort",
    "stopOnEntry",
    "trace"
  ]) {
    assert.ok(prop in launchProps, `DAP launch schema must include '${prop}'`);
  }
  assert.ok(dbg.initialConfigurations.length >= 1);
  assert.ok(dbg.configurationSnippets.length >= 2);

  // Settings
  const props = pkg.contributes.configuration.properties;
  for (const setting of [
    "dmrun.lspPath",
    "dmrun.dapPath",
    "dmrun.binPath",
    "dmrun.studioUrl",
    "dmrun.serverAdminUrl",
    "dmrun.adminToken",
    "dmrun.enableInlayHints",
    "dmrun.trace.server"
  ]) {
    assert.ok(setting in props, `configuration must declare '${setting}'`);
  }
  assert.equal(props["dmrun.studioUrl"].default, "http://127.0.0.1:8400");
  assert.equal(props["dmrun.serverAdminUrl"].default, "http://127.0.0.1:8380");

  // Commands, keybindings, menus cross-check
  const cmdIds = new Set(pkg.contributes.commands.map((c) => c.command));
  for (const expectedCmd of [
    "dmrun.openStudio",
    "dmrun.hotReload",
    "dmrun.diffSelectionVsByond",
    "dmrun.runWorld",
    "dmrun.restartLsp"
  ]) {
    assert.ok(cmdIds.has(expectedCmd), `must declare command '${expectedCmd}'`);
  }
  for (const kb of pkg.contributes.keybindings) {
    assert.ok(cmdIds.has(kb.command), `keybinding references undeclared command '${kb.command}'`);
  }
  for (const menuEntries of Object.values(pkg.contributes.menus)) {
    for (const item of menuEntries) {
      assert.ok(cmdIds.has(item.command), `menu references undeclared command '${item.command}'`);
    }
  }
});

await test("language-configuration.json parses cleanly and regex rules compile", () => {
  const cfgPath = path.join(extDir, "language-configuration.json");
  const cfg = JSON.parse(fs.readFileSync(cfgPath, "utf8"));
  assert.equal(cfg.comments.lineComment, "//");
  assert.deepEqual(cfg.comments.blockComment, ["/*", "*/"]);
  new RegExp(cfg.wordPattern);
  new RegExp(cfg.folding.markers.start);
  new RegExp(cfg.folding.markers.end);
  new RegExp(cfg.indentationRules.increaseIndentPattern);
  new RegExp(cfg.indentationRules.decreaseIndentPattern);
});

await test("syntaxes/dm.tmLanguage.json compiles every regex and matches DM constructs", () => {
  const grammarPath = path.join(extDir, "syntaxes", "dm.tmLanguage.json");
  const grammar = JSON.parse(fs.readFileSync(grammarPath, "utf8"));
  assert.equal(grammar.scopeName, "source.dm");

  let regexCount = 0;
  function walk(node, loc) {
    if (!node || typeof node !== "object") {
      return;
    }
    if (Array.isArray(node)) {
      node.forEach((item, idx) => walk(item, `${loc}[${idx}]`));
      return;
    }
    for (const key of ["match", "begin", "end", "while"]) {
      if (typeof node[key] === "string") {
        regexCount += 1;
        try {
          new RegExp(node[key]);
        } catch (err) {
          throw new Error(`Invalid regex at ${loc}.${key}: ${node[key]} -> ${err.message}`);
        }
      }
    }
    for (const [k, v] of Object.entries(node)) {
      if (k !== "match" && k !== "begin" && k !== "end" && k !== "while") {
        walk(v, `${loc}.${k}`);
      }
    }
  }
  walk(grammar, "root");
  assert.ok(regexCount >= 20, `expected >= 20 grammar regexes, found ${regexCount}`);

  // Smoke-check key grammar rules against real DM syntax samples.
  const typePathRe = new RegExp(grammar.repository["type-paths"].patterns[0].match);
  assert.ok(typePathRe.test("/obj/machinery/door/airlock"));
  assert.ok(typePathRe.test("/datum/component/smoke"));

  const procDeclRe = new RegExp(
    grammar.repository["proc-and-verb-declarations"].patterns[0].match
  );
  assert.ok(procDeclRe.test("/mob/living/proc/greet(name)"));
  assert.ok(procDeclRe.test("/mob/verb/say_hi()"));

  const macroRe = new RegExp(grammar.repository["string-macros"].patterns[0].match);
  assert.ok(macroRe.test("\\the "));
  assert.ok(macroRe.test("\\improper"));
  assert.ok(!macroRe.test("\\thefoo"));

  const includeRe = new RegExp(grammar.repository.preprocessor.patterns[0].match);
  assert.ok(includeRe.test('#include "code/world.dm"'));
});

// ---------------------------------------------------------------------------
// 2. Build Bundle & Test Extension Activation with Mocked `vscode`
// ---------------------------------------------------------------------------

await test("build.mjs produces compact dist/extension.js with zero runtime bloat", () => {
  execFileSync(process.execPath, [path.join(extDir, "build.mjs")], {
    cwd: extDir,
    stdio: "pipe"
  });
  const distFile = path.join(extDir, "dist", "extension.js");
  assert.ok(fs.existsSync(distFile), "dist/extension.js must exist after build");
  const stat = fs.statSync(distFile);
  assert.ok(stat.size > 1000 && stat.size < 64 * 1024, `unexpected bundle size: ${stat.size} bytes`);
});

await test("dist/extension.js activates cleanly, registers all providers/commands/DAP, and hot-reloads", async () => {
  // Start an ephemeral local mock DMRun admin HTTP server to test dmrun.hotReload end-to-end!
  let capturedAuth = null;
  let capturedPath = null;
  const server = http.createServer((req, res) => {
    capturedAuth = req.headers["authorization"] ?? null;
    capturedPath = req.url ?? null;
    const chunks = [];
    req.on("data", (c) => chunks.push(c));
    req.on("end", () => {
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end(
        JSON.stringify({
          ok: true,
          procs_reloaded: 3,
          assets_reloaded: 1,
          skin_reloaded: false,
          reload_ms: 4.2,
          recompiled_procs: ["/world/New", "/mob/proc/greet", "/mob/verb/ping"],
          warnings: [],
          needs_reboot: [],
          errors: []
        })
      );
    });
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();

  const registeredCommands = new Map();
  const providers = [];
  const debugFactories = [];
  const debugConfigProviders = [];
  const infoMessages = [];
  const statusItems = [];

  const mockVscode = {
    Uri: {
      file: (p) => ({ scheme: "file", fsPath: p, toString: () => pathToFileURL(p).href }),
      parse: (s) => ({ scheme: s.split(":")[0], fsPath: s, toString: () => s })
    },
    Position: class Position {
      constructor(line, character) {
        this.line = line;
        this.character = character;
      }
    },
    Range: class Range {
      constructor(a, b, c, d) {
        this.start = typeof a === "number" ? { line: a, character: b } : a;
        this.end = typeof a === "number" ? { line: c, character: d } : b;
      }
    },
    Location: class Location {
      constructor(uri, range) {
        this.uri = uri;
        this.range = range;
      }
    },
    MarkdownString: class MarkdownString {
      constructor(value = "") {
        this.value = value;
      }
    },
    Hover: class Hover {
      constructor(contents, range) {
        this.contents = contents;
        this.range = range;
      }
    },
    CompletionItem: class CompletionItem {
      constructor(label, kind) {
        this.label = label;
        this.kind = kind;
      }
    },
    DocumentSymbol: class DocumentSymbol {
      constructor(name, detail, kind, range, selectionRange) {
        this.name = name;
        this.detail = detail;
        this.kind = kind;
        this.range = range;
        this.selectionRange = selectionRange;
        this.children = [];
      }
    },
    SymbolInformation: class SymbolInformation {
      constructor(name, kind, containerName, location) {
        this.name = name;
        this.kind = kind;
        this.containerName = containerName;
        this.location = location;
      }
    },
    DiagnosticSeverity: { Error: 0, Warning: 1, Information: 2, Hint: 3 },
    DiagnosticRelatedInformation: class DiagnosticRelatedInformation {
      constructor(location, message) {
        this.location = location;
        this.message = message;
      }
    },
    Diagnostic: class Diagnostic {
      constructor(range, message, severity) {
        this.range = range;
        this.message = message;
        this.severity = severity;
      }
    },
    InlayHintKind: { Type: 1, Parameter: 2 },
    InlayHint: class InlayHint {
      constructor(position, label, kind) {
        this.position = position;
        this.label = label;
        this.kind = kind;
      }
    },
    StatusBarAlignment: { Left: 1, Right: 2 },
    DebugAdapterExecutable: class DebugAdapterExecutable {
      constructor(command, args = []) {
        this.command = command;
        this.args = args;
      }
    },
    workspace: {
      workspaceFolders: [
        {
          uri: { fsPath: path.join(repoRoot, "examples", "hello"), toString: () => pathToFileURL(path.join(repoRoot, "examples", "hello")).href },
          name: "hello",
          index: 0
        }
      ],
      textDocuments: [],
      getConfiguration: () => ({
        get: (key, def) => {
          if (key === "lspPath") return "/nonexistent/dmrun-lsp-for-unit-test";
          if (key === "serverAdminUrl") return `http://127.0.0.1:${port}`;
          if (key === "adminToken") return "unit-test-secret";
          return def;
        }
      }),
      onDidOpenTextDocument: () => ({ dispose() {} }),
      onDidChangeTextDocument: () => ({ dispose() {} }),
      onDidSaveTextDocument: () => ({ dispose() {} }),
      onDidCloseTextDocument: () => ({ dispose() {} }),
      onDidChangeConfiguration: () => ({ dispose() {} })
    },
    window: {
      activeTextEditor: undefined,
      terminals: [],
      createOutputChannel: (name) => ({
        name,
        append() {},
        appendLine() {},
        clear() {},
        show() {},
        dispose() {}
      }),
      createStatusBarItem: (alignment, priority) => {
        const item = { alignment, priority, text: "", tooltip: "", command: "", show() {}, hide() {}, dispose() {} };
        statusItems.push(item);
        return item;
      },
      createTerminal: () => ({ sendText() {}, show() {}, dispose() {} }),
      showInformationMessage: async (msg) => {
        infoMessages.push(msg);
        return undefined;
      },
      showWarningMessage: async () => undefined,
      showErrorMessage: async () => undefined,
      showQuickPick: async () => undefined
    },
    commands: {
      registerCommand: (id, cb) => {
        registeredCommands.set(id, cb);
        return { dispose() {} };
      }
    },
    languages: {
      createDiagnosticCollection: (name) => ({
        name,
        set() {},
        delete() {},
        clear() {},
        dispose() {}
      }),
      registerCompletionItemProvider: (sel, p, ...chars) => {
        providers.push({ type: "completion", sel, chars });
        return { dispose() {} };
      },
      registerDefinitionProvider: (sel) => {
        providers.push({ type: "definition", sel });
        return { dispose() {} };
      },
      registerHoverProvider: (sel) => {
        providers.push({ type: "hover", sel });
        return { dispose() {} };
      },
      registerDocumentSymbolProvider: (sel) => {
        providers.push({ type: "documentSymbol", sel });
        return { dispose() {} };
      },
      registerWorkspaceSymbolProvider: () => {
        providers.push({ type: "workspaceSymbol" });
        return { dispose() {} };
      },
      registerInlayHintsProvider: (sel) => {
        providers.push({ type: "inlayHints", sel });
        return { dispose() {} };
      }
    },
    debug: {
      registerDebugAdapterDescriptorFactory: (type, factory) => {
        debugFactories.push({ type, factory });
        return { dispose() {} };
      },
      registerDebugConfigurationProvider: (type, provider) => {
        debugConfigProviders.push({ type, provider });
        return { dispose() {} };
      }
    },
    env: {
      openExternal: async () => true
    }
  };

  const origLoad = Module._load;
  Module._load = function (request, parent, isMain) {
    if (request === "vscode") {
      return mockVscode;
    }
    return origLoad.call(this, request, parent, isMain);
  };

  try {
    const req = Module.createRequire(import.meta.url);
    const extModule = req(path.join(extDir, "dist", "extension.js"));
    assert.equal(typeof extModule.activate, "function");
    assert.equal(typeof extModule.deactivate, "function");

    const ctx = { subscriptions: [], extensionPath: extDir };
    await extModule.activate(ctx);

    assert.equal(registeredCommands.size, 5, "should register 5 commands");
    assert.equal(providers.length, 6, "should register 6 language providers");
    assert.equal(debugFactories.length, 1);
    assert.equal(debugFactories[0].type, "dmrun");
    assert.equal(debugConfigProviders.length, 1);
    assert.equal(statusItems.length, 1);
    assert.ok(statusItems[0].text.includes("DMRun Studio"));
    assert.equal(statusItems[0].command, "dmrun.openStudio");

    // Trigger dmrun.hotReload against mock HTTP server.
    await registeredCommands.get("dmrun.hotReload")();
    assert.equal(capturedPath, "/admin/reload");
    assert.equal(capturedAuth, "Bearer unit-test-secret");
    assert.ok(
      infoMessages.some((m) => m.includes("3 procs") && m.includes("4.2 ms")),
      `expected reload summary notification, got: ${JSON.stringify(infoMessages)}`
    );

    await extModule.deactivate();
  } finally {
    Module._load = origLoad;
    server.close();
  }
});

// ---------------------------------------------------------------------------
// 3. Compile `src/rpc.ts` & `src/lspClient.ts` for Protocol Unit & Live Tests
// ---------------------------------------------------------------------------

const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "vscode-dmrun-test-"));
const esbuild = findEsbuild();
const rpcBundle = path.join(tmpDir, "rpc.cjs");
const lspBundle = path.join(tmpDir, "lspClient.cjs");

execFileSync(
  esbuild,
  [
    path.join(extDir, "src", "rpc.ts"),
    "--bundle",
    "--platform=node",
    "--format=cjs",
    `--outfile=${rpcBundle}`
  ],
  { stdio: "pipe" }
);
execFileSync(
  esbuild,
  [
    path.join(extDir, "src", "lspClient.ts"),
    "--bundle",
    "--platform=node",
    "--format=cjs",
    `--outfile=${lspBundle}`
  ],
  { stdio: "pipe" }
);

const req = Module.createRequire(import.meta.url);
const { encodeMessage, MessageReader } = req(rpcBundle);
const { DmrunLspClient } = req(lspBundle);

await test("JSON-RPC Content-Length framing round-trip with Chinese UTF-8 & 1-byte split chunks", () => {
  const m1 = {
    jsonrpc: "2.0",
    id: 1,
    method: "textDocument/hover",
    params: { note: "空间站控制台 🚀 /obj/machinery/空气锁" }
  };
  const m2 = {
    jsonrpc: "2.0",
    method: "textDocument/publishDiagnostics",
    params: { uri: "file:///tmp/测试.dm", diagnostics: [{ message: "未定义标识符：变量α" }] }
  };

  const b1 = encodeMessage(m1);
  const b2 = encodeMessage(m2);
  // Confirm Content-Length matches UTF-8 byte count (strictly larger than JS string length).
  const json1 = JSON.stringify(m1);
  const byteLen1 = Buffer.byteLength(json1, "utf8");
  assert.ok(byteLen1 > json1.length, "Chinese + emoji must have byteLength > string.length");
  assert.ok(b1.toString("ascii", 0, 40).startsWith(`Content-Length: ${byteLen1}\r\n\r\n`));

  const combined = Buffer.concat([b1, Buffer.from("\r\n"), b2]);

  // Feed 1 byte at a time to stress-test header/CRLF/multi-byte UTF-8 boundary splitting!
  const reader = new MessageReader();
  const decoded = [];
  for (let i = 0; i < combined.length; i++) {
    decoded.push(...reader.push(combined.subarray(i, i + 1)));
  }
  assert.equal(decoded.length, 2);
  assert.deepEqual(decoded[0], m1);
  assert.deepEqual(decoded[1], m2);
  assert.equal(reader.pendingBytes, 0);

  // Extra headers + case-insensitive Content-Length + LF-only separator.
  const body = Buffer.from(JSON.stringify({ ok: "中文" }), "utf8");
  const extraRaw = Buffer.concat([
    Buffer.from(
      `Content-Type: application/vscode-jsonrpc; charset=utf-8\ncontent-length: ${body.length}\n\n`,
      "ascii"
    ),
    body
  ]);
  const res = reader.push(extraRaw);
  assert.deepEqual(res, [{ ok: "中文" }]);

  // Oversized frame rejection.
  let gotError = null;
  const guarded = new MessageReader({
    maxMessageBytes: 16,
    onError: (err) => {
      gotError = err;
    }
  });
  guarded.push(Buffer.from("Content-Length: 9999\r\n\r\n", "ascii"));
  assert.ok(gotError && gotError.message.includes("exceeds maximum"));
});

await test("DmrunLspClient full stdio handshake against mock LSP server", async () => {
  const mockServerScript = path.join(tmpDir, "mock-lsp.cjs");
  fs.writeFileSync(
    mockServerScript,
    `
const { encodeMessage, MessageReader } = require(${JSON.stringify(rpcBundle)});
const reader = new MessageReader({
  onMessage(msg) {
    if (msg.method === "initialize") {
      process.stdout.write(encodeMessage({
        jsonrpc: "2.0",
        id: msg.id,
        result: {
          capabilities: { hoverProvider: true, completionProvider: { triggerCharacters: ["/", ".", ":"] } },
          serverInfo: { name: "mock-dmrun-lsp", version: "0.1.0-test" }
        }
      }));
    } else if (msg.method === "textDocument/didOpen") {
      process.stdout.write(encodeMessage({
        jsonrpc: "2.0",
        method: "textDocument/publishDiagnostics",
        params: {
          uri: msg.params.textDocument.uri,
          diagnostics: [{
            range: { start: { line: 0, character: 0 }, end: { line: 0, character: 4 } },
            severity: 2,
            source: "dmrun-lang",
            message: "测试诊断信息"
          }]
        }
      }));
    } else if (msg.method === "textDocument/hover") {
      process.stdout.write(encodeMessage({
        jsonrpc: "2.0",
        id: msg.id,
        result: { contents: { kind: "markdown", value: "\`\`\`dm\\n/world/New()\\n\`\`\`" } }
      }));
    } else if (msg.method === "textDocument/completion") {
      process.stdout.write(encodeMessage({
        jsonrpc: "2.0",
        id: msg.id,
        result: [{ label: "New", kind: 2, detail: "/world/New()" }]
      }));
    } else if (msg.method === "shutdown") {
      process.stdout.write(encodeMessage({ jsonrpc: "2.0", id: msg.id, result: null }));
    } else if (msg.method === "exit") {
      process.exit(0);
    }
  }
});
process.stdin.on("data", (chunk) => reader.push(chunk));
`
  );

  const receivedDiags = [];
  let diagResolve;
  const diagPromise = new Promise((r) => {
    diagResolve = r;
  });

  const client = new DmrunLspClient({
    command: process.execPath,
    args: [mockServerScript],
    workspaceRoot: tmpDir,
    changeDebounceMs: 0,
    onDiagnostics: (p) => {
      receivedDiags.push(p);
      diagResolve(p);
    }
  });

  const init = await client.start();
  assert.equal(init.serverInfo.name, "mock-dmrun-lsp");
  assert.equal(client.isRunning, true);

  const docUri = "file:///tmp/hello.dm";
  client.didOpen(docUri, "dm", 1, "/world/New()\n\tworld.log << \"hi\"\n");
  await diagPromise;
  assert.equal(receivedDiags.length, 1);
  assert.equal(receivedDiags[0].diagnostics[0].message, "测试诊断信息");

  const hover = await client.hover(docUri, 0, 2);
  assert.ok(hover.contents.value.includes("/world/New()"));

  const items = await client.completion(docUri, 0, 6, "/");
  assert.equal(items.length, 1);
  assert.equal(items[0].label, "New");

  await client.stop();
  assert.equal(client.isRunning, false);
});

await test("DmrunLspClient real live stdio handshake against compiled dmrun-lsp (examples/hello)", async () => {
  const lspBin = findLiveDmrunLsp();
  if (!lspBin) {
    console.log("        (skipped live binary check: no prebuilt dmrun-lsp binary found)");
    return;
  }

  const helloDir = path.join(repoRoot, "examples", "hello");
  const helloDme = path.join(helloDir, "hello.dme");
  const codeFiles = fs
    .readdirSync(path.join(helloDir, "code"))
    .filter((f) => f.endsWith(".dm"))
    .sort();
  assert.ok(codeFiles.length > 0, "examples/hello/code should have .dm files");
  const sampleDm = path.join(helloDir, "code", codeFiles[0]);
  const sampleUri = pathToFileURL(sampleDm).href;
  const sampleText = fs.readFileSync(sampleDm, "utf8");

  const client = new DmrunLspClient({
    command: lspBin,
    workspaceRoot: helloDir,
    dmePath: helloDme,
    changeDebounceMs: 0
  });

  const init = await client.start();
  assert.equal(init.serverInfo?.name, "dmrun-lsp");
  assert.equal(init.capabilities?.definitionProvider, true);
  assert.equal(init.capabilities?.hoverProvider, true);

  client.didOpen(sampleUri, "dm", 1, sampleText);
  const docSyms = await client.documentSymbol(sampleUri);
  assert.ok(Array.isArray(docSyms), "documentSymbol should return an array");

  const wsSyms = await client.workspaceSymbol("world");
  assert.ok(Array.isArray(wsSyms) && wsSyms.length > 0, "workspace/symbol('world') should return symbols");

  const completions = await client.completion(sampleUri, 0, 1, "/");
  assert.ok(Array.isArray(completions), "completion should return an array");

  await client.stop();
  assert.equal(client.currentState, "stopped");
});

fs.rmSync(tmpDir, { recursive: true, force: true });

console.log(`\nSummary: ${passed} passed, ${failed} failed.`);
if (failed > 0) {
  process.exit(1);
}
