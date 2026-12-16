# Desktop release checks

After metadata validation, the [desktop release workflow](../.github/workflows/release-client.yml)
starts [CI](../.github/workflows/ci.yml) and frontend preparation in parallel.
Windows and Linux package the same frontend artifact. Final assembly requires
successful CI, both packages and the trusted job when enabled. It checks the
combined SHA-256 manifest before publication.

## Windows and Linux coverage

| Gate | Both hosts | Additional coverage |
| --- | --- | --- |
| Shared client core | Run native tests, build a `wasm32-unknown-unknown` module and [exercise its exports in Node](../crates/dmrun-client-core/tests/wasm-smoke.mjs). | Linux also tests the crate in the locked workspace. |
| Server and tools | Test `dmrun-lang`, `dmrun-pack`, server, core and Studio libraries, managed reboot, world snapshots and Atelier preview. | Windows runs MSVC and Job Object tests. Linux runs the full workspace, deployment, isolated loopback and JIT checks. |
| Web and Studio | Type-check and build the client, native shell, web launcher and Studio. Run client and Studio tests, including browser fixtures. | Linux checks committed bundles, services, layouts and the editor extension. |
| Native client | Test the headless library, protocol, prediction and live views against the local server. Validate WGSL and round-trip both delta codecs. | Release builds enable audio and WebView. Discrete GPU qualification runs on the trusted Linux host. |

CI and release builds set `NODE_OPTIONS=--max-old-space-size=2048` per Node
process and `DMRUN_TEST_CONCURRENCY=2` so client and Studio tests stay bounded
while Cargo uses all available runner cores. Windows CI splits server/Studio and
native-client checks across parallel 4-core runners with Windows Defender
exclusions and `lld-link` when available.

## Local and pull request checks

Use a clean disposable Linux checkout, stable Rust, Node 24, npm, Python 3.11
or newer, Git, Bash, GNU coreutils, binutils, diffutils, util-linux, iproute2
and Chrome or Chromium. Set `DMRUN_CHROMIUM` if the browser is outside PATH.
Use an executable temporary filesystem with room for at least five extra
copies of the server binary. Keep player directories, credentials and live
service configuration outside this environment.

Run these from the repository root. The server checks and JIT build share
the Cargo executable path, so run them sequentially in a single checkout.

```sh
npm ci --prefix client
export NODE_OPTIONS=--max-old-space-size=2048
export DMRUN_PROFILE=dev-fast
bash tests/release-gates.sh
bash tools/release-check.sh web
bash tests/check.sh --json="$PWD/check.json"
unshare -Urn bash -ec 'ip link set lo up && exec bash tools/release-check.sh isolated'
bash tools/release-check.sh native
bash tools/release-check.sh jit
```

* **Runtime** runs the locked Rust workspace, protocol and transport tests,
  shutdown, deployment and Studio rollback fixtures, migration self-test and
  savefile suite with the just-built engine. It reports `byond_oracle` as
  `not_run` when the pair is unavailable. `attempted` only records detection.
  Check each phase for actual success. A missing oracle is visible in CI.
  On Linux the full deployment phase always checks Studio parser prewarm with
  separate candidate and live paths (`--cache`). Ordinary CI needs no mount
  namespace for that case. To also test projected paths locally, set
  `DMRUN_STUDIO_PREWARM_BWRAP` to an absolute trusted Bubblewrap executable
  for `tests/check.sh`. See [Studio recovery](studio-recovery.md).
* **Loopback** requires a network namespace containing only `lo` and Linux
  `/proc`. Hosted CI creates the namespace with sudo and drops privileges
  before running the benchmark and role release tests. The fixtures exercise
  cold and warm starts, four clients, 5,000 timers, staging, failed activation,
  rollback and interrupted health acknowledgement. A separate
  [controller recovery](studio-recovery.md) fixture stops only its synthetic
  Studio process and checks blocked duplicate starts, player reconnects and
  manual recovery with a real world. The benchmark fails above
  40% ordinary tick overruns or 2,500 ms p95 initial command latency.
  These generous limits catch severe regressions on shared runners.
  Establish production performance targets separately on representative maps.
  The isolated phase explicitly runs the normally ignored equipment decoder
  and browser replay. It requires exactly one Rust test to pass. With all
  five historic screenshots available it compares the original samples.
  If none are present, the default `auto` mode reports that omission and
  checks the independent [BYOND icon samples](../tests/native/reverse-equipment/icon-reference.dme)
  instead. A partial or unreadable archive fails. Set
  `DMRUN_EQUIPMENT_REFERENCE=stock` to require the screenshots, or explicitly
  choose `icons` to check only the 84 samples across two actors and seven
  stages. Those samples do not verify window layout or every screen pixel.
  The same isolated job builds the Web client and Studio, drives keyboard,
  portrait and alpha-picking fixtures, and runs the
  [Studio world editor](studio-and-toolchain.md#1-dmrun-studio-dmrun-studio) through the real Studio endpoint.
  Its exported ZIP must start as a standalone game. A cold and warm entry
  sample checks real command replies, painted maps and named controls.
  The gate forces `DMRUN_TIMING_ONLY=0` so an inherited benchmark setting
  cannot skip the interaction and accessibility checks.
* **Web** compares every file in `client/dist/launcher-web`,
  `client/dist/native-shell` and `studio/dist` against builds in empty
  directories. CI also verifies Git tracks the output. To investigate drift,
  run `bash tools/release-check.sh assets`. Regenerate with
  `npm --prefix client run build:native-shell`,
  `npm --prefix client run build:launcher-web` and `node studio/build.mjs`.
  Review missing files, obsolete chunks and any reused icon before committing.
  The job covers TypeScript, browser layouts, Studio reconnects, CF Hub, the
  editor extension and federation registry validation. It also exercises
  the embedded editor, native command bar and muted WebAudio recovery. Set both
  `GLSLANG_VALIDATOR` and `NAGA` to compiler paths to include the optional
  offline Web shader compilation test. Native shader checks run independently.
* **Cross-client checks** use the shared launcher address corpus and
  `tests/native/live_qa_world`. A real server drives the Web DMRB decoder,
  lobby join, HUD click and incremental view reconstruction. Headless native
  tests compare binary and JSON updates, run prediction and validate shaders.
  The native WGSL check requires exactly one passing Naga validation test.
  The release GPU test plays through the same world on the native client.
* **JIT** compares fixture output in AST, bytecode and Cranelift modes. It
  requires positive compiled and executed JIT counters plus the bailout test.

## Game browser resources

A server answering a readiness probe may still be missing the files sent
to a particular player on login. Run this check on the assembled game
directory before opening it to players. The `web` and `assets` jobs test
the checker on disposable fixtures. They do not have the game's files.

```sh
python3 -I -B tools/check-browser-assets.py "$BUILT_GAME" \
    --spec ops/browser-assets.example.json --write-manifest "$NEW_MANIFEST"
python3 -I -B tools/check-browser-assets.py "$STAGED_GAME" \
    --spec ops/browser-assets.example.json --against "$NEW_MANIFEST"
```

[`ops/browser-assets.example.json`](../ops/browser-assets.example.json) provides an
example spec covering TGUI bundles, stylesheets, and icon fonts (including `tgfont`).
Build all required UI and font targets in an isolated game copy, keep the manifest
outside the game tree with trusted release materials, and stage the exact outputs that
were checked (rebuilding can change asset bytes). Adapt the spec to match your game
and version. The checker validates presence, non-emptiness, regular files (no symlinks
or Git LFS pointers), font headers, and SHA-256 digests; it does not fetch assets,
rebuild the game, alter live data, or perform a full browser decode.

## Provision the trusted job

1. Prepare a disposable Linux x86-64 runner with the tools above, working
   32-bit runtime dependencies, bubblewrap with network and PID namespaces,
   and a hardware discrete GPU with a working headless wgpu backend. Keep
   the SDK and its libraries accessible outside `/tmp` and the runner home.
   Several differential worlds mask those directories. Use an isolated test
   host with no production access.
2. Provision an authorized **BYOND 516.1689** DreamMaker and DreamDaemon pair
   and the **32-bit x86 Linux rust-g 6.2.0** shared library. Set `DM`, `DD`
   and `RUST_G_LIB` in the runner service environment to absolute file paths.
   Verify the library provenance when provisioning it. Preflight checks the
   ELF architecture. Runtime comparisons exercise the extension functions.
   The repository does not download or redistribute the SDK.
3. From a fresh checkout run the commands below. Preflight checks the SDK
   versions, extension architecture and required fixture assets. It rejects
   cached `tests/diff/out/*.byond.*` results. Use another clean checkout
   for each qualification. Keep any failed run diagnostics for investigation.

   ```sh
   bash tools/release-check.sh stock-preflight
   npm ci --prefix client
   bash tools/release-check.sh stock
   bash tools/release-check.sh gpu
   ```

   Stock qualification requires a full run including the workspace,
   differential worlds, generated savefile corpus, bridge guest and named
   sessions, world endpoints and rust-g cave, noise and sound comparisons.
   The stock command clears any inherited Studio helper override for this
   full run. After it passes, the command separately requires the Linux
   `--projected` Studio test using `bwrap` resolved from the trusted runner's
   PATH. It checks natural reboots and fallback for stale, damaged and
   missing cache images. The earlier deployment log can therefore say
   projection was skipped in that phase. A failed projection still blocks
   qualification.
   GPU qualification sets `DMRUN_QA_GPU=1` and `DMRUN_QA_REQUIRE_SERVER=1`
   and checks completion of all ten player journey stages plus render tests.
4. Restrict the runner group to the approved release workflow. Protect the
   default branch and version tags, require review on the `dmrun-release`
   environment, and restrict its allowed refs. Keep untrusted pull requests
   off this host. Register the `dmrun-release-516` label alongside
   `self-hosted`, `linux` and `x64`. Set the repository variable
   `DMRUN_RELEASE_RUNNER_READY=1` only after provisioning, and clear it when
   the runner becomes unavailable. For a new build, `publish_release=true`
   and `DMRUN_RELEASE_RUNNER_READY=1` together require the self-hosted
   `trusted` job. Otherwise the workflow skips it. Hosted checks alone
   provide no evidence of stock SDK or discrete GPU qualification.

## Linux update rehearsal

For changes to the Linux updater, self-extracting installer or manifest
signer, run the [offline integration test](../tests/linux-update/check.sh)
in a disposable x86_64 Linux checkout. In addition to the tools above, the
test uses Bubblewrap with private PID namespaces, tar, gzip, flock and cached
native-client Cargo dependencies. Use the repository's Node 24 toolchain.

```sh
unshare -Urn bash -ec 'ip link set lo up && exec bash tests/linux-update/check.sh'
```

The driver signs synthetic releases with a temporary test key, serves them
on loopback and exercises a disposable user install. It covers invalid
updates, failed launches and installation recovery. This is a separate
manual gate. Also verify the packaged executable and its published digest,
the actual signing chain and platform UI before distribution. Read the
[recovery limits](packaging.md#updating-an-existing-linux-installation)
before testing rollback.

## Draft and channel checks

The metadata step in [client_release.py](../tools/client_release.py) reads
`[package].version` from the client Cargo manifest. Publishing is restricted
to the default branch or its matching version tag. On an approved branch
dispatch, the publisher can create a missing tag at the tested commit. A
deleted tag from a tag-triggered run is never recreated. Both lightweight
and annotated tags must resolve to that commit. The publisher checks again
before upload and publication. Protect tags and limit release editing to
trusted maintainers. Separate API calls cannot prevent an external editor
from changing a tag or release between checks.

The Windows CI jobs run the managed Studio reboot, world snapshot, Atelier
playtest, and native client suites on Windows runners (and gate publication).
The native Windows workflow is the place to confirm MSVC, OS process and file
lock behavior. Cross-compiling a GNU executable and exercising it under Wine is
additional coverage.

The final job requires the two portable archives and four installer or
package files. It verifies the file list and SHA-256 manifest. On every
release, including the first or a full-download-only build, it reads the
actual client entries inside both portable archives. Windows requires
one nonempty regular `dmrun-client.exe` at the ZIP root. Linux requires
one nonempty regular `bin/dmrun-client` with owner execute permission.
The Windows ZIP may have only DOS attributes. The final job also checks
each archive's version, platform, binary size and complete file inventory
against the bytes it will publish. The inner checksums cover `manifest.json`
and every payload file. Linux packaging regenerates both inventories after
ELF edits and overlays. Run `bash tests/linux-installer-checksums.sh` for the
offline installer fixture with `patchelf`, a C compiler, GNU archive tools
and, for RPM coverage, `rpmbuild`, `rpm2cpio` and `cpio`.

Each optional
delta must have its matching JSON sidecar. The verifier checks the DMRP0001
header, lengths, codec, manifest fields and target hash against the
corresponding executable inside the new portable archive. It checksums the
sidecars as well. The Rust codec round trip in the native job uses test
binaries. Before releasing, rehearse applying the real delta to the exact
previous binary, and verify the resulting executable and signature.
Set `previous_tag=none` to ship only full downloads. Use this for releases
such as 0.1.22 that require a new bundled engine or Studio assets. The
0.1.21 updater applies a binary delta to the desktop client executable
alone. The full installer updates the other components as well.

Only an unpublished draft on the expected channel can receive missing
files. Previously uploaded files must match by name, size, uploaded state and
GitHub SHA-256 digest. A published release with exactly matching files is
an idempotent success. Unexpected, incomplete or conflicting published
assets, missing digests and changed tags block publication. Inspect the
draft and rerun with the same inputs when the upload was interrupted. The
tool does not replace conflicting assets or repoint tags.

The publishing jobs share one queue across tags. Packaging-only dispatches
use their own job groups. After upload, the publisher reads all release pages
again and compares numeric semantic versions. Both historical `V` and
`v` tags keep their original spelling for downloads. New version tags
use lowercase `v`. The publisher verifies the assets and tag once more
after that final history scan. An older maintenance version
or a version differing only in build metadata can be published under its own
tag without replacing a newer or equal stable download. Prereleases get the
prerelease flag and never request promotion. Automatic delta selection uses
the greatest lower stable version. An explicitly selected previous version
must be older. A new publication made outside this queue still requires a
final operator check of Hub's configured release tag and mirror responses.

See the [GitHub release API](https://docs.github.com/en/rest/releases/releases#update-a-release),
[asset fields](https://docs.github.com/en/rest/releases/assets),
[tag references](https://docs.github.com/en/rest/git/refs),
[CLI draft options](https://cli.github.com/manual/gh_release_create)
and [workflow queue limits](https://docs.github.com/en/actions/how-tos/write-workflows/choose-when-workflows-run/control-workflow-concurrency).
GitHub.com supports `queue: max` for up to 100 pending runs per group.
The local tests use synthetic repositories, archives and a paginated API
double. They never publish a release.

```sh
bash tests/release-gates.sh
python3 -B tests/client-release.py Manifest Metadata Publication VerifyRun
```

## Publish or rehearse

Use a protected `v<version>` tag matching `native-client/Cargo.toml`, or
dispatch from the default branch. An existing release tag must point at the
tested commit. To rehearse packaging, leave `publish_run_id` empty and set
`publish_release=false`. This produces Actions artifacts and skips GitHub
Release publication. Set `previous_tag=none` to skip delta generation.

**A nonempty `publish_run_id` selects publication even if `publish_release`
is false.** This path checks the prior workflow, tag target, CI results,
frontend preparation and both packaging jobs before downloading their
artifacts and rebuilding the manifest. With runner readiness set to `1`,
the prior trusted job must also have succeeded. Supply `tag` explicitly
when the original run was dispatched from a branch.

The gates exercise disposable worlds and headless renderers. They do not
verify interactive installation, OS-specific WebView behavior or production
load. Keep those checks in the release operator's platform testing plan.
