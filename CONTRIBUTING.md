# Contributing to DMRun

Thank you for your interest in contributing to DMRun!

## Development Prerequisites

- **Rust** (stable toolchain; edition 2021 for server/workspace crates, edition 2024 for `native-client`)
- **Node.js 22.13+** (Node.js 24 LTS recommended) and **npm** (for `client/`, `studio/`, `services/cf-hub/`, and `tools/vscode-dmrun/`)
- **Python 3.10+** (for integration and differential test helpers)
- Optional:
  - **Nix** (`nix develop`) for a reproducible shell with `mold`, `lld`, `sccache`, `nodejs_22`, and `python3`
  - **BYOND 516 (`DreamMaker` / `DreamDaemon`)** for running the BYOND differential test suite (`tests/difftest.sh`)
  - **Linux GUI build deps** (`libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `libsoup-3.0-dev`, `libasound2-dev`) when building `native-client` with `--features webview,audio`

## Building & Testing

### 1. Rust Workspace (Server, Language, Protocol, Studio, LSP/DAP, Pack)

```sh
cargo test --workspace
```

For fast local iteration, use the `dev-fast` or `fast-release` profile:

```sh
cargo test --workspace --profile dev-fast
cargo build --profile fast-release -p dmrun
```

### 2. Native Desktop Client

```sh
cargo test --manifest-path native-client/Cargo.toml --no-default-features --lib --tests
```

### 3. Web Client (`client/`)

```sh
cd client
npm ci
npm run build
npm run build:native-shell
npm run build:launcher-web
npm test
```

### 4. Studio, Serverless Hub, and VS Code Extension

```sh
node studio/build.mjs && node --test studio/test/*.test.mjs
node --test services/cf-hub/test/hub.test.mjs
./client/node_modules/.bin/tsc -p services/cf-hub/tsconfig.json --noEmit
node --test hub/federation.test.mjs && node hub/validate-federation.mjs
(cd tools/vscode-dmrun && node build.mjs && node test/extension.test.mjs)
```

### 5. BYOND Differential Tests

BYOND semantics are the source of truth for DM language and built-in behavior. Every language or VM semantics fix should include a minimal differential test in `tests/diff/*.dme` whose `world.log` output matches `DreamMaker`/`DreamDaemon` line-for-line:

```sh
DM=/path/to/DreamMaker DD=/path/to/DreamDaemon bash tests/difftest.sh
```

## Pull Request Guidelines

- Keep code, comments, and commit messages in English.
- Add or update unit/differential tests for behavioral changes.
- Run the relevant test suites locally before opening a pull request.
- If you modify `client/src/` or `studio/src/`, rebuild the checked-in bundles (`npm run build:native-shell`, `npm run build:launcher-web`, `node studio/build.mjs`) when required by `native-client` or `cf-hub`.
- Do not commit secrets, tokens, private server addresses, or local scratch artifacts.
