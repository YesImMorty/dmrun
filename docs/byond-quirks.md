# BYOND 516 Language & Runtime Quirks in DMRun

DMRun targets behavioral parity with stock BYOND 516 (`DreamMaker` / `DreamDaemon` **516.1689**). Many behaviors in DreamMaker look surprising or even bug-like when read in isolation, yet real SS13 codebases (`/tg/station`, Skyrat, NovaSector, Goonstation, TianGuan13) either rely on them directly or exhibit observable side effects governed by them.

This document is the canonical registry of **intentional BYOND 516 quirks** implemented in DMRun, paired with the exact source locations and differential tests (`tests/diff/*.dme`, verified against stock BYOND 516.1689 via `tests/difftest.sh`) so contributors never accidentally "fix" an intentional parity behavior.

For interoperability modes (native `DreamSeeker`, `dmrun bridge`, savefiles, `rust-g`, and `dmrun.json` switches), see [`docs/byond-compat.md`](byond-compat.md).

---

## 1. Lists & Operators

### 1.1 `null` Left-Operand Algebra (`null + L`, `null += L`, `null | L`, `null ^ L`, `null & L`, `null |= L`, `null ^= L`)

Empirically verified against stock BYOND **516.1689**:

| Expression (with `var/list/L = list(1, 2)`) | BYOND 516.1689 Result | Aliases `L`? | Notes |
| --- | --- | --- | --- |
| `null + L` | Returns `L` | **Yes (by reference)** | Mutating the result mutates `L` (`(null + L) == L` is `1`). |
| `x = null; x += L` | Assigns `L` to `x` | **Yes (by reference)** | Mutating `x` later mutates `L` in place (`x == L` is `1`). |
| `null \| L` | Returns `L` | **Yes (by reference)** | Same pass-through rule as `null + L`. |
| `null ^ L` | Returns `L` | **Yes (by reference)** | Same pass-through rule as `null + L`. |
| `null & L` | Numeric `0` (`isnum == 1`) | No | `isnull(null & L)` is `0`. |
| `x = null; x &= L` | Assigns numeric `0` (`isnum == 1`) | No | Same for non-list RHS (datums, text, null). |
| `x = null; x \|= L` | **Runtime error** `type mismatch: 0 \|= /list` | No (`x` stays `null`) | Compound `\|=` coerces `null` LHS to numeric `0`, diverging from binary `\|`. |
| `x = null; x ^= L` | **Runtime error** `type mismatch: 0 ^= /list` | No (`x` stays `null`) | Compound `^=` coerces `null` LHS to numeric `0`, diverging from binary `^`. |
| `0 + L` / `x = 0; x += L` | **Runtime error** `type mismatch: 0 + /list` | No | Numeric `0` is **not** `null` for list algebra (`0 \| L`, `0 ^ L`, `0 & L` also error). |
| `null - L` / `x = null; x -= L` | **Runtime error** `type mismatch` | No | Only `+`, `\|`, `^` pass `r` through. |

**General rule in DreamDaemon 516:**
- For **binary `+`, `|`, and `^`**, a `null` left operand returns the right operand `r` **verbatim by reference** — with no list copy, no proxy materialization (`null + atom.contents` returns the live `contents` proxy; `null + args` returns the live `args` proxy; `null + alist(...)` returns the `alist` reference), no 24-bit integer truncation (`null | 1.5 == 1.5`, `null ^ -1 == -1`), no operator-overload dispatch on `r`, and no type rejection for `/matrix`, `/vector`, `/pixloc`, `/icon`, or `/generator`.
- For **binary `&`** and **compound `&=`**, a `null` left operand yields numeric `0` (`isnum == 1`) regardless of `r`.
- For **compound `+=`**, a `null` left operand follows `null + r` and stores `r` **by reference**.
- For **compound `|=` and `^=`**, DreamDaemon instead coerces a `null` left operand to numeric `0` before evaluating `0 |= r` / `0 ^= r`:
  - `null |= null` and `null ^= null` write numeric `0` (`isnum == 1`, `isnull == 0`), unlike binary `null | null` / `null ^ null` which remain `null`.
  - Numeric RHS values are masked to 24-bit integers (`x = null; x |= 1.5` -> `1`; `x = null; x ^= -1` -> `16777215`).
  - Non-numeric RHS values (lists, datums, text, etc.) raise a runtime `type mismatch` error and leave the LHS `null`.

#### Real-World Case Study: Skyrat / Kahraman `frontier_colonist` Corrupting `GLOB.personal_carry_allowed`

This quirk caused a real silent global-corruption bug in Skyrat / Kahraman equipment code (present in downstream SS13 servers such as TianGuan13):

```dm
// Base jacket initializes `allowed` as a list and appends personal-carry items:
/obj/item/clothing/suit/jacket
    allowed = list(/obj/item/flashlight, ...)

/obj/item/clothing/suit/jacket/Initialize(mapload)
    . = ..()
    allowed += GLOB.personal_carry_allowed

// Subtype clears `allowed = null`, then calls `..()` before adding its own global list:
/obj/item/clothing/suit/jacket/frontier_colonist
    allowed = null

/obj/item/clothing/suit/jacket/frontier_colonist/Initialize(mapload)
    . = ..()                           // <-- `null += GLOB.personal_carry_allowed` ALIASES GLOB.personal_carry_allowed!
    allowed += GLOB.colonist_suit_allowed  // <-- MUTATES GLOB.personal_carry_allowed IN PLACE!
```

1. Because `/obj/item/clothing/suit/jacket/frontier_colonist` overrides `allowed = null`, the parent `/obj/item/clothing/suit/jacket/Initialize()` runs `null += GLOB.personal_carry_allowed`.
2. On BYOND 516, `null += GLOB.personal_carry_allowed` assigns the global list **by reference** to `src.allowed` rather than allocating a copy.
3. When control returns to `frontier_colonist/Initialize()`, `allowed += GLOB.colonist_suit_allowed` mutates `src.allowed` in place — silently appending every entry of `GLOB.colonist_suit_allowed` directly into `GLOB.personal_carry_allowed` (and duplicating those entries every time another frontier jacket initializes).
4. Likewise, `/obj/item/clothing/suit/frontier_colonist_flak` sets `allowed = null` and runs `allowed += GLOB.colonist_suit_allowed`, making every flak jacket's `allowed` an alias of `GLOB.colonist_suit_allowed`.

**Why DMRun keeps exact BYOND 516 reference semantics:**
- **Engine parity**: Copying on `null + L` / `null += L` would diverge from stock BYOND on code checking list identity (`(null + L) == L`), on live proxy pass-through (`null + args`, `null + atom.contents`), and would mask aliasing bugs when testing DM code on DMRun before deploying to DreamDaemon.
- **Guidance for DM / SS13 authors**: Never write `null += GLOB.*` or rely on `+=` to initialize a `null` list. Always initialize the destination list first (`allowed = list()`), copy explicitly (`allowed = GLOB.personal_carry_allowed.Copy()`), or use `LAZYADD(L, I)` (which expands to `L ||= list(); L += I;`).

**DMRun implementation & verification:**
- Implementation: [`server/src/interp/eval.rs`](../server/src/interp/eval.rs) (`Vm::binop` and `Vm::apply_compound_place`). Both the bytecode VM (`server/src/vm_exec.rs`, including quickened `SlotAddNum`/`SlotAddNumFast` deopt paths) and the Cranelift JIT (`server/src/vm_jit.rs`, which bails out on null/non-numeric operands) delegate these paths to `eval.rs`.
- Unit tests: `interp::eval::tests::null_list_and_bitwise_ops_match_byond_516_in_vm_and_ast` in [`server/src/interp/eval.rs`](../server/src/interp/eval.rs) (runs in both bytecode VM and AST interpreter modes with `compiled_fallback == 0`).
- Diff tests: [`tests/diff/null_list_ops.dme`](../tests/diff/null_list_ops.dme), [`tests/diff/null_union.dme`](../tests/diff/null_union.dme), [`tests/diff/bit_null.dme`](../tests/diff/bit_null.dme).

---

### 1.2 Other List, Operator & Math Quirks

- **`null + null` vs `null - null`**: `null + null` stays `null`, whereas `null - null` returns numeric `0` (`isnum == 1`).
  - *Source*: [`server/src/interp/eval.rs`](../server/src/interp/eval.rs) (`Vm::binop`) · *Diff test*: [`tests/diff/vm_modern_optimizations.dme`](../tests/diff/vm_modern_optimizations.dme).
- **Float remainder `%%` sign**: `a %% b` retains the dividend's sign (e.g. `-7.5 %% 2 == -1.5`).
  - *Source*: [`server/src/interp/eval.rs`](../server/src/interp/eval.rs) · *Diff test*: [`tests/diff/vm_modern_optimizations.dme`](../tests/diff/vm_modern_optimizations.dme).
- **24-bit bitwise arithmetic & exact cardinal trig**: Bitwise operators (`&`, `|`, `^`, `~`, `<<`, `>>`) operate on 24-bit unsigned-masked integers (`& 0xFF_FFFF`). Degree trig (`sin`/`cos`) preserves exact values at multiples of 90°.
  - *Source*: [`server/src/interp/eval.rs`](../server/src/interp/eval.rs), [`server/src/natives/math.rs`](../server/src/natives/math.rs) · *Diff tests*: [`tests/diff/numbers.dme`](../tests/diff/numbers.dme), [`tests/diff/ops_all.dme`](../tests/diff/ops_all.dme).
- **Large bitwise operands and shift counts**: Past 32 bits an operand saturates instead of wrapping: above 2147483648 it counts as `16777215`, below -2147483648 as `1`. `n | null` and `n ^ null` return `n` untouched. A shift count wraps at 32 (`1 << 33` is `2`) and a negative one shifts by nothing (`4 << -1` is `4`). `<<=`, `>>=` and constant shifts first saturate the count at `16777215`, which then shifts everything out. `>>=` on a negative number shifts in from its upper 8 bits (`-1 >> 24` is `0`, but `n = -1; n >>= 24` gives `255`). In constant `~n` and `n << count` a negative `n` counts as `0` (`~(-3)` is `16777215`, with `-3` in a variable it is `2`).
  - *Source*: [`server/lang/src/bits.rs`](../server/lang/src/bits.rs) · *Diff test*: [`tests/diff/bitwise_operands.dme`](../tests/diff/bitwise_operands.dme).
- **Infinite and huge numbers**: `%` works on 32 bit integers that saturate the same way, so `5000000000 % 7` is `1` and `2147483648 % 7` is `-2`. `[n]\th` prints `umpteenth` above 2147483648, and `\roman` prints numbers from 10000 on as plain text. `num2text` with a radix takes 32 bits and pads to 32 digits at most, any radix outside 2 to 36 is an error. `Scale` and `Crop` reject a side longer than 4096. A list that is too long for BYOND's memory (`L.len = 1.#INF`) ends up empty and `new/list(1.#INF)` gives null, with one `BUG: Out of memory.` line in the log.
  - *Source*: [`server/lang/src/bits.rs`](../server/lang/src/bits.rs), [`server/src/text.rs`](../server/src/text.rs), [`server/src/icons.rs`](../server/src/icons.rs) · *Diff test*: [`tests/diff/extreme_numbers.dme`](../tests/diff/extreme_numbers.dme).
- **List set operators pair copies one for one**: `A & B` keeps the first copies of a repeated value, `A - B` and `A ^ list(x)` drop the last copy, but `A ^ x` with a plain value drops the first. `A | B` and `A ^ B` append the copies of `B` that `A` lacks (`list(1) | list(1, 1)` is `1 1`), leaving out the last ones in `B`. Losing one copy of a repeated key drops its association.
  - *Source*: [`server/src/value.rs`](../server/src/value.rs) (`DmList`) · *Diff test*: [`tests/diff/list_multiset_ops.dme`](../tests/diff/list_multiset_ops.dme).
- **`initial()` with an index**: a text index names a variable, so `initial(D.vars["x"])` is the declared value, null for an unknown name, and `initial(L["x"])` on an ordinary associative list is always null. For a `static` variable `initial()` returns the current value. Atoms without a text `name` are named after their type with underscores as spaces (`/obj/big_box` is `big box`), and `initial()` reports that name.
  - *Source*: [`server/src/interp/eval.rs`](../server/src/interp/eval.rs) (`Vm::initial_index`), [`server/src/interp/objects.rs`](../server/src/interp/objects.rs) · *Diff test*: [`tests/diff/initial_vars_index.dme`](../tests/diff/initial_vars_index.dme).
- **`round(x, step)` and `min()` / `max()`**: `round(x, step)` is `floor(x / step + 0.5) * step` in double precision, so `round(-2.5, 1)` is `-2`, and a zero step raises `Division by zero`. `min()` and `max()` keep a winning `null` (`max(null, -1)` is `null`, but `max(null, 0)` is `0`), refuse mixed types, and compare separate arguments from the last to the first but a list from its start, which shows with `NaN`: `max(1, NaN)` is `NaN`, `max(list(1, NaN))` is `1`.
  - *Source*: [`server/src/natives/math.rs`](../server/src/natives/math.rs), [`server/src/pixloc.rs`](../server/src/pixloc.rs) · *Diff test*: [`tests/diff/round_min_max.dme`](../tests/diff/round_min_max.dme).
- **`replacetext()` with a proc**: the callback gets the matched text with `src` null and runs on its own. If it sleeps, the value of `.` at that moment is inserted, and a runtime error in it never reaches the caller. For a text replacement of an all-lowercase needle only the first two characters of a match decide the case (`Ab` gives `Xyz`, `AB` gives `XYZ`, `1AB` gives `xyz`).
  - *Source*: [`server/src/natives/text.rs`](../server/src/natives/text.rs) · *Diff test*: [`tests/diff/text_proc_gaps.dme`](../tests/diff/text_proc_gaps.dme).
- **`alist()` sorted key enumeration & deduplicating writes**: Unlike plain lists (insertion order), `alist()` iterates, joins, and JSON-encodes keys in sorted order (text keys before numeric keys) and deduplicates keys on `+=`, `|=`, and `.Add()`.
  - *Source*: [`server/src/value.rs`](../server/src/value.rs) (`DmList`) · *Diff test*: [`tests/diff/alist_ops.dme`](../tests/diff/alist_ops.dme).
- **An `/alist` is not a `/list`**: `istype(A, /list)` is false and `for(var/list/L in ...)` skips it, while `islist(A)` is true and `A.type` is `/alist`. It has no positions: `Insert()`, `Swap()` and `Splice()` with new items are refused, `Copy()` and `Cut()` only take the whole list, and `len` can only be set to 0. Known limitation: `.tag` on `/list` and `/alist` currently reads as read-only `null` (writes raise `"Cannot modify list.tag."`, whereas stock BYOND supports writing `tag` and `locate(tag)`).
  - *Source*: [`server/src/interp/objects.rs`](../server/src/interp/objects.rs) (`istype`), [`server/src/natives/lists.rs`](../server/src/natives/lists.rs) (`call_value_method`) · *Diff test*: [`tests/diff/alist_identity.dme`](../tests/diff/alist_identity.dme).
- **`list.Insert()` pre-reserves slots before copying self**: `L.Insert(index, ...)` allocates one slot per argument *first*; inserting `L` into itself copies the list *including* those reserved slots and earlier inserted arguments. On overlay lists, `Insert()` ignores position and appends.
  - *Source*: [`server/src/natives/lists.rs`](../server/src/natives/lists.rs) · *Diff test*: [`tests/diff/listinsert.dme`](../tests/diff/listinsert.dme).
- **`list.Cut()` / `list.Splice()` bounds**: Negative indices or bounds past `len + 1` raise runtime errors; `Splice()` with ≤ 2 arguments delegates to `Cut()`'s checked bounds.
  - *Source*: [`server/src/natives/lists.rs`](../server/src/natives/lists.rs) · *Diff tests*: [`tests/diff/listcut.dme`](../tests/diff/listcut.dme), [`tests/diff/list_splice.dme`](../tests/diff/list_splice.dme), [`tests/diff/list_method_ranges.dme`](../tests/diff/list_method_ranges.dme).
- **`args` is a fixed-size live proxy list**: Indexed reads/writes (`args[i]`) and `Copy`/`Find`/`Join` mirror the active frame's parameters live, while structural mutations (`+=`, `|=`, `-=`, `&=`, `.Add()`, `.Remove()`, `.Cut()`) fail with `"cannot append to list"` / `"cannot remove from list"`.
  - *Source*: [`server/src/natives/lists.rs`](../server/src/natives/lists.rs), [`server/src/interp/eval.rs`](../server/src/interp/eval.rs) · *Diff test*: [`tests/diff/args_live.dme`](../tests/diff/args_live.dme).
- **`savefile.dir` edits take paths**: `+=`, `-=`, `|=`, `&=`, `^=`, `.Add()` and `.Remove()` edit the savefile itself. Names resolve as paths (`"x/deep"`, `"../a"`), and adding anything but text does nothing. Deliberate difference: `S.dir -= null` (also a number, an object or `""`) empties the whole current directory in BYOND, DMRun ignores it so that a bad key cannot erase saved data.
  - *Source*: [`server/src/savefile.rs`](../server/src/savefile.rs) (`savefile_dir_edit`) · *Diff test*: [`tests/diff/savefile_dir_ops.dme`](../tests/diff/savefile_dir_ops.dme).
- **`savefile[key]` holds copies**: `S["a/b"] = v` and every other assignment operator store into that entry, with paths taken from `S.cd`. Reading an entry unpacks a new value, so `S["list"] += 2` and `S["list"][1] = 7` change only the copy. `S[2]` gives the name of the second entry of the current directory, a key that is neither text nor a number is an error. Not copied: writing to `S[2]` renames the entry on BYOND and breaks its data, here it is always `index out of bounds`.
  - *Source*: [`server/src/savefile.rs`](../server/src/savefile.rs) (`savefile_entry`) · *Diff test*: [`tests/diff/savefile_index.dme`](../tests/diff/savefile_index.dme).
- **`clamp()` on lists mutates right-to-left and keeps associations**: `clamp(L, lo, hi)` updates items from right to left and preserves the association table (including associations of replaced keys); `NaN` bounds follow BYOND's ordering comparison.
  - *Source*: [`server/src/natives/math.rs`](../server/src/natives/math.rs) · *Diff test*: [`tests/diff/clamp_values.dme`](../tests/diff/clamp_values.dme).
- **Text 1-based byte offsets, mid-codepoint `U+FFFD`, reversed multibyte ranges, and caseless sort**: String indexing uses 1-based byte positions with `0` at end; slicing or `text2ascii` inside a multi-byte UTF-8 sequence yields `U+FFFD`; `text2ascii` treats `0` as `1` and counts negatives from the end; `sorttext` compares punctuation relative to uppercase letters.
  - *Source*: [`server/src/natives/text.rs`](../server/src/natives/text.rs), [`server/src/interp/mod.rs`](../server/src/interp/mod.rs) · *Diff tests*: [`tests/diff/utf8_indices.dme`](../tests/diff/utf8_indices.dme), [`tests/diff/sorttext.dme`](../tests/diff/sorttext.dme), [`tests/diff/text_span_offsets.dme`](../tests/diff/text_span_offsets.dme).
- **Regex escapes, `\Z` and `regex.group`**: An escape BYOND does not define is the character itself (`\z` matches `z`, `\h` matches `h`), in and out of brackets. `\Z` matches only at the very end, not before a final newline. The `m` flag also stops negated classes such as `[^a]` at line breaks. `regex.group` is `null` when the pattern has no captures.
  - *Source*: [`server/src/natives/regex.rs`](../server/src/natives/regex.rs) (`translate_dm_regex`) · *Diff test*: [`tests/diff/regex_escapes.dme`](../tests/diff/regex_escapes.dme).
- **`splittext()` bounds, captures and empty matches**: An explicit `Start` of `0` or `null` means the end of the text, an empty range returns an empty list, and only an `include_delimiters` of 1 or more counts. A regex adds its captures to the list, and each capture runs to the end of the whole match (`x(\d)y(\d)z` on `x1y2z` gives `1y2z` and `2z`). DreamDaemon crashes when a lookahead capture starts after the match, DMRun returns empty text there.
  - *Source*: [`server/src/natives/regex.rs`](../server/src/natives/regex.rs) (`Vm::regex_split`), [`server/src/natives/text.rs`](../server/src/natives/text.rs) · *Diff test*: [`tests/diff/splittext_bounds.dme`](../tests/diff/splittext_bounds.dme).

---

## 2. Objects, Variables, Types & References

- **Deleted references vs. stale `DeletedSrc` inside `catch`**: Reading any normal reference to a `del()`-ed object evaluates to `null`. However, if a proc deletes `src` and throws an exception caught by an enclosing `catch` on that receiver, `src` inside the `catch` remains a stale deleted receiver: copying it yields a value that is falsy (`!!copy == 0`) yet **not** `null` (`isnull(copy) == 0`), and field reads on it raise a runtime error.
  - *Source*: [`server/src/interp/objects.rs`](../server/src/interp/objects.rs), [`server/src/value.rs`](../server/src/value.rs) (`Value::DeletedSrc`) · *Diff tests*: [`tests/diff/deleted_sleep_src.dme`](../tests/diff/deleted_sleep_src.dme), [`tests/diff/deleted_global_ref.dme`](../tests/diff/deleted_global_ref.dme).
- **`/dm_filter` and immutable `/appearance` reflection**: Filters and immutable appearances expose fields without `/datum` membership or datum methods (`istype(F, /datum)` is `0`, even though `ispath(/dm_filter, /datum)` is true). An atom's `filters` collection passes `islist()` while failing `istype(O.filters, /list)`.
  - *Source*: [`server/src/interp/objects.rs`](../server/src/interp/objects.rs), [`server/src/interp/vars.rs`](../server/src/interp/vars.rs) · *Diff test*: [`tests/diff/filter_reflection.dme`](../tests/diff/filter_reflection.dme).
- **`/mutable_appearance`, `/image`, and immutable appearance `.overlays`/`.underlays`**:
  - `/mutable_appearance.overlays` starts as a plain list until snapshotted (`.appearance`, `new /mutable_appearance(src)`, `image(src)`). Snapshotting normalizes `M.overlays` **in place** to a fresh plain list of immutable appearances and **detaches existing aliases** — even when the list is empty.
  - Reading `.overlays`/`.underlays` on an immutable appearance returns a fresh plain list copy on every read (mutating the copy does not error or mutate the appearance).
  - Non-MA `/image.overlays` is a live appearance list that converts items and rejects indexed writes.
  - Assigning an immutable appearance to an atom preserves the atom's existing `dir` and `screen_loc`.
  - Unpinned `dir` writes on `/image` stay visible in `I.appearance`, but collapse to `0` when entering a layer.
  - *Source*: [`server/src/appearance.rs`](../server/src/appearance.rs), [`server/src/interp/vars.rs`](../server/src/interp/vars.rs) · *Diff tests*: [`tests/diff/mutable_appearance_overlays.dme`](../tests/diff/mutable_appearance_overlays.dme), [`tests/diff/appearance.dme`](../tests/diff/appearance.dme), [`tests/diff/image_layer_direction.dme`](../tests/diff/image_layer_direction.dme).
- **Non-atom `/datum` stringification**: Interpolating or converting a non-atom `/datum` to text uses its `name` var when `name` is text, falling back to its type path otherwise (except `/savefile` and `/dm_filter`).
  - *Source*: [`server/src/interp/display.rs`](../server/src/interp/display.rs) · *Diff test*: [`tests/diff/stringify_layout.dme`](../tests/diff/stringify_layout.dme).
- **`for(var/datum/d/X)` without `in`**: Goes over every live datum of the type, however it is held, and over no atoms, images, filters, callees, or primitive resource-arithmetic icons, also for `/datum` itself. The loop is live: a datum created in the body is visited too. The loop variable is cleared after the last one (without shadowing outer `src.X`/global `X`). dmrun iterates in monotonic creation order (`ObjId`), whereas BYOND reuses deleted datum slots (so delete-and-replace inside a loop terminates in BYOND via slot reuse, unlike monotonic IDs). BYOND 516.1689 also iterates live `/list` instances in `for(var/list/L)` (while `/alist` yields nothing); dmrun currently omits live `/list` iteration to avoid global list-allocation tracking overhead.
  - *Source*: [`server/src/interp/objects.rs`](../server/src/interp/objects.rs) (`next_loop_datum`) · *Diff test*: [`tests/diff/datum_loops.dme`](../tests/diff/datum_loops.dme)
- **`in world` iteration order, `locate()`, areas, and `view`**:
  - `for(var/atom/A in world)` enumerates mobs, then objs, then areas, then turfs (`/tg/station` depends on objects initializing before their turfs).
  - `locate(type) in list` matches both instances (`istype`) and subtype paths; BYOND also supports the two-argument `locate(type, container)` form.
  - Removing a turf from an area's `contents` leaves the turf with no area.
  - `contents` of a turf, object or mob lists objects first, then mobs, then movables that only reach in from another tile, each in the order of arrival. `range()`, `view()` and `bounds()` follow it ([`tests/diff/contents_order.dme`](../tests/diff/contents_order.dme)).
  - Setting a square `view = "15x15"` reads back as the numeric radius `7`.
  - *Source*: [`server/src/interp/objects.rs`](../server/src/interp/objects.rs), [`server/src/natives/lists.rs`](../server/src/natives/lists.rs), [`server/src/interp/vars.rs`](../server/src/interp/vars.rs) · *Diff tests*: [`tests/diff/worldorder.dme`](../tests/diff/worldorder.dme), [`tests/diff/locate_typepath.dme`](../tests/diff/locate_typepath.dme), [`tests/diff/locate_in_area.dme`](../tests/diff/locate_in_area.dme).
- **Order and sizes of `range()`, `view()`, `viewers()` and `bounds()`**:
  - `range`, `orange`, `view` and `oview` list the center tile, then ring after ring outwards, each ring by `x`, then `y`. `viewers`, `oviewers`, `hearers` and `ohearers` go by `x`, then `y`, without starting at the center.
  - An even size such as `"4x3"` reaches one tile further west (and south) than east (and north). Each side is capped at 255 tiles, and a query never covers more than 5041 tiles (71 x 71): the longer side is shortened.
  - The size is read like `sscanf("%dx%d")`: `"3x3abc"` works, `"3X3"` or `"3"` raises "invalid view size".
  - `bounds()`, `obounds()` and `bounds(5)` without a reference are around `src`, and `bounds()` also accepts a `/pixloc` (or two `/pixloc`s on the same Z-level), while `obounds(5)`, `obounds(pixloc)`, and non-`/pixloc` references without a place on the map raise "invalid bounds".
  - `bounds()` keeps fractions of a pixel (including fractional `step_x`/`step_y`), clamps a negative width or height to 0 independently per axis, and counts a box off the map for the nearest edge tile.
  - *Source*: [`server/src/world/view.rs`](../server/src/world/view.rs) (`QueryBox`), [`server/src/natives/movement.rs`](../server/src/natives/movement.rs) (`ext_bounds`) · *Diff test*: [`tests/diff/range_shapes.dme`](../tests/diff/range_shapes.dme).
- **`del()` of a turf puts a new `world.turf` in its place**: After `Del()` the new turf takes over the reference, area, tag and contents, and `New()` gets the turf itself as its first argument. Only the variable named in `del(T)` becomes `null`, other references see the new turf. A proc of the turf ends at `del(src)`, but goes on after deleting it through another variable. The operand is evaluated twice, once to read it and once to clear it.
  - *Source*: [`server/src/interp/objects.rs`](../server/src/interp/objects.rs) (`delete_operand`) · *Diff test*: [`tests/diff/del_turf.dme`](../tests/diff/del_turf.dme).
- **A deleted mob takes its client along**: Once the mob is gone, `client/Del()` runs with a null `mob` and `usr`, and the player is disconnected without `Logout()`, also when `client/Del()` skips `..()`. The client stays when `Del()` moves it to another mob, and after `del(client.mob)`: this first sets `client.mob = null`, which calls `Logout()` and unlinks the client but keeps it connected. `client.mob` still reads the old mob until that one is deleted
  - *Source*: [`server/src/world/session.rs`](../server/src/world/session.rs) (`mob_client`, `transfer_client`) · *Unit test*: `a_deleted_mob_disconnects_its_client`.
- **`typesof(/type/proc)` and `typesof(/type/verb)`**: Each lists only the procs or only the verbs that the type itself declares in the code, without inherited ones, overrides, or built-ins. Bare `/proc` lists the global procs. Text paths work the same way.
  - *Source*: [`server/src/natives/types.rs`](../server/src/natives/types.rs) · *Diff test*: [`tests/diff/typesof_procs.dme`](../tests/diff/typesof_procs.dme).
- **A verb never runs without its required arguments**: Dream Seeker asks for every argument a command line leaves out (`say` for `say(msg as text)`, `give "Bob"` for the second one) and DreamDaemon ignores a call that still lacks one. `say ""` is a given empty text. An argument with `null` in its type or with a default value is not asked for, it arrives as `null` or the default.
  - *Source*: [`server/src/world/context_menu.rs`](../server/src/world/context_menu.rs) (`ask_command_arguments`) · *Test*: `commands_ask_for_the_required_arguments_they_leave_out`.
- **Overrides above the declaration**: Definitions of a proc on one type run in lexical declaration-tree order, where a type's `proc` or `verb` group stands where that group was first opened on the type (by an earlier `proc/`/`verb/` definition, block, or empty `/type/proc` or `/type/verb` header), distinct from each other. When `/type/name()` precedes the `proc` (or `verb`) group, `/type/proc/name()` is later in the chain and its `..()` calls the override; if the group was already opened earlier, the declaration sits ahead of the override. For global procs, direct calls and `call(/proc/name)()` always run `/proc/name()` wherever it appears, while `/name` remains a distinct proc reference callable via `call(/name)()`.
  - *Source*: [`server/lang/src/objtree.rs`](../server/lang/src/objtree.rs) (`register_proc`, `number_declarations`), [`server/src/interp/types.rs`](../server/src/interp/types.rs) (`proc_slot_info`) · *Diff test*: [`tests/diff/override_before_declaration.dme`](../tests/diff/override_before_declaration.dme).
- **Path of an overriding proc**: `/type/proc/name` is only valid on the type that declares the proc. A redefinition on a subtype is `/sub/name`, that is also how `/sub::name()`, `__PROC__`, `callee.proc` and `json_encode()` print it, while `text2path()` gives `null` for it.
  - *Source*: [`server/src/interp/types.rs`](../server/src/interp/types.rs) (`override_ref`) · *Diff test*: [`tests/diff/override_proc_refs.dme`](../tests/diff/override_proc_refs.dme).
- **`.proc/name` binds when it is compiled**: It stands for the declaration found from the enclosing type upwards by path, then for the global proc. `call(src, .proc/name)()` therefore runs that declaration even when `src` overrides it, unlike `call(src, "name")()`. Relative `.` paths walk up from the enclosing lexical node (`/type/proc` inside a `proc/` declaration, `/type/verb` inside a `verb/` declaration, and `/type` inside an override proc or `var` initializer), matching a declared proc or verb in that same group, a child type, or an overriding proc on the type or a parent by path; a path that finds nothing does not compile. Built-in procs count as nothing (`/mob.proc/Move`), except those of `/database`, `/generator`, `/icon`, `/matrix` and `/regex`, which BYOND's own library defines in DM: `/regex.proc/Replace` works (even when overridden in user code).
  - *Source*: [`server/lang/src/objtree.rs`](../server/lang/src/objtree.rs) (`absolute_path`), [`server/src/interp/types.rs`](../server/src/interp/types.rs) (`proc_slot_info`) · *Diff tests*: [`tests/diff/relative_proc_refs.dme`](../tests/diff/relative_proc_refs.dme), [`tests/diff/relative_proc_names.dme`](../tests/diff/relative_proc_names.dme), [`tests/diff/library_proc_paths.dme`](../tests/diff/library_proc_paths.dme).
- **Disjoint `ref()` / `\ref[]` namespaces**: Objects, lists, strings, resources, and proc refs occupy disjoint hex ref tag ranges; every distinct string and every live list receives a unique reference (used by `/tg/station` element keying).
  - *Source*: [`server/src/interp/mod.rs`](../server/src/interp/mod.rs) (`RefInterner`, `list_ref_string`) · *Diff tests*: [`tests/diff/ref_all_types.dme`](../tests/diff/ref_all_types.dme), [`tests/diff/ref_width.dme`](../tests/diff/ref_width.dme), [`tests/diff/list_ref.dme`](../tests/diff/list_ref.dme).
- **Map pre-init datums & bracket-sized list scheduling**: Initial values on map turfs/areas are constructed before statics, and BYOND does **not** invoke `New()` on datums constructed by those map pre-init values. Bracket-sized declarations (`var/list/a[N]`) schedule using only their dimensions' dependencies, so they can execute before deferred initializers.
  - *Source*: [`server/src/interp/mod.rs`](../server/src/interp/mod.rs) (`map_preinit`), [`server/src/interp/vars.rs`](../server/src/interp/vars.rs) · *Diff tests*: [`tests/diff/init_order_compat.dme`](../tests/diff/init_order_compat.dme), [`tests/diff/init_goon_premap_list.dme`](../tests/diff/init_goon_premap_list.dme).
- **Pronoun macros skip plain values and print nothing without a referent**: `\he`, `\his`, `\him`, `\himself` and `\hers` follow the last embedded atom, so `"[mob] hits [5] \he"` still uses the mob. Text, numbers and non-atom datums are skipped unless they follow an article: after `\the [value]` the value decides — a datum by its own `gender` var (except `/image`, `/mutable_appearance` and `appearance`, which ignore `gender` and resolve as neuter), and anything else as neuter, while `\the [null]` leaves no referent. `\icon[mob]`, `\ref[mob]`, `\roman[n]` and `[n]\th` never count. With no referent the macro prints nothing.
  - *Source*: [`server/src/text.rs`](../server/src/text.rs) (`pronoun_referent`) · *Diff test*: [`tests/diff/text_pronouns.dme`](../tests/diff/text_pronouns.dme).

---

## 3. Movement, Icons, Colors & Resources

- **Maps are built from the bottom row up**: Whatever the order of rows and blocks in the `.dmm`, turfs, areas and mapped atoms are created and listed by `z`, then `y`, then `x`, so `for(var/turf/T in world)` starts at `1,1,1`. Turfs keep this order when `world.maxx` or `maxy` grows, in `world` and in the default area. At startup `New()` runs on areas in order of appearance, on turfs from the last tile back to `1,1,1`, then on movables from the first tile. Turfs added at run time get `New()` from the first one.
  - *Source*: [`server/src/world/map.rs`](../server/src/world/map.rs) · *Diff tests*: [`tests/diff/map_order.dme`](../tests/diff/map_order.dme), [`tests/diff/worldorder.dme`](../tests/diff/worldorder.dme).
- **A smaller `world.maxx`, `maxy` or `maxz` deletes tile by tile**: Cut off turfs remain placed in the map and `area.contents` with `world` still at its old size while each turf's `Del()` runs, then each owned movable on it is detached to `loc = null` right before its own `Del()` (each object before its own contents, with remaining siblings still on the turf). There are no `Exit()` or `Exited()` calls. Any object moved off the turf before its turn (including to `null`, a nullspace container, or an already-cut turf) stays, and movables whose `Del()` bypasses `..()` survive detached in nullspace; cut turfs are always torn down once the pass completes.
  - *Source*: [`server/src/world/map.rs`](../server/src/world/map.rs) (`cut_tiles`) · *Diff test*: [`tests/diff/world_shrink.dme`](../tests/diff/world_shrink.dme).
- **`Move()` to the current turf is silent, to the current container it is not**: `M.Move(M.loc)` returns `1` on a turf without `Exit()`, `Enter()`, `Exited()` or `Entered()`, even if `M` and the turf are dense. When `M.loc` is an object, all four still run on it.
  - *Source*: [`server/src/world/movement.rs`](../server/src/world/movement.rs) (`default_move`) · *Diff test*: [`tests/diff/move_same_loc.dme`](../tests/diff/move_same_loc.dme).
- **`icon.Turn()` tie-breaking on square power-of-two icons**: Stock 516.1689 exhibits angle-specific pixel tie-breaking when rotating square power-of-two icons; DMRun matches it via empirically measured `(x, y)` geometry tables.
  - *Source*: [`server/src/icons/turn.rs`](../server/src/icons/turn.rs), `server/assets/icon-turn-5161689.bin` · *Diff test*: [`tests/diff/turn_angles.dme`](../tests/diff/turn_angles.dme).
- **`get_dist()` without two positions**: The same value twice gives `-1`, even `get_dist(null, null)`. If either side has no turf (`null`, nullspace, an area, a non-atom) the result is infinity, so `get_dist(A, null) <= 1` is false. Different `z` is ignored.
  - *Source*: [`server/src/natives/movement.rs`](../server/src/natives/movement.rs) (`native_get_dist`) · *Diff test*: [`tests/diff/get_dist_same.dme`](../tests/diff/get_dist_same.dme).
- **Icon rasterization (`Multiply`, `Scale`, `Blend`) & `.icon` resource coercion**:
  - 516.1689's Linux rasterizer multiplies complete 16-pixel batches in `f32` and processes the trailing `1..16` pixels separately.
  - `Scale(w, h)` uses nearest-neighbor when upscaling and box-averaging when downscaling, chosen independently per axis.
  - `Blend()` falls back when one side has fewer dirs or animation frames.
  - Assigning `atom.icon = icon_obj` stores a cached resource rather than the live `/icon` object (except on `/icon` itself).
  - *Source*: [`server/src/icons.rs`](../server/src/icons.rs), [`server/src/interp/vars.rs`](../server/src/interp/vars.rs) · *Diff tests*: [`tests/diff/icon_multiply_save.dme`](../tests/diff/icon_multiply_save.dme), [`tests/diff/icon_scale_alpha.dme`](../tests/diff/icon_scale_alpha.dme), [`tests/diff/icon_blend_bounds.dme`](../tests/diff/icon_blend_bounds.dme), [`tests/diff/icon_facings.dme`](../tests/diff/icon_facings.dme), [`tests/diff/fcopy_icon.dme`](../tests/diff/fcopy_icon.dme).
- **Color spaces & diagonal RGBA color matrices**: Forward `COLORSPACE_HCY` conversion uses BYOND's specific green luma weight. An in-range diagonal RGBA color matrix collapses to byte color channels on readback, while cross-channel coefficients or offsets preserve the matrix.
  - *Source*: [`server/src/natives/color.rs`](../server/src/natives/color.rs), [`server/src/appearance.rs`](../server/src/appearance.rs) · *Diff tests*: [`tests/diff/colorspace.dme`](../tests/diff/colorspace.dme), [`tests/diff/color_spaces_arctan.dme`](../tests/diff/color_spaces_arctan.dme), [`tests/diff/alpha_matrix_read.dme`](../tests/diff/alpha_matrix_read.dme).
- **Matrix operands**: `*=`, `/=`, `+=` and `-=` change the left matrix itself, so every variable holding it sees the result. A plain list of six entries works as a matrix (non-numbers count as `0`), `M * null` keeps `M`, any other odd factor gives all zeros, and `2 * M` is just `0`. Unlike `*`, `+`, `-`, and `/` reject non-matrix operands with an error (with `/` also accepting non-zero numbers and, in binary form, vectors). `M ** 2` is `M * M` and `M ** -1` the inverse. Stock accepts those two only as constants, DMRun also from a variable.
  - *Source*: [`server/src/natives/matrix.rs`](../server/src/natives/matrix.rs) · *Diff test*: [`tests/diff/matrix_operands.dme`](../tests/diff/matrix_operands.dme).
- **Built-in appearance and sense vars hold a converted value**: A write stores what the var can hold, not what was written. `alpha = 300` reads `255`, `alpha = 127.5` reads `127`, `density = "a"` reads `1`, `layer = null` reads `0`, `plane = 40000` reads `-25536`, `icon_state = 5` and `name = 5` read `null`, and `transform = list(a, b, c, d, e, f)` reads as a matrix. Compile-time values, map edits, `animate()` and `new /type{var = x}` convert the same way, but `initial()` returns the declared value. `(O.alpha = 300)` yields `300` while `(O.alpha += 300)` yields the stored value. DMRun keeps fractions in `pixel_x`, `pixel_y`, `pixel_w`, `pixel_z`, which BYOND truncates.
  - *Source*: [`server/src/interp/stored.rs`](../server/src/interp/stored.rs) · *Diff test*: [`tests/diff/atom_var_conversion.dme`](../tests/diff/atom_var_conversion.dme).
- **`step_to()` tie-breaking & `sound()` / `image()` optional `loc` skipping**: `step_to()` selects the shortest-path neighbor closest to the target in a straight line. `sound()` and `image()` permit omitting `loc` — a text second argument is interpreted as `icon_state`.
  - *Source*: [`server/src/natives/movement.rs`](../server/src/natives/movement.rs), [`server/src/natives/sound.rs`](../server/src/natives/sound.rs) · *Diff tests*: [`tests/diff/step_to_path.dme`](../tests/diff/step_to_path.dme), [`tests/diff/sound_args.dme`](../tests/diff/sound_args.dme), [`tests/diff/image_new.dme`](../tests/diff/image_new.dme).
- **`world.Export()` HTTP `POST` & JSON/UTF-8 tolerances**: Uppercase `"POST"` in `world.Export()` requires a non-empty associative list. Built-in `json_decode` accepts raw control characters and relaxed syntax; built-in `rust-g` `json_is_valid` enforces the exact 7-container depth limit of rust-g 6.2.0 on 516.1689.
  - *Source*: [`server/src/natives/net.rs`](../server/src/natives/net.rs), [`server/src/natives/json.rs`](../server/src/natives/json.rs), [`server/src/natives/rust_g.rs`](../server/src/natives/rust_g.rs) · *Diff tests*: [`tests/diff/world_export_ext.dme`](../tests/diff/world_export_ext.dme), [`tests/diff/json_wire_values.dme`](../tests/diff/json_wire_values.dme), [`tests/diff/extension_refs.dme`](../tests/diff/extension_refs.dme).

---

## 4. Procs, Control Flow & Overloads

- **Explicit `null` triggers default arguments & self-referential defaults**: Passing `null` for a parameter evaluates its default expression just as if the argument were omitted. The parameter is already in scope while evaluating its default, so `proc/foo(x = x)` reads `null` rather than `src.x`.
  - *Source*: [`server/src/interp/call.rs`](../server/src/interp/call.rs) · *Diff tests*: [`tests/diff/param_self_default.dme`](../tests/diff/param_self_default.dme), [`tests/diff/blankargs.dme`](../tests/diff/blankargs.dme).
- **Operator overload implicit `.` and comparison fallbacks**: Compound assignment overloads (`operator+=`, `operator|=`, etc.) initialize implicit return `.` to `src` and assign the return value back to the LHS — except `operator<<=` and `operator>>=`, which keep `src`. Missing relational overloads fall back to their logical inverse (`<` <-> `>=`, `>` <-> `<=`, `~=` <-> `~!`) and finally to `operator<=>`.
  - *Source*: [`server/src/interp/call.rs`](../server/src/interp/call.rs), [`server/src/interp/eval.rs`](../server/src/interp/eval.rs) · *Diff tests*: [`tests/diff/operator_overloads_full.dme`](../tests/diff/operator_overloads_full.dme), [`tests/diff/dm_operators_syntax.dme`](../tests/diff/dm_operators_syntax.dme).
- **Uncaught runtime errors unwind only the failing proc**: An uncaught runtime error, `CRASH()` or `throw` aborts the current proc and returns the current value of `.` to its caller (`null` when never set), which continues executing. This includes an error in a parameter default. With `sleep` or `waitfor = 0` the usual rules for `.` apply.
  - *Source*: [`server/src/interp/call.rs`](../server/src/interp/call.rs) · *Diff tests*: [`tests/diff/runtimes.dme`](../tests/diff/runtimes.dme), [`tests/diff/runtime_dot.dme`](../tests/diff/runtime_dot.dme).
- **Procs have a shown name next to their path name**: `:name` of a proc or verb value, `callee.name`, `caller.name` and runtime error reports give the `set name` text, or the path name with every `_` as a space (`do_it` is `do it`, `_lead_` is ` lead `). Overrides keep the `set name`, `set desc` and `set category` of the first declaration. `hascall()` (requiring text) and `call(object, "text")` take either name, matched exactly: no other case, no hyphens, no mix of spaces and underscores, and a `set name` replaces the spaced form. When several procs match, the object's current `verbs` go first, newest first, by shown name and then by path name, so a verb with `set name = "clash_me"` hides the proc `clash_me` and a verb, plain proc, or global proc added to `.verbs` can hide the object's own. Removed/materialized verbs still retain verb priority (and shown-over-path precedence) over plain procs. `call("/proc/name")` and `text2path()` take only the path name.
  - *Source*: [`server/src/interp/proc_names.rs`](../server/src/interp/proc_names.rs) · *Diff test*: [`tests/diff/proc_display_names.dme`](../tests/diff/proc_display_names.dme).
- **`..()` in `/world/Error()` prints the exception it is given**: The built-in handler logs `runtime error: ` with the `name`, then the `desc`, which already holds the proc, `usr`, `src` and call stack lines. It works for a direct `world.Error(e)` too, and prints nothing for a value that is not an `/exception` (`throw 5`).
  - *Source*: [`server/src/interp/error.rs`](../server/src/interp/error.rs) · *Diff test*: [`tests/diff/world_error_parent.dme`](../tests/diff/world_error_parent.dme).
- **`/mob/New()` built-in chains into `/atom/New()`**: A user-defined `/mob/New()` calling `..()` continues through to `/atom/New()` rather than stopping at a native `/mob` stub.
  - *Source*: [`server/src/interp/call.rs`](../server/src/interp/call.rs) · *Diff test*: [`tests/diff/mob_new_parent.dme`](../tests/diff/mob_new_parent.dme).
- **`sleep(0)` and `spawn(0)` stay in the tick**: the work goes to the end of the queue and runs again at the same `world.time`, after everything queued earlier, also from a task that was just woken. An endless `sleep(0)` loop hangs BYOND. dmrun runs such work again up to 256 times while the tick budget lasts and continues in the next tick
  - *Source*: [`server/src/tasks.rs`](../server/src/tasks.rs) (`run_scheduler`) · *Diff test*: [`tests/diff/sleep_zero.dme`](../tests/diff/sleep_zero.dme).
- **`else` on a later line binds to the first `if` of its line**: In `if(a) if(b) x` with `else` on the next line, the `else` belongs to `if(a)`, also through inline `for`, `while`, `do`, `spawn` and `try` bodies and inside a `switch` arm. An `else` on the same source line as the inner `if` belongs to the inner one, and a macro expansion counts as one line.
  - *Source*: [`server/lang/src/parser/stmt.rs`](../server/lang/src/parser/stmt.rs) (`parse_if`) · *Diff test*: [`tests/diff/dangling_else.dme`](../tests/diff/dangling_else.dme).
- **`for-in` over non-containers & loop variable exit state**: Iterating over `null`, numbers, text, or paths executes zero iterations without raising an error. Normal loop completion resets the loop variable(s) to `null`, whereas `break` or `goto` preserves the last bound value.
  - *Source*: [`server/src/interp/exec.rs`](../server/src/interp/exec.rs) · *Diff tests*: [`tests/diff/bit_null.dme`](../tests/diff/bit_null.dme), [`tests/diff/for_exit_null.dme`](../tests/diff/for_exit_null.dme).
- **A lone name is a label**: A statement made of one identifier, or an identifier with an indented block, is a label even without its colon and even when a variable has that name. A `goto`, `break` or `continue` to a label that does not exist is a compile error.
  - *Source*: [`server/lang/src/parser/stmt.rs`](../server/lang/src/parser/stmt.rs) (`at_label`) · *Diff test*: [`tests/diff/bare_labels.dme`](../tests/diff/bare_labels.dme).
- **Directives anywhere on a line**: `foo() #endif` closes the branch, also in skipped code. The directive takes the end of the line with it, so afterwards only a new indentation ends the statement. Text after `#else` and `#endif` is ignored, which makes `#else if X` and `#elseif X` a plain `#else`. An open `#if` at the end of the code is fine unless it is being skipped.
  - *Source*: [`server/lang/src/preprocessor.rs`](../server/lang/src/preprocessor.rs) (`directive`), [`server/lang/src/indents.rs`](../server/lang/src/indents.rs) · *Diff test*: [`tests/diff/mid_line_directives.dme`](../tests/diff/mid_line_directives.dme).
- **`goto` scoping**: `goto label` can only unwind to a label declared in the current or an enclosing block.
  - *Source*: [`server/src/interp/mod.rs`](../server/src/interp/mod.rs) · *Diff test*: [`tests/diff/goto.dme`](../tests/diff/goto.dme).
