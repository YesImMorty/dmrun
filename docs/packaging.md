# Packaging & Distribution Guide

DMRun provides scripts and workflows for packaging both the standalone server and the cross-platform native desktop client.

## 1. Portable Server Bundles

### Linux (`dmrun-linux-x86_64.tar.gz`)

```sh
DMRUN_PACKAGE_FEATURES=jemalloc,jit bash tools/package-linux.sh dist/dmrun-linux-x86_64.tar.gz
```

Or pass an already-built binary as the second argument:

```sh
bash tools/package-linux.sh dist/dmrun-linux-x86_64.tar.gz target/release/dmrun
```

Extract and run against any `.dme` world:

```sh
mkdir -p ./dmrun-server && tar -xzf dist/dmrun-linux-x86_64.tar.gz -C ./dmrun-server
./dmrun-server/dmrun run /path/to/world.dme --http 8380
```

### Windows (`dmrun-windows-x86_64.zip`)

```powershell
powershell -NoProfile -ExecutionPolicy RemoteSigned -File tools/package-windows.ps1 -OutZip dist\dmrun-windows-x86_64.zip
```

Keep `dmrun.exe` and the sibling `client\` directory together after extracting.

## 2. Native Desktop Client (`dmrun-client`)

Before building `native-client`, build the embedded frontend bundles once:

```sh
(cd client && npm ci && npm run build:native-shell && npm run build:launcher-web)
node studio/build.mjs
```

### Linux Packages (`.tar.gz`, `.run`, `.deb`, `.rpm`, AppImage)

Required development headers on Debian/Ubuntu:

```sh
sudo apt-get install -y pkg-config libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev libasound2-dev patchelf
```

Package portable archive and installers:

```sh
bash tools/package-client-linux.sh \
  --out dist/client-linux \
  --profile release \
  --features audio,webview \
  --build-engine

bash tools/build-installer-linux.sh \
  --formats run,deb,rpm,tar \
  --source dist/client-linux/dmrun-client-linux-x86_64 \
  --out dist/installers
```

### Nix Flake (Linux)

```sh
nix build .#dmrun-client
nix run .#dmrun-client
```

See [`nix/client.nix`](../nix/client.nix) and [`flake.nix`](../flake.nix) for package inputs and runtime library wrapping.

### Windows Packages (Portable `.zip` + NSIS `.exe` Installer)

Run on Windows with MSVC toolchain and NSIS (`makensis.exe`):

```powershell
.\tools\package-client-windows.ps1 `
  -OutDir dist\client-windows `
  -Profile release `
  -BuildEngine `
  -BuildInstaller `
  -InstallerOutDir dist\installers `
  -DeltaOutDir dist\installers
```

## 3. Custom Community Presets (`launcher-presets.json`)

Communities distributing a customized desktop bundle can pass `--presets-file` / `-PresetsFile` pointing to a JSON manifest modeled on [`native-client/launcher-presets.example.json`](../native-client/launcher-presets.example.json). Presets seed custom branding, directory mirrors, default favorites, and community SSO providers on first launch while preserving subsequent user edits.

## 4. Incremental Binary Delta Patches (`.dmrpatch`)

The `dmrun-delta` binary inside `native-client/` computes compact binary delta patches between releases so the auto-updater downloads only changed bytes and verifies SHA-256 checksums before swapping binaries. Automated GitHub Release packaging and delta generation are configured in [`.github/workflows/release-client.yml`](../.github/workflows/release-client.yml).
