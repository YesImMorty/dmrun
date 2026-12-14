import * as vscode from "vscode";
import * as fs from "fs";
import * as http from "http";
import * as https from "https";
import * as os from "os";
import * as path from "path";
import { execFile } from "child_process";
import {
  ClientState,
  DmrunLspClient,
  LspCompletionItem,
  LspDiagnostic,
  LspDocumentSymbol,
  LspLocation,
  LspRange,
  PublishDiagnosticsParams,
  TraceLevel
} from "./lspClient";

const DM_SELECTOR: vscode.DocumentFilter = { scheme: "file", language: "dm" };
const DM_EXTENSIONS = new Set([".dm", ".dme", ".dmf", ".dms"]);

interface HotReloadReport {
  ok?: boolean;
  error?: string;
  procs_reloaded?: number;
  assets_reloaded?: number;
  skin_reloaded?: boolean;
  i18n_reloaded?: boolean;
  reload_ms?: number;
  changed_files?: string[];
  recompiled_procs?: string[];
  warnings?: string[];
  needs_reboot?: string[];
  errors?: string[];
  diagnostics?: Array<{ file?: string; line?: number; column?: number; message?: string }>;
}

interface ReproEngineRun {
  engine: string;
  exit_code: number;
  timed_out?: boolean;
  elapsed_ms?: number;
  output?: string;
  stderr?: string;
}

interface ReproReport {
  source_kind?: string;
  match?: boolean;
  elapsed_ms?: number;
  runs?: ReproEngineRun[];
  diff?: string | null;
  error?: string;
}

interface HttpResponse {
  statusCode: number;
  body: string;
}

let activeClient: DmrunLspClient | null = null;
let outputChannel: vscode.OutputChannel | null = null;
let diffChannel: vscode.OutputChannel | null = null;
let diagnosticsCollection: vscode.DiagnosticCollection | null = null;
let statusBarItem: vscode.StatusBarItem | null = null;
let lastLspState: ClientState = "stopped";
let lastLspDetail = "";

export async function activate(context: vscode.ExtensionContext): Promise<void> {
  outputChannel = vscode.window.createOutputChannel("DMRun");
  diffChannel = vscode.window.createOutputChannel("DMRun Diff Lab");
  diagnosticsCollection = vscode.languages.createDiagnosticCollection("dmrun");

  statusBarItem = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Right, 100);
  statusBarItem.command = "dmrun.openStudio";
  updateStatusBar("stopped");
  statusBarItem.show();

  context.subscriptions.push(outputChannel, diffChannel, diagnosticsCollection, statusBarItem);

  // Register Language Feature Providers backed by dmrun-lsp.
  context.subscriptions.push(
    vscode.languages.registerCompletionItemProvider(
      DM_SELECTOR,
      {
        async provideCompletionItems(document, position, token, contextArg) {
          if (!activeClient?.isRunning) {
            return undefined;
          }
          try {
            const items = await activeClient.completion(
              document.uri.toString(),
              position.line,
              position.character,
              contextArg.triggerCharacter,
              token
            );
            return items.map(toVsCodeCompletionItem);
          } catch (err) {
            logError("completion", err);
            return undefined;
          }
        }
      },
      "/",
      ".",
      ":"
    ),

    vscode.languages.registerDefinitionProvider(DM_SELECTOR, {
      async provideDefinition(document, position, token) {
        if (!activeClient?.isRunning) {
          return undefined;
        }
        try {
          const res = await activeClient.definition(
            document.uri.toString(),
            position.line,
            position.character,
            token
          );
          if (!res) {
            return undefined;
          }
          return Array.isArray(res) ? res.map(toVsCodeLocation) : toVsCodeLocation(res);
        } catch (err) {
          logError("definition", err);
          return undefined;
        }
      }
    }),

    vscode.languages.registerHoverProvider(DM_SELECTOR, {
      async provideHover(document, position, token) {
        if (!activeClient?.isRunning) {
          return undefined;
        }
        try {
          const res = await activeClient.hover(
            document.uri.toString(),
            position.line,
            position.character,
            token
          );
          if (!res || !res.contents) {
            return undefined;
          }
          const markdownText =
            typeof res.contents === "string" ? res.contents : res.contents.value ?? "";
          if (!markdownText) {
            return undefined;
          }
          const md = new vscode.MarkdownString(markdownText);
          return new vscode.Hover(md, res.range ? toVsCodeRange(res.range) : undefined);
        } catch (err) {
          logError("hover", err);
          return undefined;
        }
      }
    }),

    vscode.languages.registerDocumentSymbolProvider(DM_SELECTOR, {
      async provideDocumentSymbols(document, token) {
        if (!activeClient?.isRunning) {
          return undefined;
        }
        try {
          const syms = await activeClient.documentSymbol(document.uri.toString(), token);
          return syms.map(toVsCodeDocumentSymbol);
        } catch (err) {
          logError("documentSymbol", err);
          return undefined;
        }
      }
    }),

    vscode.languages.registerWorkspaceSymbolProvider({
      async provideWorkspaceSymbols(query, token) {
        if (!activeClient?.isRunning) {
          return undefined;
        }
        try {
          const syms = await activeClient.workspaceSymbol(query, token);
          return syms.map(
            (s) =>
              new vscode.SymbolInformation(
                s.name,
                toVsCodeSymbolKind(s.kind),
                s.containerName ?? "",
                toVsCodeLocation(s.location)
              )
          );
        } catch (err) {
          logError("workspaceSymbol", err);
          return undefined;
        }
      }
    }),

    vscode.languages.registerInlayHintsProvider(DM_SELECTOR, {
      provideInlayHints(document, range) {
        const enabled = getConfig().get<boolean>("enableInlayHints", true);
        if (!enabled) {
          return [];
        }
        return computePreprocessorInlayHints(document, range);
      }
    })
  );

  // Document synchronization hooks.
  context.subscriptions.push(
    vscode.workspace.onDidOpenTextDocument((doc) => {
      if (isDmDocument(doc)) {
        activeClient?.didOpen(doc.uri.toString(), doc.languageId, doc.version, doc.getText());
      }
    }),
    vscode.workspace.onDidChangeTextDocument((event) => {
      if (isDmDocument(event.document) && event.contentChanges.length > 0) {
        activeClient?.didChange(
          event.document.uri.toString(),
          event.document.version,
          event.document.getText()
        );
      }
    }),
    vscode.workspace.onDidSaveTextDocument((doc) => {
      if (isDmDocument(doc)) {
        activeClient?.didSave(doc.uri.toString(), doc.getText());
      }
    }),
    vscode.workspace.onDidCloseTextDocument((doc) => {
      if (isDmDocument(doc)) {
        activeClient?.didClose(doc.uri.toString());
      }
    }),
    vscode.workspace.onDidChangeConfiguration((event) => {
      if (
        event.affectsConfiguration("dmrun.lspPath") ||
        event.affectsConfiguration("dmrun.dmePath") ||
        event.affectsConfiguration("dmrun.defines") ||
        event.affectsConfiguration("dmrun.trace.server")
      ) {
        void restartLanguageServer(false);
      } else if (
        event.affectsConfiguration("dmrun.studioUrl") ||
        event.affectsConfiguration("dmrun.serverAdminUrl")
      ) {
        updateStatusBar(lastLspState, lastLspDetail);
      }
    })
  );

  // Register DAP Debug Adapter Descriptor Factory & Configuration Provider for dmrun-dap.
  context.subscriptions.push(
    vscode.debug.registerDebugAdapterDescriptorFactory("dmrun", {
      createDebugAdapterDescriptor(_session) {
        const dapPath = resolveBinary(getConfig().get<string>("dapPath", ""), "dmrun-dap");
        if (!dapPath) {
          void vscode.window.showErrorMessage(
            "DMRun: Could not locate 'dmrun-dap'. Build with `cargo build --profile fast-release --manifest-path tools/dm-lsp/Cargo.toml` or set `dmrun.dapPath`."
          );
          return undefined;
        }
        log(`[dap] launching adapter: ${dapPath}`);
        return new vscode.DebugAdapterExecutable(dapPath, []);
      }
    }),

    vscode.debug.registerDebugConfigurationProvider("dmrun", {
      provideDebugConfigurations(folder) {
        const dmes = discoverWorkspaceDmes(folder ? [folder.uri.fsPath] : getWorkspaceRoots());
        const dme = dmes[0];
        const isTg = dme ? path.basename(dme).toLowerCase() === "tgstation.dme" : false;
        return [
          {
            type: "dmrun",
            request: "launch",
            name: "DMRun: Launch World",
            program: dme ?? "${workspaceFolder}/hello.dme",
            defines: isTg ? ["CBT"] : [],
            lenient: isTg,
            headless: false,
            httpPort: 8390,
            stopOnEntry: false
          }
        ];
      },

      resolveDebugConfiguration(folder, config) {
        const roots = folder ? [folder.uri.fsPath] : getWorkspaceRoots();
        if (!config.type && !config.request && !config.name) {
          const dmes = discoverWorkspaceDmes(roots);
          const primary = dmes[0];
          const isTg = primary ? path.basename(primary).toLowerCase() === "tgstation.dme" : false;
          config.type = "dmrun";
          config.request = "launch";
          config.name = "DMRun: Launch World";
          config.program = primary ?? "${workspaceFolder}/hello.dme";
          config.defines = isTg ? ["CBT"] : [];
          config.lenient = isTg;
          config.headless = false;
          config.httpPort = 8390;
        }
        if (!config.dmrunBin) {
          const bin = resolveBinary(getConfig().get<string>("binPath", ""), "dmrun");
          if (bin) {
            config.dmrunBin = bin;
          }
        }
        return config;
      }
    })
  );

  // Register Commands.
  context.subscriptions.push(
    vscode.commands.registerCommand("dmrun.openStudio", () => handleOpenStudio()),
    vscode.commands.registerCommand("dmrun.hotReload", () => handleHotReload()),
    vscode.commands.registerCommand("dmrun.diffSelectionVsByond", () =>
      handleDiffSelectionVsByond()
    ),
    vscode.commands.registerCommand("dmrun.runWorld", () => handleRunWorld()),
    vscode.commands.registerCommand("dmrun.restartLsp", () => restartLanguageServer(true))
  );

  // Start dmrun-lsp automatically on activation.
  await startLanguageServer(false);
}

export async function deactivate(): Promise<void> {
  if (activeClient) {
    const client = activeClient;
    activeClient = null;
    await client.stop();
  }
}

// ---------------------------------------------------------------------------
// Language Server Lifecycle
// ---------------------------------------------------------------------------

async function startLanguageServer(interactive: boolean): Promise<void> {
  const cfg = getConfig();
  const lspPath = resolveBinary(cfg.get<string>("lspPath", ""), "dmrun-lsp");
  if (!lspPath) {
    updateStatusBar("stopped", "dmrun-lsp not found");
    const msg =
      "DMRun: Could not locate 'dmrun-lsp'. Build it (`cargo build --profile fast-release -p dmrun-lsp`) or set `dmrun.lspPath`.";
    log(`[lsp] ${msg}`);
    if (interactive) {
      void vscode.window.showWarningMessage(msg);
    }
    return;
  }

  const roots = getWorkspaceRoots();
  const primaryRoot = roots[0];
  const configuredDme = expandPathVars(cfg.get<string>("dmePath", ""), primaryRoot);
  const configuredDefines = cfg.get<string[]>("defines", []) ?? [];
  const traceLevel = cfg.get<TraceLevel>("trace.server", "off") ?? "off";

  const workspaceFolders = (vscode.workspace.workspaceFolders ?? []).map((f) => ({
    uri: f.uri.toString(),
    name: f.name
  }));

  const client = new DmrunLspClient({
    command: lspPath,
    workspaceRoot: primaryRoot,
    workspaceFolders,
    dmePath: configuredDme || undefined,
    defines: configuredDefines,
    traceLevel,
    onLog: (line) => log(line),
    onDiagnostics: (params) => applyDiagnostics(params),
    onStateChange: (state, detail) => updateStatusBar(state, detail)
  });

  activeClient = client;

  try {
    await client.start();
    // Sync any already-open DM documents right after initialize/initialized.
    for (const doc of vscode.workspace.textDocuments) {
      if (isDmDocument(doc)) {
        client.didOpen(doc.uri.toString(), doc.languageId, doc.version, doc.getText());
      }
    }
    if (interactive) {
      void vscode.window.showInformationMessage(
        `DMRun: Language server started (${client.info?.name ?? "dmrun-lsp"} ${client.info?.version ?? ""}).`.trim()
      );
    }
  } catch (err) {
    const msg = err instanceof Error ? err.message : String(err);
    log(`[lsp] failed to start: ${msg}`);
    updateStatusBar("error", msg);
    if (interactive) {
      void vscode.window.showErrorMessage(`DMRun: Failed to start dmrun-lsp: ${msg}`);
    }
  }
}

async function restartLanguageServer(interactive: boolean): Promise<void> {
  diagnosticsCollection?.clear();
  if (activeClient) {
    const prev = activeClient;
    activeClient = null;
    await prev.stop();
  }
  await startLanguageServer(interactive);
}

// ---------------------------------------------------------------------------
// Command Handlers
// ---------------------------------------------------------------------------

async function handleOpenStudio(): Promise<void> {
  const studioUrl = normalizeBaseUrl(getConfig().get<string>("studioUrl", "http://127.0.0.1:8400"));
  const reachable = await probeUrl(studioUrl, 1200);
  if (reachable) {
    await vscode.env.openExternal(vscode.Uri.parse(studioUrl));
    return;
  }

  const choice = await vscode.window.showInformationMessage(
    `DMRun Studio is not responding at ${studioUrl}.`,
    "Launch dmrun studio in Terminal",
    "Open URL Anyway"
  );

  if (choice === "Open URL Anyway") {
    await vscode.env.openExternal(vscode.Uri.parse(studioUrl));
    return;
  }

  if (choice === "Launch dmrun studio in Terminal") {
    const dmrunBin = resolveBinary(getConfig().get<string>("binPath", ""), "dmrun") ?? "dmrun";
    const parsed = safeParseUrl(studioUrl);
    const portArg = parsed?.port ? ` --http ${parsed.port}` : "";
    const term = getOrCreateTerminal("DMRun Studio", getWorkspaceRoots()[0]);
    term.show(false);
    term.sendText(`${shellQuote(dmrunBin)} studio${portArg}`, true);
    void vscode.window.showInformationMessage(
      `DMRun Studio starting in terminal — open ${studioUrl} once ready.`
    );
  }
}

async function handleHotReload(): Promise<void> {
  const cfg = getConfig();
  const baseUrl = normalizeBaseUrl(
    cfg.get<string>("serverAdminUrl", "http://127.0.0.1:8380")
  );
  const token = (cfg.get<string>("adminToken", "") ?? "").trim();
  const editor = vscode.window.activeTextEditor;

  let relTarget: string | null = null;
  if (editor && editor.document.uri.scheme === "file") {
    const fsPath = editor.document.fileName;
    if (editor.document.isDirty) {
      await editor.document.save();
    }
    relTarget = computeGameRelativePath(fsPath);
  }

  const headers: Record<string, string> = {};
  if (token) {
    headers["Authorization"] = `Bearer ${token}`;
  }

  const endpoint = `${baseUrl}/admin/reload`;
  log(`[hot-reload] POST ${endpoint}${relTarget ? ` (path=${relTarget})` : " (full scan)"}`);

  try {
    let resp = await httpRequest(
      "POST",
      endpoint,
      relTarget ? JSON.stringify({ paths: [relTarget] }) : undefined,
      headers,
      15_000
    );

    let report = tryParseJson<HotReloadReport>(resp.body);

    // If the active file path is outside the running server's game root (e.g. symlink sandbox),
    // retry cleanly with a full server scan.
    if (
      relTarget &&
      report &&
      Array.isArray(report.errors) &&
      report.errors.some(
        (e) =>
          e.includes("invalid game-relative path") || e.includes("untracked reload path")
      )
    ) {
      log("[hot-reload] targeted path not tracked by server; retrying with full scan");
      resp = await httpRequest("POST", endpoint, undefined, headers, 15_000);
      report = tryParseJson<HotReloadReport>(resp.body);
    }

    if (resp.statusCode === 403) {
      void vscode.window.showErrorMessage(
        "DMRun Hot Reload forbidden (HTTP 403). Check `dmrun.adminToken` (DMRUN_ADMIN_TOKEN)."
      );
      return;
    }

    if (resp.statusCode === 404) {
      void vscode.window.showWarningMessage(
        "DMRun Hot Reload unavailable (HTTP 404). Start the server with `--hot-reload`."
      );
      return;
    }

    if (!report) {
      void vscode.window.showErrorMessage(
        `DMRun Hot Reload failed (HTTP ${resp.statusCode}): ${resp.body.slice(0, 200)}`
      );
      return;
    }

    const ms =
      typeof report.reload_ms === "number" ? `${report.reload_ms.toFixed(1)} ms` : "n/a";
    const procs = report.procs_reloaded ?? 0;
    const assets = report.assets_reloaded ?? 0;
    const errors = report.errors ?? [];
    const warnings = report.warnings ?? [];
    const needsReboot = report.needs_reboot ?? [];

    log(
      `[hot-reload] ok=${Boolean(report.ok)} procs=${procs} assets=${assets} latency=${ms}`
    );
    if (report.recompiled_procs?.length) {
      log(`[hot-reload] recompiled procs: ${report.recompiled_procs.join(", ")}`);
    }
    for (const w of warnings) {
      log(`[hot-reload warn] ${w}`);
    }
    for (const nr of needsReboot) {
      log(`[hot-reload reboot-needed] ${nr}`);
    }
    for (const e of errors) {
      log(`[hot-reload error] ${e}`);
    }

    if (report.ok === false || errors.length > 0) {
      outputChannel?.show(true);
      void vscode.window.showErrorMessage(
        `DMRun Hot Reload failed (${ms}): ${errors[0] ?? report.error ?? "see DMRun output"}`
      );
      return;
    }

    const parts = [`${procs} proc${procs === 1 ? "" : "s"}`];
    if (assets > 0) {
      parts.push(`${assets} asset${assets === 1 ? "" : "s"}`);
    }
    if (report.skin_reloaded) {
      parts.push("skin");
    }
    const suffix = needsReboot.length > 0 ? ` (${needsReboot.length} structural change requires reboot)` : "";
    void vscode.window.showInformationMessage(
      `DMRun Hot Reload: ${parts.join(", ")} in ${ms}${suffix}`
    );
  } catch (err) {
    const msg = err instanceof Error ? err.message : String(err);
    log(`[hot-reload] request error: ${msg}`);
    void vscode.window.showErrorMessage(
      `DMRun Hot Reload could not reach ${endpoint}: ${msg}`
    );
  }
}

async function handleDiffSelectionVsByond(): Promise<void> {
  const editor = vscode.window.activeTextEditor;
  if (!editor) {
    void vscode.window.showWarningMessage("DMRun Diff Lab: Open a DM file or select a DM snippet first.");
    return;
  }

  const selectionText = editor.selection.isEmpty ? "" : editor.document.getText(editor.selection).trim();
  const isSnippet = selectionText.length > 0;
  const targetInput = isSnippet ? selectionText : editor.document.fileName;

  if (!isSnippet && editor.document.isDirty) {
    await editor.document.save();
  }

  diffChannel?.clear();
  diffChannel?.show(true);
  diffChannel?.appendLine("=== DMRun vs BYOND 516 Diff Lab ===");
  diffChannel?.appendLine(
    isSnippet ? `Source: selection (${selectionText.length} chars)` : `Source: ${targetInput}`
  );

  const dmCli = findDmDevCli();
  if (dmCli) {
    diffChannel?.appendLine(`Runner: ${dmCli} repro <target> --vs-byond --json`);
    diffChannel?.appendLine("Running DMRun and BYOND 516...");
    try {
      const args = ["repro", targetInput, "--vs-byond", "--json"];
      const dmrunBin = resolveBinary(getConfig().get<string>("binPath", ""), "dmrun");
      if (dmrunBin) {
        args.push("--bin", dmrunBin);
      }
      const stdout = await execFileAsync(dmCli, args, path.dirname(dmCli), 45_000);
      const report = tryParseJson<ReproReport>(stdout);
      if (report) {
        renderReproReport(report);
        return;
      }
      diffChannel?.appendLine(stdout);
      return;
    } catch (err) {
      const execErr = err as Error & { stdout?: string; stderr?: string };
      // Custom `dm repro --vs-byond --json` CLI helper exits non-zero on semantic diff while still writing valid JSON to stdout.
      if (execErr.stdout) {
        const report = tryParseJson<ReproReport>(execErr.stdout);
        if (report) {
          renderReproReport(report);
          return;
        }
      }
      diffChannel?.appendLine(`CLI error: ${execErr.message}`);
      if (execErr.stderr) {
        diffChannel?.appendLine(execErr.stderr);
      }
    }
  }

  // Fallback: Studio `/api/v1/dev/repro` endpoint.
  const studioUrl = normalizeBaseUrl(getConfig().get<string>("studioUrl", "http://127.0.0.1:8400"));
  const endpoint = `${studioUrl}/api/v1/dev/repro`;
  diffChannel?.appendLine(`Runner: POST ${endpoint}`);
  const code = isSnippet ? selectionText : editor.document.getText();
  const headers: Record<string, string> = {};
  const token = (getConfig().get<string>("adminToken", "") ?? "").trim();
  if (token) {
    headers["Authorization"] = `Bearer ${token}`;
  }

  try {
    const resp = await httpRequest(
      "POST",
      endpoint,
      JSON.stringify({ code, vs_byond: true }),
      headers,
      45_000
    );
    const report = tryParseJson<ReproReport>(resp.body);
    if (report) {
      renderReproReport(report);
      return;
    }
    diffChannel?.appendLine(`HTTP ${resp.statusCode}: ${resp.body}`);
    void vscode.window.showErrorMessage(
      `DMRun Diff Lab failed (HTTP ${resp.statusCode}). Check DMRun Diff Lab output.`
    );
  } catch (err) {
    const msg = err instanceof Error ? err.message : String(err);
    diffChannel?.appendLine(`Error: ${msg}`);
    void vscode.window.showErrorMessage(
      `DMRun Diff Lab: DMRun Studio (${studioUrl}) is not reachable. Start 'dmrun studio' and retry.`
    );
  }
}

function renderReproReport(report: ReproReport): void {
  if (!diffChannel) {
    return;
  }
  const matched = Boolean(report.match);
  const totalMs = typeof report.elapsed_ms === "number" ? `${report.elapsed_ms} ms` : "n/a";
  diffChannel.appendLine("");
  diffChannel.appendLine(`Result: ${matched ? "MATCH (100% identical world.log)" : "DIFF DETECTED"} (${totalMs})`);
  diffChannel.appendLine("");

  for (const run of report.runs ?? []) {
    const status = run.timed_out ? "TIMEOUT" : `exit ${run.exit_code}`;
    const elapsed = typeof run.elapsed_ms === "number" ? `${run.elapsed_ms} ms` : "n/a";
    diffChannel.appendLine(`--- ${run.engine} (${status}, ${elapsed}) ---`);
    diffChannel.appendLine(run.output ? run.output : "(empty world.log)");
    if (run.stderr) {
      diffChannel.appendLine(`[stderr] ${run.stderr}`);
    }
    diffChannel.appendLine("");
  }

  if (report.diff) {
    diffChannel.appendLine("--- Unified Diff (BYOND vs DMRun) ---");
    diffChannel.appendLine(report.diff);
  } else if (report.error) {
    diffChannel.appendLine(`Error: ${report.error}`);
  }

  if (matched) {
    void vscode.window.showInformationMessage(`DMRun vs BYOND 516: MATCH (${totalMs})`);
  } else {
    void vscode.window.showWarningMessage(
      `DMRun vs BYOND 516: DIFF DETECTED (${totalMs}) — see 'DMRun Diff Lab' output.`
    );
  }
}

async function handleRunWorld(): Promise<void> {
  const roots = getWorkspaceRoots();
  const dmes = discoverWorkspaceDmes(roots);
  let targetDme: string | undefined;

  if (dmes.length === 0) {
    void vscode.window.showWarningMessage("DMRun: No .dme file found in the current workspace.");
    return;
  } else if (dmes.length === 1) {
    targetDme = dmes[0];
  } else {
    const picked = await vscode.window.showQuickPick(
      dmes.map((p) => ({
        label: path.basename(p),
        description: path.dirname(p),
        detail: p
      })),
      { placeHolder: "Select a .dme world to launch with DMRun (--lenient --hot-reload)" }
    );
    targetDme = picked?.detail;
  }

  if (!targetDme) {
    return;
  }

  const dmrunBin = resolveBinary(getConfig().get<string>("binPath", ""), "dmrun");
  if (!dmrunBin) {
    void vscode.window.showErrorMessage(
      "DMRun: Could not locate 'dmrun' binary. Build with `cargo build --profile fast-release -p dmrun` or set `dmrun.binPath`."
    );
    return;
  }

  const extraArgs: string[] = ["run", targetDme, "--lenient", "--hot-reload"];
  const configuredDefines = new Set<string>(getConfig().get<string[]>("defines", []) ?? []);
  const dmrunJsonDefines = readDmrunJsonDefines(path.dirname(targetDme));
  const isTg = path.basename(targetDme).toLowerCase() === "tgstation.dme";
  if (isTg && !configuredDefines.has("CBT") && !dmrunJsonDefines.has("CBT")) {
    configuredDefines.add("CBT");
  }
  for (const def of configuredDefines) {
    const trimmed = def.trim();
    if (trimmed) {
      extraArgs.push("-D", trimmed);
    }
  }

  const adminUrl = safeParseUrl(getConfig().get<string>("serverAdminUrl", "http://127.0.0.1:8380"));
  if (adminUrl?.port) {
    extraArgs.push("--http", adminUrl.port);
  }

  const term = getOrCreateTerminal("DMRun Server", path.dirname(targetDme));
  term.show(false);
  const cmdLine = [dmrunBin, ...extraArgs].map(shellQuote).join(" ");
  term.sendText(cmdLine, true);
}

// ---------------------------------------------------------------------------
// LSP <-> VS Code Mapping Helpers
// ---------------------------------------------------------------------------

function applyDiagnostics(params: PublishDiagnosticsParams): void {
  if (!diagnosticsCollection) {
    return;
  }
  const uri = vscode.Uri.parse(params.uri);
  const converted = params.diagnostics.map(toVsCodeDiagnostic);
  diagnosticsCollection.set(uri, converted);
}

function toVsCodeRange(range: LspRange): vscode.Range {
  return new vscode.Range(
    new vscode.Position(Math.max(0, range.start.line), Math.max(0, range.start.character)),
    new vscode.Position(Math.max(0, range.end.line), Math.max(0, range.end.character))
  );
}

function toVsCodeLocation(loc: LspLocation): vscode.Location {
  return new vscode.Location(vscode.Uri.parse(loc.uri), toVsCodeRange(loc.range));
}

function toVsCodeDiagnostic(d: LspDiagnostic): vscode.Diagnostic {
  const severity =
    typeof d.severity === "number" && d.severity >= 1 && d.severity <= 4
      ? ((d.severity - 1) as vscode.DiagnosticSeverity)
      : vscode.DiagnosticSeverity.Error;
  const diag = new vscode.Diagnostic(toVsCodeRange(d.range), d.message, severity);
  diag.source = d.source ?? "dmrun-lang";
  if (d.code !== undefined) {
    diag.code = d.code;
  }
  if (Array.isArray(d.relatedInformation) && d.relatedInformation.length > 0) {
    diag.relatedInformation = d.relatedInformation.map(
      (ri) => new vscode.DiagnosticRelatedInformation(toVsCodeLocation(ri.location), ri.message)
    );
  }
  return diag;
}

function toVsCodeCompletionItem(item: LspCompletionItem): vscode.CompletionItem {
  const kind =
    typeof item.kind === "number" && item.kind >= 1
      ? ((item.kind - 1) as vscode.CompletionItemKind)
      : undefined;
  const ci = new vscode.CompletionItem(item.label, kind);
  if (item.detail) {
    ci.detail = item.detail;
  }
  if (item.documentation) {
    ci.documentation =
      typeof item.documentation === "string"
        ? item.documentation
        : new vscode.MarkdownString(item.documentation.value);
  }
  if (item.insertText) {
    ci.insertText = item.insertText;
  }
  if (item.sortText) {
    ci.sortText = item.sortText;
  }
  if (item.filterText) {
    ci.filterText = item.filterText;
  }
  return ci;
}

function toVsCodeSymbolKind(lspKind: number): vscode.SymbolKind {
  return (Math.max(0, lspKind - 1) as vscode.SymbolKind);
}

function toVsCodeDocumentSymbol(sym: LspDocumentSymbol): vscode.DocumentSymbol {
  const range = toVsCodeRange(sym.range);
  let selRange = toVsCodeRange(sym.selectionRange);
  // VS Code requires selectionRange to be strictly contained within range.
  if (
    selRange.start.line < range.start.line ||
    selRange.end.line > range.end.line ||
    (selRange.start.line === range.start.line && selRange.start.character < range.start.character) ||
    (selRange.end.line === range.end.line && selRange.end.character > range.end.character)
  ) {
    selRange = range;
  }
  const out = new vscode.DocumentSymbol(
    sym.name,
    sym.detail ?? "",
    toVsCodeSymbolKind(sym.kind),
    range,
    selRange
  );
  if (Array.isArray(sym.children) && sym.children.length > 0) {
    out.children = sym.children.map(toVsCodeDocumentSymbol);
  }
  return out;
}

function computePreprocessorInlayHints(
  document: vscode.TextDocument,
  range: vscode.Range
): vscode.InlayHint[] {
  const hints: vscode.InlayHint[] = [];
  const stack: string[] = [];
  const maxLine = Math.min(document.lineCount - 1, range.end.line);

  for (let lineNum = 0; lineNum <= maxLine; lineNum++) {
    const text = document.lineAt(lineNum).text;
    const trimmed = text.trim();
    const ifMatch = /^#\s*(ifdef|ifndef|if)\s+(.+)$/.exec(trimmed);
    if (ifMatch) {
      const directive = ifMatch[1];
      const cond = ifMatch[2].replace(/\/\/.*$/, "").trim();
      stack.push(directive === "ifndef" ? `!${cond}` : cond);
      continue;
    }
    if (/^#\s*endif\b/.test(trimmed)) {
      const cond = stack.pop();
      if (cond && lineNum >= range.start.line && !trimmed.includes("//")) {
        const hint = new vscode.InlayHint(
          new vscode.Position(lineNum, text.length),
          ` // ${cond}`,
          vscode.InlayHintKind.Type
        );
        hint.paddingLeft = true;
        hints.push(hint);
      }
    }
  }
  return hints;
}

// ---------------------------------------------------------------------------
// Workspace, Binary & Network Utilities
// ---------------------------------------------------------------------------

function getConfig(): vscode.WorkspaceConfiguration {
  return vscode.workspace.getConfiguration("dmrun");
}

function getWorkspaceRoots(): string[] {
  return (vscode.workspace.workspaceFolders ?? []).map((f) => f.uri.fsPath);
}

function isDmDocument(doc: vscode.TextDocument): boolean {
  if (doc.uri.scheme !== "file") {
    return false;
  }
  if (doc.languageId === "dm") {
    return true;
  }
  return DM_EXTENSIONS.has(path.extname(doc.fileName).toLowerCase());
}

function expandPathVars(raw: string, workspaceRoot?: string): string {
  const trimmed = raw.trim();
  if (!trimmed) {
    return "";
  }
  let expanded = trimmed;
  if (workspaceRoot) {
    expanded = expanded.replace(/\$\{workspaceFolder\}/g, workspaceRoot);
  }
  if (expanded.startsWith("~/") || expanded === "~") {
    expanded = path.join(os.homedir(), expanded.slice(1));
  }
  return expanded;
}

function isExecutableFile(filePath: string): boolean {
  try {
    const stat = fs.statSync(filePath);
    if (!stat.isFile()) {
      return false;
    }
    if (process.platform === "win32") {
      return true;
    }
    fs.accessSync(filePath, fs.constants.X_OK);
    return true;
  } catch {
    return false;
  }
}

export function resolveBinary(configuredPath: string, binName: string): string | null {
  const roots = getWorkspaceRoots();
  const exeName = process.platform === "win32" && !binName.endsWith(".exe") ? `${binName}.exe` : binName;

  // 1. Explicit configuration path.
  const expanded = expandPathVars(configuredPath, roots[0]);
  if (expanded) {
    if (isExecutableFile(expanded)) {
      return expanded;
    }
    if (path.isAbsolute(expanded)) {
      return null;
    }
  }

  // 2. Auto-detect inside workspace roots (and sibling dmrun repo if opening an external DM game codebase).
  const candidateBases = new Set<string>();
  for (const root of roots) {
    candidateBases.add(root);
    const parent = path.dirname(root);
    candidateBases.add(parent);
    const siblingDmrun = path.join(parent, "dmrun");
    if (fs.existsSync(siblingDmrun)) {
      candidateBases.add(siblingDmrun);
    }
  }

  const relativeTargets = [
    path.join("target", "release", exeName),
    path.join("target", "fast-release", exeName),
    path.join("target", "dev-fast", exeName),
    path.join("target", "debug", exeName),
    path.join("server", "target", "release", exeName),
    path.join("server", "target", "fast-release", exeName),
    path.join("server", "target", "dev-fast", exeName),
    path.join("server", "target", "debug", exeName),
    path.join("tools", "dm-lsp", "target", "release", exeName),
    path.join("tools", "dm-lsp", "target", "fast-release", exeName),
    path.join("tools", "dm-lsp", "target", "dev-fast", exeName),
    path.join("tools", "dm-lsp", "target", "debug", exeName)
  ];

  for (const base of candidateBases) {
    for (const rel of relativeTargets) {
      const full = path.join(base, rel);
      if (isExecutableFile(full)) {
        return full;
      }
    }
  }

  // 3. Search $PATH.
  const envPath = process.env.PATH ?? "";
  for (const dir of envPath.split(path.delimiter)) {
    if (!dir) {
      continue;
    }
    const full = path.join(dir, exeName);
    if (isExecutableFile(full)) {
      return full;
    }
  }

  return null;
}

function findDmDevCli(): string | null {
  const roots = getWorkspaceRoots();
  for (const root of roots) {
    const candidates = [
      path.join(root, "dm"),
      path.join(path.dirname(root), "dmrun", "dm")
    ];
    for (const c of candidates) {
      if (isExecutableFile(c)) {
        return c;
      }
    }
  }
  return null;
}

function discoverWorkspaceDmes(roots: string[]): string[] {
  const found: string[] = [];
  const seen = new Set<string>();

  const addIfDme = (dir: string) => {
    try {
      for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
        if (entry.isFile() && entry.name.toLowerCase().endsWith(".dme")) {
          const full = path.join(dir, entry.name);
          if (!seen.has(full)) {
            seen.add(full);
            found.push(full);
          }
        }
      }
    } catch {
      // ignore unreadable directories
    }
  };

  for (const root of roots) {
    addIfDme(root);
    const helloDir = path.join(root, "examples", "hello");
    if (found.length === 0 && fs.existsSync(helloDir)) {
      addIfDme(helloDir);
    }
  }

  found.sort((a, b) => {
    const aTg = path.basename(a).toLowerCase() === "tgstation.dme" ? 0 : 1;
    const bTg = path.basename(b).toLowerCase() === "tgstation.dme" ? 0 : 1;
    return aTg - bTg || a.localeCompare(b);
  });

  return found;
}

function computeGameRelativePath(filePath: string): string | null {
  // Walk upwards up to 6 directories to find the nearest .dme game root.
  let dir = path.dirname(filePath);
  for (let depth = 0; depth < 6; depth++) {
    try {
      const entries = fs.readdirSync(dir);
      if (entries.some((name) => name.toLowerCase().endsWith(".dme"))) {
        const rel = path.relative(dir, filePath).split(path.sep).join("/");
        if (rel && !rel.startsWith("..")) {
          return rel;
        }
        break;
      }
    } catch {
      break;
    }
    const parent = path.dirname(dir);
    if (parent === dir) {
      break;
    }
    dir = parent;
  }

  // Fallback to workspace folder relative path.
  for (const root of getWorkspaceRoots()) {
    const rel = path.relative(root, filePath).split(path.sep).join("/");
    if (rel && !rel.startsWith("..") && !path.isAbsolute(rel)) {
      return rel;
    }
  }
  return null;
}

function readDmrunJsonDefines(dir: string): Set<string> {
  const out = new Set<string>();
  const cfgPath = path.join(dir, "dmrun.json");
  try {
    const parsed = JSON.parse(fs.readFileSync(cfgPath, "utf8")) as { defines?: unknown };
    if (Array.isArray(parsed.defines)) {
      for (const item of parsed.defines) {
        if (typeof item === "string") {
          out.add(item.split("=")[0].trim());
        }
      }
    }
  } catch {
    // optional file
  }
  return out;
}

function updateStatusBar(state: ClientState, detail?: string): void {
  lastLspState = state;
  lastLspDetail = detail ?? "";
  if (!statusBarItem) {
    return;
  }
  const studioUrl = normalizeBaseUrl(getConfig().get<string>("studioUrl", "http://127.0.0.1:8400"));
  const adminUrl = normalizeBaseUrl(
    getConfig().get<string>("serverAdminUrl", "http://127.0.0.1:8380")
  );
  const icon =
    state === "running"
      ? "$(rocket)"
      : state === "starting"
        ? "$(sync~spin)"
        : state === "error"
          ? "$(warning)"
          : "$(rocket)";
  statusBarItem.text = `${icon} DMRun Studio`;
  const lspSummary = detail ? `${state} (${detail})` : state;
  statusBarItem.tooltip = `Click to open DMRun Studio (${studioUrl})\nLSP: ${lspSummary}\nAdmin Reload: ${adminUrl}/admin/reload`;
}

function getOrCreateTerminal(name: string, cwd?: string): vscode.Terminal {
  const existing = vscode.window.terminals.find((t) => t.name === name);
  if (existing) {
    return existing;
  }
  return vscode.window.createTerminal({ name, cwd });
}

function normalizeBaseUrl(url: string): string {
  return url.trim().replace(/\/+$/, "") || "http://127.0.0.1:8400";
}

function safeParseUrl(raw: string): URL | null {
  try {
    return new URL(raw);
  } catch {
    return null;
  }
}

function shellQuote(arg: string): string {
  if (/^[A-Za-z0-9_./:=+-]+$/.test(arg)) {
    return arg;
  }
  return `'${arg.replace(/'/g, "'\\''")}'`;
}

function tryParseJson<T>(raw: string): T | null {
  try {
    return JSON.parse(raw) as T;
  } catch {
    return null;
  }
}

async function probeUrl(baseUrl: string, timeoutMs: number): Promise<boolean> {
  try {
    const res = await httpRequest("GET", `${baseUrl}/`, undefined, {}, timeoutMs);
    return res.statusCode > 0 && res.statusCode < 500;
  } catch {
    return false;
  }
}

function httpRequest(
  method: "GET" | "POST",
  rawUrl: string,
  body?: string,
  extraHeaders: Record<string, string> = {},
  timeoutMs = 10_000
): Promise<HttpResponse> {
  return new Promise<HttpResponse>((resolve, reject) => {
    const parsed = new URL(rawUrl);
    const transport = parsed.protocol === "https:" ? https : http;
    const headers: Record<string, string | number> = { ...extraHeaders };
    let bodyBuf: Buffer | undefined;
    if (body !== undefined) {
      bodyBuf = Buffer.from(body, "utf8");
      headers["Content-Type"] = "application/json; charset=utf-8";
      headers["Content-Length"] = bodyBuf.length;
    }

    const req = transport.request(
      {
        protocol: parsed.protocol,
        hostname: parsed.hostname,
        port: parsed.port || (parsed.protocol === "https:" ? 443 : 80),
        path: `${parsed.pathname}${parsed.search}`,
        method,
        headers,
        timeout: timeoutMs
      },
      (res) => {
        const chunks: Buffer[] = [];
        res.on("data", (chunk: Buffer) => chunks.push(chunk));
        res.on("end", () => {
          resolve({
            statusCode: res.statusCode ?? 0,
            body: Buffer.concat(chunks).toString("utf8")
          });
        });
      }
    );

    req.on("timeout", () => {
      req.destroy(new Error(`HTTP request timed out after ${timeoutMs}ms`));
    });
    req.on("error", reject);
    if (bodyBuf) {
      req.write(bodyBuf);
    }
    req.end();
  });
}

function execFileAsync(
  file: string,
  args: string[],
  cwd: string,
  timeoutMs: number
): Promise<string> {
  return new Promise<string>((resolve, reject) => {
    execFile(
      file,
      args,
      { cwd, timeout: timeoutMs, maxBuffer: 8 * 1024 * 1024 },
      (err, stdout, stderr) => {
        if (err) {
          const enriched = err as Error & { stdout?: string; stderr?: string };
          enriched.stdout = stdout;
          enriched.stderr = stderr;
          reject(enriched);
          return;
        }
        resolve(stdout);
      }
    );
  });
}

function log(message: string): void {
  outputChannel?.appendLine(message);
}

function logError(contextName: string, err: unknown): void {
  const msg = err instanceof Error ? err.message : String(err);
  log(`[lsp ${contextName} error] ${msg}`);
}
