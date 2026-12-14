# Per-Role Service Staging & Rollback (`ops/dmrun-stage-bin.sh`)

[`ops/dmrun-stage-bin.sh`](../ops/dmrun-stage-bin.sh) and [`ops/role-release.py`](../ops/role-release.py) provide isolated, per-instance binary and static asset staging for self-managed Linux deployments (`game`, `hub`, and `verify` roles).

The tool does not talk to `systemd`, does not adopt already-running services, and never overwrites an existing shared symlink. Every start, activation, and rollback for a managed instance must go through this wrapper so directory locks and transaction state stay consistent.

## Layout & Isolation

Each instance lives under `<ROOT>/roles/<ROLE>/<INSTANCE>/` with:

- `releases/<TAG>/` — immutable, read-only staged release containing `dmrun`, `client/`, `settings.json`, `manifest.json`, and an optional `probe.dme`.
- `current` / `previous` — relative symlinks pointing to verified releases under the same instance.
- `transaction.json` — temporary state written during switch, startup, opening, or storage-review transitions.

Requirements:

- `<ROOT>` must already exist, be owned by the service user, and not be group- or world-writable.
- Use a local filesystem supporting `flock`, atomic `rename`, directory `fsync`, and Linux `user.*` extended attributes (`user.dmrun.role_review` guards worktrees after interrupted launches).
- `stage`, `verify`, `activate`, and `rollback` execute the candidate binary inside a loopback-only network namespace (`lo` only). Requires Python 3.11+, GNU `readelf`, and Linux `/proc`.

## Staging, Verification & Activation

Run in an isolated loopback-only network namespace with no production credentials or player data:

```bash
export ROOT BIN ASSETS TAG VERSION COMMIT
mkdir -m 700 "$ROOT"
unshare -Urn bash -ec '
  ip link set lo up
  release=(ops/dmrun-stage-bin.sh --root "$ROOT" --role game --instance rehearsal)
  "${release[@]}" stage --tag "$TAG" --version "$VERSION" --commit "$COMMIT" \
    --binary "$BIN" --assets "$ASSETS" --protocol-min 1 --protocol-max 1
  "${release[@]}" verify "$TAG"
  "${release[@]}" activate "$TAG"
  "${release[@]}" status
'
```

| Role | `--assets` contents | Optional `--settings` JSON defaults | Verification checks |
| --- | --- | --- | --- |
| `game` | Built web client with non-empty `index.html` | `{"http":8380,"world":"world.dme","lenient":false,"defines":[]}` | Prewarm parse, 3 advancing ticks, closed-then-open admission handshake |
| `verify` | Directory containing [`auth.dme`](../hub/byond-auth/auth.dme) | `{"http":8386,"native":8382}` | Email-mode startup, HTTP + BYOND native listener ownership, advancing ticks |
| `hub` | Static site output with non-empty `index.html` | `{"http":8385,"native":8382}` | Isolated SQLite DB boot, protocol & directory endpoints |

`activate` verifies the release, updates `previous` and `current`, and runs a second verification through `current` before clearing the transaction. It only switches the active release pointer; it does not start the persistent service.

## Running & Recovery

Launch a staged instance in the foreground against a dedicated, service-owned work directory:

```sh
ops/dmrun-stage-bin.sh --root "$ROOT" --role game --instance rehearsal run --work "$WORK"
```

- **Worktree locking**: `run --work` holds an exclusive `flock` on the work directory and shared locks on its ancestors (coordinated with DMRun Studio on Linux) and passes those descriptors to the persistent child process.
- **Controlled opening**: Managed `game` and `verify` launches start with admission closed over `dmrun-deploy-v1`, verify PID/listener ownership and 3 clean ticks, and only then open admission.
- **Interrupted transactions**: Run `status` first. For `switch`, run `recover` to restore the previous verified pointer. For `starting`, `opening`, or `storage-review`, confirm the old process has exited and verify save/data compatibility offline before running `acknowledge <TAG> --reviewed-process-and-storage`.
- **Rollback**: When the service is stopped and data is compatible with the prior version, run `rollback` inside a loopback namespace to re-verify and switch back to `previous`.

## Automated Self-Test

```bash
unshare -Urn bash -ec 'ip link set lo up; python3 -B tests/role-release.py "$1"' _ "$BIN"
```
