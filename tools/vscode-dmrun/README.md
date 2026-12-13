# DMRun for VS Code / Cursor / VSCodium / Windsurf

Zero-bloat DreamMaker (`.dm`, `.dme`, `.dmf`, `.dms`) IDE extension powered directly by DMRun's native Rust toolchain (`dmrun-lsp`, `dmrun-dap`, `/admin/reload`, `./dm repro`, and DMRun Studio).

## Features

- **Full DM Syntax Highlighting & Language Rules**: Type paths (`/obj/machinery/...`), `proc`/`verb`/`var` declarations, `#define`/`#ifdef`/`#include` preprocessor directives, string interpolation `"[expr]"`, text macros (`\the`, `\improper`), comments, and smart indentation.
- **Native Stdio LSP Client (`dmrun-lsp`)**: Zero `node_modules` bloat — real-time diagnostics, go-to-definition, hover docs, path/member completion (`/`, `.`, `:`), document outline, and workspace symbols.
- **Integrated Debugger (`dmrun-dap`)**: Press `F5` with auto-generated `.dme` launch configs, source-line breakpoint binding, stack trace inspection, and live runtime expression evaluation.
- **One-Key Hot Reload (`Ctrl+Alt+R` / `Cmd+Alt+R`)**: Sends `POST <serverAdminUrl>/admin/reload` for the active file (with automatic fallback to full scan) and reports latency + recompiled proc count.
- **BYOND 516 Diff Lab (`Ctrl+Alt+B` / `Cmd+Alt+B`)**: Runs the selected snippet or active file through `./dm repro --vs-byond --json` (or Studio `/api/v1/dev/repro`) and prints side-by-side DMRun vs BYOND 516 results.
- **DMRun Studio Shortcut (`Ctrl+Alt+S` / `Cmd+Alt+S`) & Status Bar**: Opens DMRun Studio directly or launches `dmrun studio` in an integrated terminal.

## Quick Build & Local Install

```sh
node tools/vscode-dmrun/build.mjs
bash tools/vscode-dmrun/install-local.sh        # auto-detects VS Code / Cursor / VSCodium / Windsurf
```

Then run **Developer: Reload Window** in your editor.

## Tests

```sh
node tools/vscode-dmrun/test/extension.test.mjs
```
