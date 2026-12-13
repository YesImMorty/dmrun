# DMRun Studio & Developer Toolchain

Beyond the core server and clients, DMRun ships a self-contained developer and operator toolchain backed by `dmrun-lang` (with zero DreamMaker or SpacemanDMM dependency).

## 1. DMRun Studio (`dmrun studio`)

DMRun Studio (`crates/dmrun-studio/`, `crates/dmrun-atelier/`, `studio/`) is a lightweight web control plane and asset workbench organized around three workflows:

- **Operator**: Manage server instances, Git sync & PR test-merges, round-end deploys, config file editing with diffs & automatic `.bak` backups, live SSE log streaming, and tick/memory metrics.
- **Developer**: Trigger hot reloads, inspect proc diagnostics, run live CPU profiling (exporting Chrome Trace JSON), and execute inline BYOND 516 differential comparisons.
- **Atelier**: Edit `.dmi` sprite sheets and animations, preview GAGS greyscale configurations, and inspect `.dmm` map tiles and prefabs.

### Building & Launching Studio

```sh
# Build the Studio SPA bundle
node studio/build.mjs

# Start Studio locally
cargo run --release -p dmrun -- studio --bind 127.0.0.1 --port 8400
```

DMRun Studio is also embedded directly inside the native desktop client (`native-client/`) and can connect to either local workspaces or a remote authenticated `dmrun studio` instance.

## 2. DreamMaker Language Server & Debugger (`tools/dm-lsp/`)

- **`dmrun-lsp`**: Stdio JSON-RPC Language Server providing diagnostics, hover info, go-to-definition, document/workspace symbols, completions, and inlay hints directly from `dmrun-lang`.
- **`dmrun-dap`**: Debug Adapter Protocol server supporting breakpoints, proc tracing, and headless or interactive world launch.

Build both binaries:

```sh
cargo build --release -p dmrun-lsp
```

## 3. VS Code Extension (`tools/vscode-dmrun/`)

Provides DreamMaker syntax highlighting (`.dm`, `.dme`, `.dmf`, `.dms`), `dmrun-lsp` / `dmrun-dap` integration, one-key hot reload, BYOND diff commands, and DMRun Studio integration.

```sh
cd tools/vscode-dmrun
node build.mjs
node test/extension.test.mjs
```

See [`tools/vscode-dmrun/README.md`](../tools/vscode-dmrun/README.md) for local installation instructions.

## 4. Portable World Bundler (`tools/dm-pack/`)

`dmrun-pack` packages a `.dme` project and its resolved resources into a deterministic, content-addressed `.dmrunpkg` bundle and inspects stock BYOND `.rsc` archives:

```sh
cargo build --release -p dmrun-pack
./target/release/dmrun-pack --help
```
