# Recover a Studio instance after a controller failure

A Studio crash can leave a game serving players. Restart Studio with the
**same private data directory** and inspect the instance before changing the
checkout. A missing PID, an old dashboard player count or a failed HTTP
request cannot establish that the game has stopped.

## Operator steps

1. If the instance shows `orphaned` or `world_lease_held`, keep the current
   game and its files in place. Verify the active world using its own logs,
   listener, status and server management tools. Also check the Studio data
   directory, lock permissions and checkout paths. An inaccessible lock
   or an unsafe directory layout can produce the same protective block.
2. Let the world finish according to the policy below. For a world that
   stays available, arrange a maintenance window, confirm the actual process
   identity and use the game's normal graceful shutdown procedure. Preserve
   the save set, database files and logs. Never signal a PID from
   `studio-state.json` or remove a live lock to force recovery.
3. When the game has fully exited, review the live Git revision, pinned
   executable, deployment history and storage. An `interrupted` plan has
   lost its controller. An `opening_unknown` result means players might
   already have joined. A `rollback_blocked` result requires a separate
   compatibility check of the current data and the selected executable.
   Resolve any inconsistency offline before starting.
4. Use **Start** explicitly for the checked revision. Studio checks the
   lease and configured listener again. Verify a fresh ready probe, the
   `active` deployment state, expected world identity and saved progress.
   Prepare a new deployment if needed. A prior pending drain cannot resume
   from a saved status record.

## Parser cache when staging Git revisions

A normal Git prewarm checks the candidate in its own checkout. The live DME
has a different absolute path. The compiled image binds both the caller's
spelling of the DME and its canonical file and include root. Sharing a
directory alone does not provide a cache hit across those two paths.

Linux operators may opt into prewarming at the future path. Set
`DMRUN_STUDIO_PREWARM_BWRAP` **on the Studio service itself** to an absolute
path to a trusted installation of bubblewrap. Test this on a disposable
instance first. Leave it unset for ordinary preflight. It has no effect on
a non-Git prewarm, an instance with caching disabled, or an existing explicit
`DMRUN_CACHE_DIR`. The opt-in requires a dedicated, absolute, non-symlinked
live checkout, a relative DME, and permission to create private namespaces.
Keep included sources and the parser configuration in the project.

Studio maps the candidate read-only onto the future game path inside a
private namespace. The child can see its runtime libraries, the parser and
the staged sources. The regular live checkout is absent from this view.
The parser writes to `instances/<id>/prepared-cache` in Studio data.
No changes to the running process or its regular cache are required.
If the helper or parser fails, staging stops before requesting a drain.
Correct the environment or disable the option and repeat preflight.

On Linux the supervised world can read the separate image at held launch
and on its ordinary in-process reboots. An admission hold ends after the
world opens. The process keeps its Studio lease and prepared-cache path
across a reboot. It rechecks the original cache key, observed inputs,
diagnostics, image sections and macro history under the real checkout.
Manually staging another revision in the meantime does not activate it.
An image for changed sources is rejected even if the new include is the
same length as the old one. Let Studio supply these environment variables
to its own child. Keep cache directories private to that instance. Look for `[cache] prepared image accepted` followed by
`[cache] hit`. An absent, stale or damaged image falls back to the regular
cache and full parser. This can add time. Leave capacity for a cold start.
A hit does not authorize admission or bypass the normal startup, identity,
storage, idle or rollback checks. Keep the Studio data directory private.
The cache is disposable and is not a backup of the game or player data.

To exercise both paths on Linux, use a disposable checkout in a private
loopback-only environment. Build the local server first, leave custom cache
overrides unset, and run these checks in sequence.

```sh
bin="$PWD/target/dev-fast/dmrun"
node tests/studio-offline.mjs "$bin" --cache
DMRUN_STUDIO_PREWARM_BWRAP="$(command -v bwrap)" \
  node tests/studio-offline.mjs "$bin" --projected
```

The fixture checks actual parser messages, the observable `__FILE__` path,
a natural reboot, a second commit changing an equal-length include, and
safe fallback on stale, incomplete and missing prepared images. The deployment phase in
`tests/check.sh` also runs both fixtures when this option is set.

## Verify an offline deployment

For a stopped instance, use **Deploy** with mode `manual` to prepare
the branch and all enabled PR merges in a separate checkout. Mode
`round_end` does the same while stopped. An existing live checkout
must be clean. Deployment may fetch Git objects into it, but leaves its
HEAD, index, tracked contents and savefiles in place. Prewarm runs the
parser without executing `world/New`. Instances with caching disabled
return `prewarm: null` and skip that parser step. With caching enabled,
prewarm checks the syntax of `DMRUN_READY_WHEN` and that the candidate
declares its global and any named member. A failure blocks staging before
draining the running process, even on a cache hit. The parser cannot
prove that this particular object will own the member or reach the desired
value. Keep the startup gate and the held recovery checks enabled.

### Check the actual startup inputs

Prewarm follows the preprocessor's active includes. It rejects a missing
active include even when the candidate uses `--allow-parse-errors`. A
direct DMM, DMF or DMS include without a usable content digest cannot
supply a verified cache hit or be stored as a verified dependency.
Prewarm also reads the startup interfaces with the runtime skin parser
and checks each active startup DMM. This runs on cold and warm paths.
A line such as `[cache] stored` or `[cache] hit` only describes the parser
image. Use the **process exit status** for the preflight result.

For a held launch the engine also checks for missing includes, interface
read or parse errors, and invalid startup maps before admitting players.
It rejects malformed map rows, unknown dictionary keys, duplicate cells
within a map, and invalid coordinate ranges. This second check still
applies if caching was disabled. With caching off there is no preflight
before a drain. Standalone runs retain best-effort handling of map load
errors. Conditional includes such as `#if 0` no longer instantiate maps
when the active map list is empty.

An initializer on an area or turf may sleep for multiple ticks. The
held process stays in startup until it has applied every startup map.
If application fails after resuming, the process exits without opening.
This guard ends before `world/New` and does not wait for unrelated
background tasks. Keep the game's readiness predicate for its own
initialization. On snapshot restore a held process validates the active
map inputs even when the fingerprint matches. A snapshot made in
standalone mode can match a malformed input that mode tolerated.

These checks have a defined scope. They cannot prove that a map uses
only known game types, that a runtime-loaded level will work, or that all
interface or script directives have meaning. The skin parser accepts
unknown lines, and prewarm does not run scripts. Test the candidate in an
independent world with isolated storage and external integrations.

* `prepared_offline` means the operator can inspect the candidate SHA
  and use **Start** or **Cancel deployment**. The world is still stopped.
  Automatic pulls and webhooks leave the prepared choice in place. Cancel
  before making unrelated configuration changes or syncing manually.
* **Start** rechecks the executable, original revision and candidate,
  then starts a world with admission closed. An initial installation
  requires a new or empty destination. Mode `immediate` performs both
  steps in one request. A running instance still waits for a safe drain.
* On a failed held boot with unchanged recognized data, Studio restores
  the previous revision and leaves a previously stopped service stopped.
  A first installation or an unchanged checkout has no prior code to
  restore. Studio reports `startup_failed` without incrementing its
  rollback count. A later **Start** checks the selected version with
  admission held again. Correct the problem and submit a fresh deployment.
  For `rollback_blocked` or `opening_unknown`,
  follow the operator steps above before using Start.

**Sync Git** is a separate manual operation. On a stopped instance it
updates the live checkout directly and retains cleanly merged PRs even
if another PR conflicts. Inspect all merge results before starting it.
Use manual deployment for a preview that leaves the current code in place.

## Candidate readiness and timeouts

Studio uses a **180 second** verification limit from candidate startup.
Each local HTTP probe limits connection, request and read/write time to
900 ms. A probe already in flight and the shutdown grace period can extend
wall time. For games with a delayed controller, configure
[`DMRUN_READY_WHEN`](deployment.md#a-world-that-initializes-after-worldnew)
in that instance's environment. While the condition is pending the world
can show healthy ticks and `/readyz` still reports `503 booting`. Once the
world is ready and idle, a held process reports `503 verifying`. Admission
and Hub advertising remain closed. Confirm the phase in the process log
if the Studio telemetry panel is still empty.

Before sending `open`, Studio requires two advancing samples from the
managed process in the same startup epoch. It checks the protocol, hold
state, zero players, idle state, runtime errors and save warnings. The
private pipe request remains valid for five seconds. The optional
`/healthz.deployment.result_tick` echoes the sample used in the request.
Only an explicit `busy` or `expired` result for this PID, protocol, epoch,
plan and sample while admission remains closed permits a retry. The
next attempt requires fresh observations and a later tick. Studio sends
at most three attempts within the original deadline. An older server
without the echo cannot authorize a retry.

* **Before opening** or after a confirmed refusal, an unopened candidate
  can be stopped on timeout. Restore the previous version only with a
  verified checkout, locks and unchanged persistent data. Without a
  previous version, the next attempt still starts with admission held.
* **After an unconfirmed open**, Studio records `interrupted` and
  `opening_unknown`. It leaves the process running. Follow the operator
  steps above to establish which game is serving before taking action.
* **During rollback**, startup errors, unsafe persistence or uncertain
  identity and health produce `failed` and `rollback_blocked`. The old
  process may have accepted players already. Studio leaves it alive and
  suspends automatic restarts until recovery is verified.

Scheduled sync, push events and pull request events recheck the deployment
state under the instance lock. They preserve `prepared_offline`,
`recovering`, `interrupted` and a `rollback_blocked` marker. Review an
uncertain handoff before starting another deployment. An old status-only
endpoint can populate the display. It cannot authorize automatic recovery.

Recovery to active service requires two fresh sets of health, readiness
and status responses from the managed PID, with matching boot and
nonzero deployment epoch, advancing ticks within 15 seconds, no admission
hold, no explicit closure, no runtime errors and no save warnings. These
observations are kept in memory. A process can recover with players
connected. Replacement still requires the separate empty-world checks
and an atomic drain by the game server.

An isolated integration run held the readiness signal for 62 seconds.
Eight attempted logins during startup and one during verification were
rejected. After opening, the game survived a signal reset with the client
connected. With the signal permanently absent, 22 logins were refused
and the old version was usable again after about 182 seconds. A separate
61 second suspension after sending `open` recovered in the same process.
An unconfirmed 183.5 second suspension left that process alive for review.
These are observations on a test machine, not timeout guarantees.

## Repair a duplicate listener in older configurations

New records reject an explicitly configured HTTP endpoint shared with
another Studio record. An omitted port advances from 8380 to the first
unassigned Studio port. The OS listener check still runs at startup.
Older records remain readable. If a second stopped record points to the
same endpoint as a healthy child of this Studio, send only
`{"http_port": 8391}` in a `PATCH /api/v1/instances/<id>` using a free
port. Studio checks the other child's PID against its live health probe
and requires a free lease for the stopped record. An unknown listener,
orphan or interrupted deployment still requires manual review.

## Windows round handoff

A normal Windows process cannot replace its own image using Unix exec.
Studio and the managed binary negotiate `dmrun-studio-reboot-v1`. When an
accepted game requests a natural reboot, the child exits with the reserved
code `0x444d5201`. Studio checks that the exit was requested by the
managed generation, verifies its pinned executable and launches its
successor with that generation's effective configuration. The supervisor
retains its own process handle and a new private control channel. This
works even when crash restart is disabled. The restart budget still limits
repeated requests to three in 120 seconds.

A held candidate cannot open itself by requesting a reboot. A pending
deployment needs fresh empty-world evidence after a managed reboot. Before
activation and before changing a checkout for rollback, Studio checks for
a remaining lease, a late launch or an occupied listener. If it cannot
confirm exit or exclusivity, leave the worktree untouched and investigate
the interrupted deployment. Do not delete lease files to bypass this check.

Use a matching Studio and engine when staging on Windows. An older candidate
without the extra handshake cannot be activated by this route. A new managed
process that loses its Studio supervisor can continue under the idle policy
below, but at its next requested reboot it exits without spawning a successor.
Standalone Windows launches keep their own reboot behavior. Unix continues
to use exec for normal round changes. Verify with a disposable checkout
using `cargo test --locked -p dmrun --test studio_reboot --test world_snapshot -- --test-threads=1`.

## Explicit world restore

Keep the writer binary together with its original source, defines, maps
and an isolated copy of the data. World snapshots (`DMRSNAP1`) validate
a `compiler_schema` hash computed from the DM compiler frontend, so
snapshots produced by different engine builds may not be interchangeable
even when the format version matches. Older builds could fall back to a
fresh `world/New()` on schema mismatch and exit 0, so always inspect the
restore log and actual game progress before admission.
See [BYOND compatibility and savefiles](byond-compat.md#4-savefiles).

With `--load-snapshot`, missing, stale or damaged input now fails startup.
A held candidate must restore successfully before admission. A standalone
operator using a disposable world as a cache can request
`--allow-snapshot-fallback` with a load path. It cannot be used with
Studio, an inherited deployment channel, snapshot saving or replay
recording. Preserve the original world and game-specific player data
separately. A replay recording starts at a fresh world. It cannot be
combined with a restore. A fresh world can still record a replay and save
a snapshot to different files.

Treat a load path in the launch definition as persistent. Natural reboots
can reuse the same arguments and therefore reload the same pending tasks.
Use a separate one-off recovery definition when a snapshot should be
restored only once. The ordinary next-round definition must omit that
argument. See [BYOND compatibility and savefiles](byond-compat.md#4-savefiles).

## Loss of the private control pipe

The launch-time `auto_restart` setting determines the behavior of an already
open world. When enabled, the game keeps serving until normal shutdown.
Automatic crash restart itself requires a live supervisor. The replacement
Studio cannot attach to an existing process's private pipe or replay its
stdout and stderr. The game can still log to its own files.

When disabled, an orphan becomes eligible for graceful exit after **120
continuous idle seconds**. A handshake, a connected player, queued input or
a change to the admission serial resets the interval. Volatile binary
save warnings prevent exit. At the end of the interval the game checks
pending work, flushes saves and closes admission only if it is still idle.
A failed flush or intervening connection defers exit. A candidate still
held for verification has never admitted a player and uses this idle exit
policy even with automatic restart enabled. Standalone games and role
services have no Studio lease and keep their own shutdown behavior.

## Storage and lock boundaries

Studio keeps `.studio.lock` and `instances/<id>/.world.lock` in its data
directory outside the live checkout. The controller and game use OS file
locks and a fresh per-launch ticket. A delayed child checks its ticket under
the lock before world initialization. Lock files can remain on disk after
normal exit. Keep a single data directory per installation, use a local
filesystem with functioning file locks and give every instance its own
checkout. Avoid path aliases, nested checkouts and shared storage writers.
The listener check only detects a currently occupied endpoint. Verify older
processes separately before upgrading.

On Linux, current Studio and role launchers also coordinate on the actual
working directory. They acquire an exclusive directory lock and shared
locks on its ancestors. Sibling checkouts can run concurrently. An occupied
directory, a nested checkout or a pending role storage review blocks
conflicting operations even when the instances use different ports and
Studio data directories. The parent retains the lock through Git switch,
startup and rollback. The child inherits it so losing Studio cannot release
an active world's workspace. A busy lock produces a prompt error.

These locks prevent concurrent managed writers. After the processes exit,
recover interrupted deployments using the original Studio data directory
and its history. The directory locks do not cover standalone runs, older
launchers, external tools or multiple checkouts writing to the same external
data. On other platforms only the Studio data directory and instance lease
coordinate ownership. Keep storage and checkout ownership explicit.

Studio blocks Git changes to protected storage locations, including
`data`, `saves`, `savefiles`, `.env`, savefiles, sidecars and SQLite files.
It checks live and staged layouts before scheduling a drain. Directory
symlinks and indirect storage need separate review unless they are declared
as external storage, described below. Before switching the
checkout, Studio hashes recognized local savefiles and database files,
including SQLite WAL, SHM and journal files. The same Git and rollback guards
cover files named `preferences.json` and dot-suffixed variants such as
`preferences.json.pending`. Other JSON files need separate review.
A change after a failed held
startup blocks automatic rollback. The hashes cannot restore data.
Keep independent backups and verify compatibility separately for external
databases, custom file formats and storage outside the checkout.

### Storage kept outside the checkout

Some installations keep configuration and game data in directories shared
with another server manager or across reinstalls. Declare them per instance
in `external_storage` with `PATCH /api/v1/instances/<id>`, mapping a
relative checkout path such as `data` or `config` to an absolute directory.
Only an Owner can change it or `runtime_generated` below. Studio
excludes each path from the live checkout with Git sparse patterns, so
upstream files under it are never written through the link and tracked
files there do not count as local changes. Studio creates the link when the
path is missing and refuses to continue when it points elsewhere or is a
real directory. An empty target means the operator provides a link or
mount. An existing link is adopted the first time. Unmount a mount once so
Studio can exclude the path. Studio never copies, hashes or rolls back
declared storage. Other writers may share it and it can hold millions of
log files, so a fingerprint would be slow and would block rollback for
changes the candidate did not make. Keep backups and handle migrations of
that data separately.

Some games rewrite tracked files during startup, for example generated map
icons. List them in `runtime_generated`, as files or directories relative to
the checkout. Their changes never make a checkout count as modified, and
Studio restores them from the current revision before it switches, syncs or
rolls back a stopped checkout. Never list hand-edited files there.

See [the isolated release checks](release-gates.md) for the disposable
controller-crash and reconnect fixture.
