# DMRun 0.1.22 portable client on x86_64 NixOS

This optional package uses the release **Linux x86_64 portable .tar.gz** containing the desktop client, engine, WebView host and Studio assets. It works without enabling `nix-ld`. The existing source build and flake remain independent.

Run the commands below from the repository root to verify the release archive and configure the Nix store dynamic loader for the client, engine, and WebView host without modifying the original archive or system configuration.

The expression pins the versioned archive URL and SHA-256. To build and run it from the repository root without changing the system configuration, use

```sh
out=$(nix-build nix/portable-client.nix --no-out-link) && "$out/bin/dmrun-client"
```

With a local copy of the same release and the necessary nixpkgs dependencies already in the Nix store, run

```sh
out=$(nix-build nix/portable-client.nix --no-out-link --option substitute false \
  --argstr archive "$HOME/Downloads/dmrun-client-linux-x86_64.tar.gz") && "$out/bin/dmrun-client"
```

For the mainland China mirror, keep the same pinned hash and override the URL

```sh
out=$(nix-build nix/portable-client.nix --no-out-link \
  --argstr url https://dmrun.spacestation14cn.com/releases/v0.1.22/dmrun-client-linux-x86_64.tar.gz) && "$out/bin/dmrun-client"
```

The expression uses `<nixpkgs>` by default. You can also pass `pkgs` when importing it in a Nix configuration. A local archive takes precedence over the URL.

The build verifies the archive hash and the bundled checksum list before patching the interpreter and library paths of all three executables in the Nix store output. The original archive stays untouched. Its signature and checksums apply to the original bytes only. To update, rebuild with the corresponding release expression and archive. Use the public `bin/dmrun-client` entry point to keep the engine and Studio assets together.

Each build runs `test-portable-client.sh` without nix-ld environment overrides. It checks client startup, WebKit support and a clean-environment preview that blocks movement at a wall, removes the wall and moves through it. To repeat those checks, run `bash nix/test-portable-client.sh "$out"`. The graphical application requires a desktop session and working graphics drivers.
