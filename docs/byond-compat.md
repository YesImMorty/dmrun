# BYOND 516 Compatibility & Interoperability

DMRun's primary client protocol is HTTP/WebSocket (JSON delta & `DMRB` binary views), while also supporting three independent BYOND 516 interoperability modes.

## 1. Mixed Browser + Stock DreamSeeker Server

Enable the native BYOND 516 TCP listener alongside HTTP/WebSocket (`--byond-native` and `--byond-topic` may share the same port):

```sh
dmrun run path/to/world.dme --http 8380 --byond-native 8382 --byond-topic 8382
```

- Browser & `dmrun-client` users connect to `http://<host>:8380/`.
- Stock `DreamSeeker` clients connect to `byond://<host>:8382`.
- Optional `--byond-rsc <file.rsc>` reuses a DreamMaker-compiled resource archive.
- When the world sets `/client/authenticate = 1`, non-guest native connections verify against `hub.byond.com:6001` and fail closed on error.

## 2. Browser Bridge to Stock DreamDaemon (`dmrun bridge`)

`dmrun bridge` translates browser WebSocket/JSON sessions into native BYOND 516 connections to an unmodified `DreamDaemon` server:

```sh
# 1. Anonymous guest mode
dmrun bridge byond://<host>:<port> --guest --http 8384

# 2. Named mode (for servers with /client/authenticate = 0)
dmrun bridge byond://<host>:<port> --named --http 8384

# 3. Authenticated single-user credential (with optional Hub 0x001c challenge vars)
DMRUN_BYOND_KEY_ID=<id> DMRUN_BYOND_PWD_HASH=<hash> \
  dmrun bridge byond://<host>:<port> --auth /path/to/cred.bin --http 8384

# 4. Multi-user profile manifest (clients pass #bridge-ticket=<ticket>)
dmrun bridge byond://<host>:<port> --auth-profiles profiles.json --http 8384
```

- Upstream `client.preload_rsc` HTTP(S) bundles are cached locally before falling back to on-demand BYOND resource requests (or specify `--preload-rsc <url>`).
- Keep the bridge bound to loopback or a private network behind an HTTPS reverse proxy with WebSocket support.

## 3. Server-to-Server Topic & State Sync

- **`world.Export()` / `world.Topic()`**: `dmrun` supports outbound `world.Export("byond://host:port?query")` and inbound plaintext `0x0083`, encrypted `0x0015`, and HTTP `/byond-topic?query` when `--byond-topic` is enabled.
- **Explicit JSON State Relay (`dmrun sync`)**: Pair `DMRUN_SYNC_TOKEN=<token> dmrun sync --http 8392` with [`examples/sync/adapter.dm`](../examples/sync/adapter.dm) to synchronize explicit JSON state between independent DMRun and BYOND worlds.

## 4. Savefiles

- `/savefile` reads stock BYOND 516 binary `.sav` files directly in memory while leaving original binary files untouched.
- To migrate binary savefiles permanently to DMRun's tagged ExportText format, use [`tools/import-savefile.py`](../tools/import-savefile.py) or [`tools/migrate-savefiles.py`](../tools/migrate-savefiles.py) (which supports audit, verified backups, batch migration, and rollback).

## 5. Extensions & Built-in `rust-g`

- DMRun includes built-in Rust implementations for 95 `rust-g` 6.2.0 exports (`crates/dmrun-media/`).
- Set `DMRUN_RUSTG_EXTERNAL=1` to prefer an external library, or configure `DMRUN_EXTENSION_DIR` / `DMRUN_EXTENSION_GAME_DIR=1`.
- Out-of-process 32-bit and 64-bit BYONDAPI extension hosts (`DMRUN_EXTENSION_HOST` / `DMRUN_EXTENSION_HOST64`) can be built from [`tools/byondapi/`](../tools/byondapi/).

## 6. Compatibility Switches (`dmrun.json`)

Place an optional `dmrun.json` next to your `.dme` to tune compatibility flags or Rust native proc overrides:

```json
{
  "compat": {
    "byte_string_indices": true,
    "lenient_natives": false
  },
  "native_overrides": ["/proc/english_list"]
}
```

## 7. Known Boundaries

- `.dmm` map variable overrides support literal values (runtime DM map loaders run natively inside the VM).
- Some niche plane filter combinations and submap particle transformations fall back from GPU to Canvas or remain partial.
- External C/C++ extensions that rely on private BYOND process memory layouts cannot run directly inside DMRun.
