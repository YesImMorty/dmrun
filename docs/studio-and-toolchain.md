# DMRun Studio & Developer Toolchain

Beyond the core server and clients, DMRun ships a self-contained developer and operator toolchain backed by `dmrun-lang` (with zero DreamMaker or SpacemanDMM dependency).

## 1. DMRun Studio (`dmrun studio`)

DMRun Studio (`crates/dmrun-studio/`, `crates/dmrun-atelier/`, `studio/`) is a lightweight web control plane and asset workbench organized around three workflows:

- **Operator**: Manage server instances, Git sync & PR test-merges, round-end deploys, config file editing with diffs & automatic `.bak` backups, live SSE log streaming, and tick/memory metrics.
- **Developer**: Trigger hot reloads, inspect proc diagnostics, run live CPU profiling (exporting Chrome Trace JSON), and execute inline BYOND 516 differential comparisons.
- **Atelier**: Edit `.dmi` sprite sheets and animations, preview GAGS greyscale configurations, inspect `.dmm` map tiles and prefabs, and build or playtest rooms interactively in World Builder (layered painting, room selection, undo, reachability checks, isolated DM preview process, and standalone playtest ZIP export). Imported [DMM regions](dmm-edit.md) stay read-only until you choose where to merge an exported copy.

### Building & Launching Studio

```sh
# Build the Studio SPA bundle
node studio/build.mjs

# Start Studio locally
cargo run --release -p dmrun -- studio --bind 127.0.0.1 --port 8400
```

DMRun Studio is also embedded directly inside the native desktop client (`native-client/`) and can connect to either local workspaces or a remote authenticated `dmrun studio` instance.

### Prewarming and round-end updates

Run `dmrun prewarm world.dme` with the same working directory, DME path, defines, leniency and cache directory as the game. It validates or builds the parser cache and exits before VM creation. When `DMRUN_READY_WHEN` is configured, Studio also passes that rule to prewarm. Prewarm uses the same syntax and declaration checks as startup, including on cache hits. It cannot check the runtime object's type or whether the value will ever be reached. A disabled or unwritable cache causes a nonzero exit. A successful prewarm does not test maps, extensions or world startup. Run those checks on a separate test instance. The older `run --headless --fast --ticks 0` command executes world initialization and may write game data.

Use a matching Studio and runtime. **Deploy** prepares a candidate checkout, including enabled test merges. Parser overrides are passed through and cache-disabled instances skip prewarming. A failed prewarm blocks activation. A stopped instance in manual mode can inspect or cancel the candidate before **Start**. A running instance must drain safely before switching. Studio checks the new process while admission is closed. An unknown opening result or a change to recognized storage can prevent automatic rollback.

**Sync Git** directly updates a stopped checkout and may retain other clean merges when one pull request conflicts. Use Deploy for a separate candidate. After interruption, check for a surviving game before attempting recovery. Follow [Studio recovery](studio-recovery.md) for process identity, lock ownership, storage checks and manual verification. Rehearse both activation and recovery with disposable data.

When the overview loses its instance list, it replaces the previous counts with a reconnect screen. Studio uses sample data only when you choose the preview or open its files directly. An authentication failure still opens the unlock dialog.

### Build step

Some games need a project build before the DME compiles or runs, for example interface bundles or generated sources. Set `build_command` on the instance to an argument list, one argument per line in the settings form. Studio starts it without a shell, in the checkout, and resolves a relative program path that contains a directory against the checkout. The process starts with a minimal allowlisted host environment (excluding host secrets and `DMRUN_*` credentials) plus `DMRUN_STUDIO_INSTANCE`, `DMRUN_STUDIO_CHECKOUT`, `DMRUN_STUDIO_BUILD_STAGE` (`candidate` or `live`), `DMRUN_STUDIO_COMMIT`, `DMRUN_STUDIO_BRANCH` and `DMRUN_STUDIO_DME`. Output goes to the instance log as the `build` stream.

**Security warning:** Unlike sandboxed DM bytecode executed inside the DMRun VM, `build_command` runs unsandboxed native host code from the checkout (including any enabled pull-request test merges). Accordingly, changing `build_command` or `repo_url` always requires **Owner** (`manage_instances`) privileges, and when an instance has `build_command` configured, changing `branch` or adding/enabling/updating PR test merges also requires **Owner** privileges. Only configure `build_command` on repositories and branches you trust at the host OS level.

**Deploy** runs the command in the candidate after the branch and test merges and before prewarm. A nonzero exit, a timeout after 30 minutes or a modified tracked file stops the deployment with `build_failed` before any drain, like a failed prewarm. Before each launch Studio also runs it in the live checkout when the revision or the command changed since the last successful build there. Activation, **Start** after **Sync Git** and a restored previous revision therefore all start from outputs built from their own sources. A failed live build counts as a failed startup and reverts any tracked files newly dirtied by the hook so automatic rollback can restore the previous revision cleanly. The live build runs after the old world has stopped, so keep it incremental to keep round changes short. Hot-reload syncs do not run it.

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
