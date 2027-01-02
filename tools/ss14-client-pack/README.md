# SS14 / OpenDreamClient Static Content Packager & Deterministic Wire Schema Extractor

This directory implements **Route A (Phase 1 / Track S0)** for DMRun's pure-Rust SS14/OpenDream protocol server (`crates/dmrun-ss14/`): a reproducible, 100% clean-room MIT toolchain that builds the static `OpenDreamClient` content zip + ACZ manifest served to official `SS14.Launcher` clients and extracts the exact wire-protocol tables needed by the Rust server.

## Strict MIT-Only License Boundary

- **Client content zip (`Content.Client.zip`)**: Contains **ONLY** MIT-licensed `OpenDreamClient.dll`, `OpenDreamShared.dll` (plus their optional `.pdb` symbol files) and OpenDream's `Resources/` (MIT assets/shaders/interface + Apache-2.0 Noto Sans fonts, plus an optional externally supplied SIL OFL-1.1 / Apache-2.0 CJK fallback font via `--cjk-font`).
- **Zero RobustToolbox / GPL-3.0 binaries bundled**: `RobustToolbox` is cloned **only inside an ephemeral build workdir** (`/tmp/...`) during compilation so `OpenDreamClient` can compile against `Robust.Shared`/`Robust.Client` APIs and `SchemaExtractor` can inspect the resulting assemblies. `build-client-pack.sh` enforces an allowlist/blocklist guard and re-verifies the output zip to guarantee zero `Robust.*.dll`, `SpaceWizards.*.dll`, `Lidgren.*`, or native binaries ever leak into `Content.Client.zip` or `acz/manifest.txt`.
- **Official runtime delivery**: Official `SS14.Launcher` downloads the RobustToolbox engine runtime matching `engine_version` directly from Space Wizards' CDN, then fetches our static MIT `OpenDreamClient` content pack via ACZ (`manifest.txt` + content download).
- **Pure-Rust server**: `crates/dmrun-ss14/` consumes only the generated compact JSON wire schema under `schema/` — zero `.NET` and zero GPL-3.0 code on the DMRun server.

## Files

| Path | Purpose |
| --- | --- |
| `pin.json` | Pinned `OpenDreamProject/OpenDream` commit, `RobustToolbox` submodule commit, `engine_version`, `fork_id`, and license metadata. |
| `patches/` | Reproducible MIT unified diff patches applied onto the pinned `OpenDreamClient` source tree before compilation (zero wire-schema / `[NetSerializable]` / `NetMessage` / `Component` changes; verified IL-sandbox-clean against `Robust.Client 299.2.2`). |
| `build-client-pack.sh` | Reproducible end-to-end builder: clones pinned upstream into temp workdir, resets cleanly and applies `patches/*.patch`, builds `OpenDreamClient` (`Release`, `FullRelease=True`), creates reproducible `Content.Client.zip` + `acz/manifest.txt` (`Robust Content Manifest 1` with uppercase BLAKE2b-256 hashes, optionally bundling `--cjk-font`), verifies zero GPL/engine leakage, and runs `SchemaExtractor`. |
| `SchemaExtractor/` | Self-contained .NET 10 console inspector (`SchemaExtractor.csproj` + `Program.cs`) that loads the compiled assemblies via `AssemblyLoadContext` and runs the exact `ClientReflectionManager`, `ComponentFactory.DoAutoRegistrations()` + `GenerateNetIds()`, and `NetSerializer.Serializer` initialization sequence used by `OpenDreamClient`. |
| `schema/opendream_<engine_version>.json` | Checked-in deterministic wire schema consumed by `crates/dmrun-ss14/`. |

## Rebuilding the Static Client Pack & Wire Schema

Requires `.NET 10 SDK` (`dotnet`), `git`, and `python3`.

```bash
./tools/ss14-client-pack/build-client-pack.sh \
    --out /tmp/ss14-client-pack-out \
    --schema-out ./tools/ss14-client-pack/schema/opendream_299.2.2.json
```

Useful options:
- `--out <dir>`: Directory where `Content.Client.zip`, `acz/manifest.txt`, `acz/manifest.hash`, `acz/content/...`, and `metadata.json` are written (keep outside git!).
- `--schema-out <path>`: Destination for the deterministic wire schema JSON.
- `--workdir <dir>`: Explicit temp clone/build directory (auto-created in `/tmp` and cleaned up on exit by default).
- `--keep-workdir`: Retain `--workdir` after completion for debugging or fast iterative rebuilds.
- `--cjk-font <path>`: Optional path to an external `.ttf` or `.otf` CJK fallback font (e.g., SIL OFL-1.1 `fusion_pixel_10px_zh_hans.ttf` or `NotoSansSC-Regular.ttf`). Bundled into `Content.Client.zip` and `acz/manifest.txt` as `Fonts/CJK-Fallback.ttf` (or `.otf`) and recorded in `metadata.json`. Do not commit large binary font files to git; supply them at pack build time.

Example with a CJK fallback font (for Chinese SS13 servers such as TianGuan13):

```bash
./tools/ss14-client-pack/build-client-pack.sh \
    --out /tmp/ss14-live-pack \
    --cjk-font /path/to/fusion_pixel_10px_zh_hans.ttf
```

## MIT Patches (`patches/`)

All patches under `patches/` are MIT-licensed, strictly scoped to `OpenDreamClient`, keep the wire schema (`SerializerTypesHash` and `ComponentNetIdsHash`) 100% bit-identical to upstream, and pass official `Robust.Client 299.2.2` IL sandbox verification:

| Patch | Summary |
| --- | --- |
| `0001-fix-interface-element-logger-nre.patch` | Injects `ILogManager` into `InterfaceElement` with a null-guarded warning log in `PopulateElementDescriptor`, preventing a `NullReferenceException` from static `Logger.GetSawmill(...)` on RobustToolbox 299.2.2 when an unknown BYOND/TGStation DMF/winset property is encountered. |
| `0002-cjk-font-stack-fallback.patch` | Adds `DreamFontHelper.CreateFont(...)` to wrap the primary Latin `VectorFont` with `/Fonts/CJK-Fallback.ttf` (or `.otf`) in a `StackedFont` when bundled via `--cjk-font` (falling back identically to plain `VectorFont` when absent), and wires `DreamStylesheet`, `MapTextRenderer`, `TagFont`, `MainMenuControl`, and `ConnectingControl`. |
| `0003-winget-focus-and-auto-screenshot.patch` | Implements special `WinGet` `"focus"`, adds DreamSeeker-compatible dotted ID suffix fallback in `FindElementWithId` (e.g. `info.info_child`), masks `DreamValueType.Null` and null-pads omitted trailing optional arguments in `RunCommand` verb invocation, implements `SaveScreenshot(openDialog: false)` via sandbox-safe `UserData /Screenshots/`, and adds the sandbox-safe `od_screenshot [filename] [final\|map] [delay_secs]` console command (with `Timer.Spawn` scheduling and `opendream.interface` logging). |
| `0004-browser-cache-memory-and-favicon.patch` | Adds a thread-safe `ConcurrentDictionary<string, byte[]>` write-through memory cache to `DreamResourceManager`, fixes the CEF IO-thread `_netManager.ProcessPackets()` threading bug in `EnsureCacheFile` using per-request `TaskCompletionSource<bool>` waiters signaled from the main thread (and cleaned up on disconnect/error), serves cached browser assets in `ControlBrowser` from `MemoryStream` first before disk fallback, immediately returns `404 NotFound` for missing `/favicon.ico`, and downgrades missing `/asset_data.json` and `.ttf`/`.otf`/`.woff`/`.woff2` fallback font probe logs from `Error` to `Debug`. |
| `0005-rendering-and-ui-polish.patch` | Fixes `DreamSoundEngine.StopChannel(0)` (`sound(null)` stop-all) and out-of-range audio channel `IndexOutOfRangeException` crashes in `StopChannel`/`PlaySound`; fixes the `RendererMetaData.CompareTo` plane-master self-comparison bug (`IsPlaneMaster.CompareTo(other.IsPlaneMaster)`), RenderSource/RenderTarget anti-symmetry, and `Reset()` `Flick` leak; propagates `Master.AlphaToApply` and avoids double `ColorMatrix` application in `DreamPlane.Draw` (and double-apply for non-`*` render-target plane masters); downgrades benign `WinSet` `Invalid element` and `.configure` log spam to `Debug`; fixes `DreamViewOverlay.EntitiesInView` unbounded growth and `ClientAppearanceSystem._appearanceLoadCallbacks` retention leaks; and removes per-frame rendering hot-path allocations (`Planes.Keys.Order()`, plane-master `ShaderInstance.Duplicate()`, `ViewAlgorithm.Tile` & `vis_contents`/`KeepTogetherGroup` pooling, `DreamIcon` `canSkipFullRender` alpha fast path & `GetAnimationFrame` LINQ removal, cached `Appearance`, `Matrix3x2.IsIdentity` fast path, `DMISpriteSystem.IsVisible` early-out, and `DMIResource` `TryGetValue`). |
| `0006-rendering-shaders-particles-maptext.patch` | Fixes `DreamFilter.Used` dictionary hash corruption & `ShaderInstance` leaks, adds `IDisposable` + LRU eviction to `RenderTargetPool` / `DreamViewOverlay` / `MapTextRenderer` (256-entry LRU + CJK wrapping + MouseMap separation), fixes `KEEP_TOGETHER`/`FLOAT_PLANE`/`vis_contents`/5th-row `ColorMatrix`/`override` `client.images` & `NetEntity`-keyed `ClientImagesSystem`/`ClientScreenOverlaySystem`, fixes `drop_shadow`/`colormatrix`/`blend*`/`alpha`/`blur`/`displacement`/`outline`/`blendinsetoverlay` shaders + PlaneMaster premultiplied alpha + identity blend fast paths + all 8 missing BYOND filter shaders (`wave`, `ripple`, `motion_blur`, `radial_blur`, `angular_blur`, `rays`, `bloom`, `layer`), fixes `DreamIcon` caching/flick/`animate()` (`EASE_IN`/`EASE_OUT`, `Delay`, `Duration <= 0`, `Rewind`), fixes `AtomGlideSystem` O(1) lookup/`ParentChanged`/`LongGlide`, fixes particle NREs/leaks/physics/spawn accumulator, and switches MouseMap picking to monotonic 24-bit IDs. |
| `0007-resources-audio-lifecycle.patch` | Fixes `MsgSoundQuery` crashes (`GetAudioLength("")`, disposed `PlaybackPosition`), stale `_audioSystem` across reconnects, async `RxSound`/`StopChannel` races, and `ResourceSound` OpenAL buffer leaks; fixes `DMIResource` `Image<Rgba32>`/`OwnedTexture` leaks, cursor crop rectangle, and per-state dictionary allocations (direct 1-dir / array lookup + `HashSet` `OnUpdateCallbacks`); fixes `DreamResourceManager` full disconnect cleanup, `MsgNotifyResourceUpdate` ACZ/in-flight races, thread-safe `_cacheDirLock` & flat `browse_rsc` path parity, 64 MiB LRU memory cache & per-window ephemeral `browse` HTML; buffers early `MsgAllAppearances` in `EntryPoint`, resets interface on `InGameState.Shutdown()`, and fixes `MainMenuState` error popups, username persistence, and infinite redial loops. |
| `0008-input-macros-verbs-statpanel.patch` | Fixes stuck `ANY`/`KeyDown` keys across focus loss, Alt-Tab, CEF/chat focus, and macro switches + unsubscribes `FirstChanceOnKeyEvent` on reconnect; fixes `ClientVerbSystem` inverted `LocalEntity` null check (restoring world `view`/`range` verbs), `oview`/`orange`, and multi-arg target verbs; coalesces `MouseMove` picking to eliminate per-event `glGetTexImage` GPU stalls, fixes hover before first click, HiDPI right-click, multi-button/Shift+Click races, and 1-indexed `icon-x`/`icon-y`; fixes `ContextMenuPopup`/`VerbMenuPopup` overflow/measuring/cleanup; eliminates `ControlInfo` per-second full stat re-parse & 15× `RefreshVerbs()` rescans; fixes `VerbPanelGrid` divide-by-zero, `ScalingViewport` resize FBO thrashing & zoom modes, and `InterfaceMenu` dynamic updates. |
| `0009-interface-cef-html-prompts.patch` | Fixes permanent CEF browser & GPU texture leak on popup/window close (`AlwaysActive = false` + handler removal in `ControlBrowser.Shutdown()`), moves XHR `MsgTopic` off the CEF IO thread, queues JS while `IsLoading`, fixes `HandleEmbeddedWinset` double-decode/quote corruption & `HandleEmbeddedWinget` `*`/JSON escaping, adds `focus` release/grab, `hubStorage` `.length`/`.key`, external link routing, and clipboard shortcuts; fixes `DreamInterfaceManager.Reset()` reconnect crash, multi-line `\n` macros, CJK global `WinSet`, `WinClone`/`WinExists`, `CursorHolder` disposal, and `TextCursorSelect` sub-comb; caches `DreamFontHelper` fonts (eliminating 6,000+ FreeType allocs/sec), hardens `HtmlParser` + adds MIT HTML tag handlers & `OutputControl` `MaxLines`/auto-scroll + `AppearanceControl` disposal, defaults `Splitter` width to 5px, and fixes `ControlWindow`/`ControlBar`/`ControlButton`/`ControlTab` and all prompt windows (preventing DM `input()`/`alert()` hangs). |
| `0010-rendering-hotpath-optimizations.patch` | Dense active-slot particle compaction & active-range sorting in `ParticlesManager` + `Count == 0` fast paths; recycled FBO `IRenderTexture` pooling, scratch buffer reuse, and premultiplied transparent-black (`new Color()`) RT clearing in `MapTextRenderer` to prevent GPU FBO thrashing and additive white halos during chat speech-bubble floods; 1-frame static animation completion & cached frame/AABB fast paths in `DreamIcon`; flat 6-slot `ShaderInstance[]` blend lookup, identity-matrix/ignoreColor fast paths, reused scratch buffers, and premultiplied transparent-black (`new Color()`) RT clearing in `DreamViewOverlay.ProcessKeepTogether` (eliminating `Color.Transparent` `(1,1,1,0)` 288×288 white silhouette wash over underlying sprites), `ClientImagesSystem`, and `ClientAppearanceSystem`. |
| `0011-browse-rsc-sandbox-cache-and-cef-uiscale.patch` | Fixes official `FULL_RELEASE` `WritableDirProvider.CheckSafeName` rejecting `.js`/`.css`/`.html`/`.ttf`/`.woff2` `browse_rsc` assets (which broke TGChat `tgui-panel.bundle.js`, `statbrowser`, TGUI, and web fonts) by caching in memory first and persisting disk entries under sandbox-safe `.dat` filenames and underscore-sanitized server directory names; pins `DisplayUIScale = 1.0f` and `ResAutoScaleEnabled = false` in memory during `EntryPoint.PreInit()` (without saving over shared SS14 `client_config.toml`) to prevent `Robust.Client.WebView` 288.1.0's `PixelSize` vs `1.0x` CEF OSR mismatch from shrinking browsers to `1/UIScale` with uninitialized VRAM strips. |

## How `crates/dmrun-ss14/` Consumes `schema/opendream_<ver>.json`

The checked-in schema JSON eliminates any manual guesswork or wire drift between the pure-Rust server and the pinned `OpenDreamClient` binary:

1. **Handshake verification**:
   - `engine_version` & `fork_id` populate `/info` and `/status` for `SS14.Launcher`.
   - `serializer_types_hash` (`NetSerializer.Serializer.GetSHA256()`) and `component_net_ids_hash` (`ComponentFactory.GetHash(true)`) provide ground-truth compatibility anchors.
2. **StringTable / `NetMessage` registration (`net_messages`)**:
   - Lists every concrete `NetMessage` subclass across `Robust.Shared`, `Robust.Client`, `OpenDreamShared`, and `OpenDreamClient` with its exact `msg_name`, `msg_group`, `delivery_method`, `sequence_channel`, and `is_handshake_raw` flag.
3. **Component NetIDs (`component_net_ids`)**:
   - Exact `0..N-1` `net_id -> { name, component_type, state_type, state_type_id, delta_state_types }` table directly from `ComponentFactory.GenerateNetIds()` (`StringComparer.Ordinal` over networked component names).
4. **NetSerializer TypeIDs (`net_serializer_types`)**:
   - Exact `type_id -> { full_name, assembly, is_value_type, is_sealed, is_enum, underlying_type, serializer_kind, element_type/key_type/value_type, fields }` table directly from `NetSerializer.Serializer.GetTypeMap()` using `RobustSerializer.Initialize()`'s exact root discovery and `CustomTypeSerializers`.
   - Distinguishes `GenericSerializer` (reflected instance fields in exact base-to-derived `StringComparer.Ordinal` order), `NetComponentDeltaStateSerializer` (`ulong` bitmask + `[NetworkedDeltaField]` index order), and built-in/custom serializers (`ListSerializer`, `HashSetSerializer`, `DictionarySerializer`, `NetListAsArraySerializer`, `NullableSerializer`, `ArraySerializer`, `EnumSerializer`, `PrimitivesSerializer`, `NetMathSerializer`, `RobustMappedStringSerializer`, etc.).
5. **Core wire type layouts (`core_type_layouts`)**:
   - Explicit quick-reference field layouts for key RobustToolbox and OpenDream wire types (`GameState`, `EntityState`, `ComponentChange`, `SessionState`, `MetaDataComponentState`, `TransformComponentState`, `TransformComponentDeltaState`, `MapComponentState`, `MapGridComponentState`, `MapGridComponentDeltaState`, `ChunkDatum`, `Tile`, `DMISpriteComponentState`, `DreamMobSightComponentState`, `NewAppearancesEvent`, `RemoveAppearancesEvent`, `AtomClickedEvent`, `AtomDraggedEvent`, `ExecuteVerbEvent`, `AllVerbsEvent`, `RegisterVerbEvent`, `UpdateClientVerbsEvent`, `AddScreenObjectEvent`, `RemoveScreenObjectEvent`, `FlickEvent`, `AnimationEvent`, all `DreamFilter` subclasses, and core enums).
