# DMM and TGM editing API

Both endpoints are authenticated Studio Atelier POST requests. Send JSON.
The server reads a workspace-relative `.dmm` file into memory, parses literal
map data and returns a result. It never runs the game, resolves game types,
loads resources, writes to the workspace or changes a running world.

## Read a region

`POST /api/v1/atelier/dmm/region`

```json
{"path":"tests/diff/map_startup.dmm","x":1,"y":1,"z":1,"width":2,"height":1}
```

The JSON reply echoes the six fields and includes `sha256` of the original
file, `keys` and `dictionary`. The example has keys `["a","b"]`. Coordinates
start at 1 in the lower left. The flattened array starts with the bottom row
and runs left to right. Missing cells are null, including gaps between blocks.
Only referenced definitions are sent. Each dictionary entry is an ordered
array of prefabs with `path`, `kind` and `vars`. Each variable contains a
`key` and its raw literal `value` as text, including any quotes.

## Download an edited map

`POST /api/v1/atelier/dmm/export`

```json
{
  "path": "tests/diff/map_startup.dmm",
  "sha256": "<replace with the value from region>",
  "edits": [
    {"x":2,"y":1,"z":1,"objects":[{"source_index":1,"dir":4},{"path":"/obj/new_item"}]},
    {"x":1,"y":1,"z":1,"key":"b","turf":"/turf/open/floor"}
  ]
}
```

For a blank map, replace `path` and `sha256` with `width` and `height`.
The initial key is `a` with `/turf` and `/area` on z level 1. The edit array
can be empty. On success save the HTTP 200 `application/octet-stream` body
under a new `.dmm` filename. Keep the original to undo the export.

* Each coordinate can occur once. Edits use the original dictionary
  throughout the batch. An optional `key` copies a whole stack before
  applying any layer edits. Existing holes cannot be edited.
* Omit optional fields to keep their layers. Explicit null is invalid.
  A different turf or area path replaces that layer without inheriting
  variables from the previous type. Keeping the same path preserves them.
* `objects` is the complete desired object list. An empty list clears it.
  `source_index` addresses the **full** base prefab array starting at zero.
  It must identify an object and may occur once. This copies all variables.
  Provide a `path` instead to create a new object. Optional `dir` accepts
  1, 2, 4, 5, 6, 8, 9 and 10. Other prefab kinds are retained.
* An unchanged export is byte-identical. Changed tiles reuse matching
  definitions. New definitions follow the existing newline and multiline
  style. If all fixed-width keys are used, existing keys are uniformly
  prefixed and every reference is updated, including other z levels.

## Limits and errors

Regions and new maps are up to 128 × 128. Coordinates are 1–4096. An edit
request is at most 4 MiB and 16,384 edits. A map is at most 64 MiB, 65,536
keys and 8,388,608 cells. Stack size, literal depth, row count and total work
are bounded separately. Use smaller batches for complex maps.

Keys are fixed-width ASCII alphanumeric strings of 1–8 bytes. Type paths
use slash-separated ASCII identifiers. Existing UTF-8 names in quoted text
are preserved. Supported literal values include finite numbers, quoted
text, relative resources, type paths, null, nested lists and associations.
A named list entry such as `list(oxygen = 2)` uses the text key `"oxygen"`.
A bare identifier in a value position remains invalid. Workspace-relative
resource literals accept either slash style. Empty, dot and parent path
components, drive letters and absolute paths are rejected. For compatibility
with older TGM templates a single `field = null` followed by exactly one
`field = list(...)` in the same prefab retains both assignments in order.
This exception never applies to `dir`. Expressions, string interpolation,
other duplicate variables, multiple turfs or areas in a single stack,
unknown keys and overlapping blocks fail closed.
Avoid a block comment containing `//` or a URL on the same line as a
definition or coordinate block. The runtime can skip the rest of that
line. The editor rejects ambiguous comments before exporting.
The older read-only inspector may display maps outside this editing subset.

Failures return JSON with an `error` field. HTTP 409 means the original
bytes changed, including BOM or line ending changes. Reload the source
and review the edits. When using a download as a new source, obtain its
fresh digest and dictionary before issuing further edits. Invalid data,
traversal, missing files, incorrect methods and oversized requests return
400, 403, 404, 405 and 413 respectively. No partial export is returned.

Run `cargo test --locked -p dmrun-atelier dmm_edit::` for the parser,
dispatcher, fixture round-trip and failure-path tests.

## Local corpus check

After building the editor and the matching DMRun binary, run
`node tests/studio-corpus.mjs target/dev-fast/dmrun /path/to/map-copies`.
Use a dedicated offline directory of trusted .dmm files. The script copies
one file at a time to a disposable Studio, opens a 12 × 12 region at (1,1,1),
checks the no-op download byte for byte, then changes an area on the first
present tile, reopens the copy and checks all other layers on that tile.
A map with no populated tile in that region counts as `outsideSample`.
The check reports any rejection or failure and exits nonzero. It never runs
a game project. A successful round trip does not test every coordinate, the
game's scripts, or whether these types are defined by a particular DME.
