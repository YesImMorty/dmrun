import type { MovementFrameDecision } from './movement-telemetry.js';
import { reloadGamePage } from './exit-confirmation.js';
import { ContextMenu } from './context-menu.js';
import { installCustomSelectObserver } from './custom-select.js';
import { buildPromptList } from './prompt-list.js';
import { startAuth } from './auth.js';
import { backingSize, worldBackingSize, worldEffects, protectPresentation, hasNativeWorldSurfaces, type MapSize } from './graphics-quality.js';
import { serverPath } from './server-path.js';
import { inflateRawBytes, rawInflater, socketUrl, SocketDecoder } from './socket.js';
import { ViewRescue, type RescueWire } from './view-rescue.js';
import { ViewQuicSocket, viewQuicOffer } from './view-quic.js';
// dmrun browser client: renders the server's view of the map from DMI sprite
// sheets and relays input. Protocol is JSON over WebSocket (see server/src/net.rs).

import { applyColorMatrices, applyColorMatrix, colorMatrix, type Color, type Matrix } from './color.js';
import { compose, inversePoint, withTransform, type Transform } from './transform.js';
import { RenderRevisions, RenderSurfaceCache, cacheKey, computeOverscanPlanes, drawOpKey, invalidateOpKey, sameItems, selectActiveGameColorPlate, filterSources, isGameColorPlate, planeContents, spriteBatchKey, type RenderNode } from './render-cache.js';
import { drawMultiply } from './blend.js';
import { BACKGROUND_LAYER, compareDepth, compareDrawOps, orderGroupedDrawOps, SIDE_MAP, sideMapGlideRowDelta, sortDrawOps, TOPDOWN_LAYER } from './layer.js';
import { drawTileGrid, tileGrid } from './tile-grid.js';
import { alphaMaskOffset } from './mask.js';
import { buildFogGrid, freezeSurface, isFullXray, ordinaryEye, SEE_MOBS, SEE_OBJS, SEE_TURFS, sightShadeAtlas, sightShadeBlocks, sightShadeCells, sightShadeFades, sightShadeLights, SurfaceMemory, SURFACE_PAGE_TILES, xrayRevealsOp, type RememberedSurface } from './sight-shade.js';
import { applyBloom, bloomOptions, hasAuthoredBloom } from './filter-bloom.js';
import { applyPoses, applyRows, ViewAppearances } from './view-delta.js';
import { displaceCanvas, GLCompositor, SoftwareWebGL } from './gl-compositor.js';
import { WebGPUCompositor } from './wgpu-compositor.js';
import { canvasGpuInfo, WebGPUUnavailable, type GpuInfo, type WebGPUStatus } from './gpu-info.js';
import type { GPUBackend, GPUFallback, GPUFogSpec, GPUPlane, GPUPlaneFilter, GPUPlaneOperation, GPUSprite, GPUSurface, SurfaceClip } from './gpu-types.js';
import { compileGPUFilters, finiteVector, GLPlaneGraph, gpuBlendFallback } from './gl-graph.js';
import { GLTextures } from './gl-textures.js';
import { SoundPlayer } from './sound.js';
import { CameraFollow, FrameClock, FramePacer, MapFeedback, PerformanceMeter, reducedMotion, wireBytes } from './game-feel.js';
import { loadFonts, maptextDomPosition, maptextRasterPosition, maptextRevision, maptextStyle, maptextSurfaceNodes, MaptextLayer, setMaptextCss, skinFontFaces, tooltipFontFaces, decodeInlineImages, type MaptextItem } from './maptext.js';
import { appearanceEnd, sample } from './animate.js';
import { bindAnimation, type AnimationBinding } from './scene-animation.js';
import { SkinWindows } from './skin-windows.js';
import { DevTools } from './devtools.js';
import { ParticleEmitter, particleColor, projectParticle, projectParticleCorners, type InterpolatedParticle, type Particle, type ParticleSpec } from './particles.js';
import { parseParticleCommand } from './particle-command.js';
import {
  autologin, computerId, connection, focusGameControl, labelControl, login, mapDisplaySize, nameRefused, nameToken,
  onPlayerSettingsChange, pendingRejoin, playerSettings, reconnectGame, rendererPreference, reloadClient, replacedElsewhere, resolveLoopbackAutoconnect, revealDockedPanel,
  saveNameToken, serverRebooting, setGameInputMode, setLocale, setPerformanceSample, setPlayerMetrics, setSummaryReader, setSkinSidebarWidth, showInitialStatusPanel, trackWorldEntry, translatedText, whenWorldOpens,
  type CanvasFallbackReason, type Locale, type PlayerSettings, type RendererPreference,
} from './shell.js';
import { $ } from './dom.js';
import { DmrbDecoder, dmrbNeedsInflate, isDmrbFrame, type App, type AppearanceFilter, type Atom, type ScreenObj, type ServerMsg, type ViewDelta, type ViewMsg } from './protocol.js';
import { alphaAt, assetRevision, invalidateSprites, resourceQuery, blendMode, failedIcon, flatten, flattenState, flickDuration, frameIndex, icon, icons, opFrameIndex, PARTICLE_DOT, rawPixels, requestRawPixels, SceneAtlasPrefetch, SpriteTimelines, tint, TILE, type ClipAnchor, type DrawOp, type LoadedIcon, type MaptextOp, type SpritePlayback } from './sprites.js';
import { computePlaneHitModes, departingViewEdge, glideAt, isSecondaryMapScreenLoc, screenPositions, subMapFitBox, subMapOps, type PlaneHitMode } from './view.js';
import { cacheResourceUrl, safeStyle, sanitize } from './sanitize.js';
import { activeSkinMacros, controlBox, dockedBrowserPanel, editSkinMacros, isDetachedParent, isMacroMainControl, isSkinActionPropertyUpdate, loadSkinMacros, mapOverlayControls, parseParams, parseWinsetParams, skinBrowserAliases, skinCommandLines, skinControlDefaults, skinFlag, skinMacroProperty, skinMacroWildcardProperties, skinTopActionButtons, skinWindowOptions, type MapControl, type Skin } from './skin.js';
import { browserGeometry, createReplacementFrame, extractExternalIframe, extractExternalRedirect, floatingPosition, hiddenBrowserGeometry, isDockedBrowserReadyMessage, isDragZonePayload, isIframeDragMovePayload, isIframeDragStartPayload, isIframeHotkeyPayload, isIframeWalkMessage, TguiDirections, isSubMapSyncPayload, prepareDocument, startIframeMoveDrag, startParentWindowDrag, windowBox, type DragZoneRect, type IframeDragStartPayload, type IframeMoveDragHandle, type SubMap, type SubMapSyncPayload, type Win } from './browse.js';
import { FloatingWindowManager, type WindowBounds } from './window-manager.js';
import { nameRestoreButton, windowButton, windowRestoreButton } from './window-chrome.js';
import { canvasSurfaceClip, clipFilteredSurface, drawSubmapFrame, particleSurfaceClip, placeParticleClip, shiftSurfaceClip, submapClip, withSurfaceClip } from './submap-renderer.js';
import { MapCursor } from './map-cursor.js';
import { MAX_STEP_INTERVAL_MS, MAX_THROW_GLIDE_TILES, stepGlide, throwGlide, trajectoryGlide, type StepGlide } from './movement-glide.js';
import type { SlowFrameStages, SocketReceipt } from './movement-telemetry.js';
import { MapFrameMotion } from './map-frame-motion.js';
import { bindChatHistory, bindCommandBar, showCommands } from './command-panel.js';
import { GameInput, compositionGuard, isCompositionKey, macroCommand, mouseButton, screenLoc } from './input.js';

export { mapOverlayControls, controlBox } from './skin.js';

const NO_COLORS: readonly Color[] = [];
const OVERSCAN_TILES = 2;
const OVERSCAN = OVERSCAN_TILES * TILE;

interface GameWindow extends Win {
  id: string;
  title?: string;
  browseSize?: string;
  restoreButton?: HTMLButtonElement;
  minimizeButton?: HTMLButtonElement;
  closeButton?: HTMLButtonElement;
  canClose?: boolean;
  disabled?: boolean;
  providesInput?: boolean;
}

type SurfaceScale = readonly [number, number];
const UNIT_SCALE: SurfaceScale = [1, 1];

class ProtocolError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'ProtocolError';
  }
}

type FrameOutput = { func: string; text: string; single?: true };
type FrameState = {
  gen: number; ready: boolean; dockReady: boolean; queue: FrameOutput[];
  geometrySequence: number; geometryRevision: number; commitRaf?: number;
};

// Runs in the opaque-origin browse document. Preserve media the game muted itself.
function installFrameMute(muted: boolean) {
  const changed = new Set<HTMLMediaElement>();
  function mute(media: HTMLMediaElement) {
    if (muted && !media.muted) {
      changed.add(media);
      media.muted = true;
    }
  }
  function update() {
    if (muted) document.querySelectorAll<HTMLMediaElement>('audio,video').forEach(mute);
    else {
      for (const media of changed) media.muted = false;
      changed.clear();
    }
  }
  document.addEventListener('play', e => { if (e.target instanceof HTMLMediaElement) mute(e.target); }, true);
  window.addEventListener('message', e => {
    if (e.source !== parent || typeof e.data?.dmrunMuted !== 'boolean') return;
    muted = e.data.dmrunMuted;
    update();
  });
  update();
}

const WEBGPU_STARTUP_GRACE_MS = 500;

function isCosmeticPlaneFilter(type: string | undefined): boolean {
  return type === 'blur' || type === 'bloom' || type === 'drop_shadow' || type === 'outline'
    || type === 'angular_blur' || type === 'radial_blur' || type === 'motion_blur';
}

interface ParticleSlotBinding {
  emitter: ParticleEmitter;
  spec: ParticleSpec;
  base: DrawOp;
  originX: number;
  originY: number;
  clip: ClipAnchor;
  baseLinear: Transform | undefined;
  plane: number;
  anchorSeq: number;
  sortKey: DrawOp;
  slots: DrawOp[];
  opsHint: number;
  planeHint: number;
}

function spliceRange<T>(list: T[], start: number, deleteCount: number, items: readonly T[]): void {
  if (!items.length) {
    if (deleteCount > 0) list.splice(start, deleteCount);
    return;
  }
  if (items.length <= 1024) {
    list.splice(start, deleteCount, ...items);
    return;
  }
  const tail = list.slice(start + deleteCount);
  list.length = start;
  for (let i = 0; i < items.length; i++) list.push(items[i]);
  for (let i = 0; i < tail.length; i++) list.push(tail[i]);
}

const ZERO_OFFSET = [0, 0] as const;

class Game {
  private flicks = new Map<number, { icon: string; state: string; playback: SpritePlayback; queued: number }>();
  private spriteTimelines = new SpriteTimelines();
  private lastAnimationSample: number | null = null;
  private emitters = new Map<string, ParticleEmitter>();
  private particleSlots = new Map<ParticleEmitter, ParticleSlotBinding[]>();
  private subMapEmitters = new Set<ParticleEmitter>();
  private dirtyParticleEmitters = new Set<ParticleEmitter>();
  private particleAssetRevision = -1;
  ws: WebSocket;
  view: ViewMsg | null = null;
  private atlasPrefetch = new SceneAtlasPrefetch();
  private lastWalkingStep = -Infinity;

  private walking(now: number): boolean {
    return this.input?.walking || now < this.lastWalkingStep + Math.max(120, (this.view?.tl ?? 1) * 200);
  }
  canvas = $<HTMLCanvasElement>('view');
  ctx = this.canvas.getContext('2d')!;
  out = $<HTMLDivElement>('out');
  private readonly appendChat = bindChatHistory(this.out);
  verbs: string[] = [];
  windows = new Map<string, GameWindow>();
  private frameOutput = new WeakMap<HTMLIFrameElement, FrameState>();
  private activeIframeDrag?: IframeMoveDragHandle;
  /** Sprites of the current view, in draw order. */
  ops: DrawOp[] = [];
  private mouseOps: DrawOp[] = [];
  private painted = false;
  private priorPick?: {
    ops: DrawOp[]; masters: Map<number, App>; planeHitModes: Map<number, PlaneHitMode>; groups: Map<number, DrawOp>; view: ViewMsg;
    glides: Map<number, StepGlide>; camera: [number, number]; phase: [number, number]; now: number;
  };
  private pickGroups = new Map<number, DrawOp>();
  private planeHitModes = new Map<number, PlaneHitMode>();
  sounds = new SoundPlayer((file) => serverPath(`/rsc/${file.split('/').map(encodeURIComponent).join('/')}${resourceQuery(file)}`));
  /** Secondary map controls (BYOND `type=map`, e.g. tgui's character preview), by id. */
  subMaps = new Map<string, SubMap>();
  /** Sprites of screen objects placed on secondary maps ("id:x,y"), by lowercased map id. */
  subOps = new Map<string, DrawOp[]>();
  private subFrames = new WeakMap<SubMap, { ops?: DrawOp[]; assets: number; width: number; height: number }>();
  private subOrders = new WeakMap<DrawOp[], { ops: DrawOp[]; subAnchors: Map<number, DrawOp> }>();
  masters = new Map<number, App>();
  planeCanvas = document.createElement('canvas');
  pipelineCanvases = new Map<number, HTMLCanvasElement>();
  pipelineRevisions = new RenderRevisions();
  pipelineRendered = new Map<number, number>();
  pipelineTinted = new RenderSurfaceCache<HTMLCanvasElement>(32 * 1024 * 1024);
  pipelineSprites = new RenderSurfaceCache<{ canvas: HTMLCanvasElement; x: number; y: number }>(64 * 1024 * 1024);
  lastPipelineOps: DrawOp[] | null = null;
  private animatedOps: DrawOp[] = [];
  private lastAnimOps: DrawOp[] | null = null;
  private lastAnimAssetRev = -1;
  /** The legacy info panel tab the player picked. */
  statTab: string | null = null;
  /** The server clock (world.time at `at`) and when the view's animations end. */
  clock: { wt: number; at: number } | null = null;
  animEnd = -Infinity;
  private structuralAnimationEnd = -Infinity;
  private bindings: AnimationBinding[] = [];
  private dirtyPlanes = new Set<number>();
  private animationRevisions = new Map<number, number>();
  private leafIcons = new WeakMap<DrawOp, { revision: number; icon: LoadedIcon; state: LoadedIcon['meta']['states'][string] }>();
  private stableSpriteFrame = 0;
  private readonly stableWorldSprites = new WeakMap<DrawOp, {
    asset: number; raw: boolean; image: HTMLImageElement; os: boolean; frame: number; sprite: GPUSprite;
  }>();
  private leafColors = new WeakMap<Color[], { matrix?: Matrix; needsRaw: boolean }>();
  private staticRows = new WeakMap<Atom, {
    revision: number; sequence: number; count: number; ops: DrawOp[]; hits: DrawOp[]; texts: MaptextOp[]; relocatable: boolean; sideMap: boolean;
  }>();
  private screenRows = new WeakMap<ViewMsg['screen'][number], {
    rx: number; ry: number; pipeline: ViewMsg['pipeline']; positions: [number, number][]; rows: Atom[]; grid: [number, number] | null;
  }>();
  private orderSlots: DrawOp[] = [];
  /** Only relocatable static slots can have a different rank in this layout. */
  private opOrder = new Map<DrawOp, number>();

  private drawSequence = (op: DrawOp) => this.opOrder.get(op) ?? op.seq;
  private animationRevision = 0;
  /** maptext boxes of the current view and the layer that draws them. */
  maptexts: MaptextOp[] = [];
  private lastMaptextRevision = -1;
  maptextLayer = new MaptextLayer($<HTMLDivElement>('maptext'), (html) => this.sanitizeOutput(html));
  /** Atoms sliding to their new tile, by atom id, and the eye's own slide. */
  glides = new Map<number, StepGlide>();
  /** Non-zero SIDE_MAP glide row deltas baked into the current `this.ops` layout. */
  private glideSideRows = new Map<number, number>();
  // Resolved views are immutable. Reuse the previous step's position index
  // rather than rebuilding both sides of every adjacent movement.
  private readonly glideRows = new WeakMap<ViewMsg, { synthesizeEye: boolean; rows: ReadonlyMap<number, Atom> }>();
  private camera = new CameraFollow();
  private followCameraOffset: [number, number] = [0, 0];
  private cameraOffset: [number, number] = [0, 0];
  private feedback = new MapFeedback($('view-feedback'));
  private frameClock = new FrameClock();
  private framePacer = new FramePacer();
  private performanceMeter = new PerformanceMeter();
  private departingAtoms: Atom[] = [];
  /** The time the current frame is drawn for (glides are sampled at it). */
  frameNow = 0;
  private readonly frameMotion = new MapFrameMotion();
  private readonly physicalCamera = new URLSearchParams(location.search).get('cameraPhase') !== '0';
  private readonly motionCadence = new URLSearchParams(location.search).get('motionCadence') !== '0';
  private phaseRelay?: DrawOp;
  private cameraPhase: [number, number] = [0, 0];
  private drawsEye = false;
  private mapFormat?: number;
  private surfaceLighting = false;
  private surfaceFov = false;
  private frameDecision: MovementFrameDecision = 'initializing';
  private readonly surfaceMemory = new SurfaceMemory();
  private presentedSurfaces?: { view: ViewMsg; now: number; offset: [number, number]; lighting: boolean; webgpu: boolean };
  private shadeGeometry?: { key: string; cells: (ReturnType<typeof sightShadeCells>[number] & { memory?: RememberedSurface })[] };
  private shadeLights?: { view: ViewMsg; tones: Int8Array; key: string };
  private fogGridSurface?: GPUSurface;
  private fogGridKey = '';
  private readonly atomRows = new WeakMap<ViewMsg, ReadonlyMap<number, Atom>>();
  /** The object under the pointer (MouseEntered/MouseExited). */
  private hovered = 0;
  private hoverPoint?: Pick<MouseEvent, 'clientX' | 'clientY' | 'shiftKey' | 'ctrlKey' | 'altKey'>;
  private hoverGeometryChanged = false;
  lastPipelineAssets = -1;
  private frameIndices = new Int32Array(0);
  /** Unsupported sprite-filter types already reported to the console. */
  private warnedSpriteFilters = new Set<string>();
  private warnedMaptextTaint = false;
  private gpu: GPUBackend | null = null;
  private activeGpuInfo?: GpuInfo;
  private readonly search = new URLSearchParams(location.search);
  private readonly localLighting = this.search.get('localLighting') === '1';
  private readonly stableSpriteCommands = this.search.get('stableSpriteCommands') !== '0';
  private settings = playerSettings();
  private gpuMode: RendererPreference = rendererPreference(this.search, this.settings.display.renderer);
  private gpuFallback?: GPUFallback;
  private canvasFallback?: CanvasFallbackReason;
  private attemptedWebGPU = false;
  private webgpuStartup?: Promise<void>;
  private webgpuGrace?: ReturnType<typeof setTimeout>;
  private pendingWebGPU?: GPUBackend;
  private webgpuStatus?: WebGPUStatus;
  private webgpuPresented = false;
  private gpuGraph: GLPlaneGraph | null = null;
  private gpuTextures: GLTextures | null = null;
  private gpuRevisions = new RenderRevisions();
  private indexedScene?: ReturnType<Game['indexScene']>;
  private glideIdsVersion = 0;
  private loggedUnsupportedOpFilters = new Set<string>();
  private planeInputs = new WeakMap<DrawOp[], {
    assets: number; glideIdsVersion: number; spriteRevision: number; texts: MaptextOp[]; sources: string[]; icons: Map<string, RenderNode>;
    positioned: DrawOp[]; animated: number[];
  }>();
  private nextLayoutRevision = 0;
  private spriteTargetInputs = new WeakMap<DrawOp, {
    scene: ReturnType<Game['indexScene']>; assets: number; members: DrawOp[]; texts: MaptextOp[];
    planes: Set<number>; sources: string[]; icons: Map<string, RenderNode>;
    animation: number; key: string; animated: DrawOp[];
  }>();
  private gpuLayout?: { scene: ReturnType<Game['indexScene']>; planes: Map<number, {
    metadata: string; keys: string[]; revision: number;
  }> };
  private presentationSize = { width: 1, height: 1 };
  private presentationDpr = 1;
  private canvasPresentation?: HTMLCanvasElement;
  private canvasLogicalSizes = new WeakMap<HTMLCanvasElement, MapSize>();
  private gpuSize = '';
  private gpuDisabled: false | 'software_webgl' | 'gpu_unavailable' | 'render_error' = false;
  private macroState = loadSkinMacros();
  /** Active key bindings. GameInput retains this map across skin changes. */
  readonly macros = activeSkinMacros(this.macroState);
  private readonly panelKeys = new TguiDirections(this.macros, text => this.send({ t: 'command', text }));
  /** Mouse position over the map, in pixels (for [[map.mouse-pos]]). */
  mouse: [number, number] = [0, 0];
  private input!: GameInput;
  private mapCursor = new MapCursor(css => { this.canvas.style.cursor = css; });
  private floating = new FloatingWindowManager({ width: innerWidth, height: innerHeight }, 10,
    id => {
      this.updateCenterWindowsButton();
      this.updateFramelessActions(id);
    });
  private pendingPings = new Map<number, number>();
  private lastPongAt: number | null = null;
  mousePress: { button: 'left' | 'right' | 'middle'; x: number; y: number; dragging: boolean; pointerId: number; readonly source: ReturnType<Game['hit']> } | null = null;
  private dragPreview?: { ghost: HTMLCanvasElement; offsetX: number; offsetY: number };
  devtools: DevTools;
  suppressClick = false;
  suppressDblClick = false;
  /** Skin browser controls over the map, by id. */
  mapControls = new Map<string, MapControl>();
  /** is-visible of skin controls, kept even before their window exists. */
  controlVisible = new Map<string, boolean>();
  /** Messages wait until the skin is known: it decides where windows go. */
  private pending: ServerMsg[] | null = [];
  private skinWindows: SkinWindows | null = null;
  private skin: Skin | null = null;
  private cacheScope = '';
  private readonly verbMenu = new ContextMenu(this.canvas, (id, proc, holder) =>
    this.send({ t: 'invoke_obj_verb', id, proc, holder }));
  private mainMapId = 'map';
  private mainMapQualifiedId = 'map';
  private bridge = false;
  private popupMenusEnabled = true;
  private controlDefaults = skinControlDefaults({ windows: {} });
  private controlOverrides = new Map<string, Record<string, string>>();

  private isMainMap(control: string) {
    const id = control.replace(/^:+/, '').toLowerCase();
    return id === 'map' || id === this.mainMapId || id === this.mainMapQualifiedId || id.endsWith('.' + this.mainMapId);
  }

  private controlProps(id: string) {
    const base = this.controlDefaults.get(id);
    const live = this.controlOverrides.get(id);
    return live ? { ...base, ...live } : base;
  }

  private visibleControl(id: string) {
    const live = this.controlVisible.get(id);
    if (live !== undefined) return live;
    // SPLURT opens its initially hidden statbrowser via browse alone.
    const value = id === 'statbrowser' ? undefined : this.controlDefaults.get(id)?.['is-visible'];
    return value === undefined ? undefined : skinFlag(value, true);
  }
  private browserControlAliases = new Map<string, string>();
  private inputCommand = '';
  private lastSkinActionsKey = '';
  private readonly playerKey: string;

  readonly viewRescue?: ViewRescue;

  constructor(key: string, locale: string, session?: string) {
    this.playerKey = key;
    const search = this.search;
    this.startWebGPU();
    // Prefer the page origin so a single reverse-proxied port serves both.
    const wsPort = search.get('ws')
      || document.querySelector<HTMLMetaElement>('meta[name="dmrun-ws"]')?.content || location.port;
    const loopback = /^(localhost|127\.0\.0\.1|\[::1\])$/.test(location.hostname);
    const udpTrial = search.get('movement-beta') === 'udp';
    const port = search.get('viewQuicPort');
    const requestedPort = !!port || udpTrial;
    const explicitView = search.get('view');
    const viewMode = explicitView === 'delta' || explicitView === 'full'
      ? explicitView
      : explicitView === 'bin' || explicitView === 'binary'
        ? 'bin'
        : requestedPort ? 'delta' : (this.settings.display.preferBinaryView ? 'bin' : 'delta');
    const params = new URLSearchParams({ key, locale, token: nameToken(key), cid: computerId(), view: viewMode, appearances: 'cache', order: 'runs', layers: 'cache' });
    if (viewMode === 'bin') params.set('view_fallback', 'delta');
    if (search.get('edge') !== 'off') params.set('edge', 'guard');
    if (search.get('sight') !== 'off') {
      params.set('sight', 'shade');
      params.set('sight_turf', '1');
    }
    if (search.get('poses') !== '0') params.set('poses', '1');
    try {
      const resume = sessionStorage.getItem('dmrun-resume');
      if (resume) { params.set('resume', resume); sessionStorage.removeItem('dmrun-resume'); }
    } catch { /* Session storage can be unavailable. */ }
    if (session) {
      params.delete('token');
      params.delete('key');
      params.set('session', session);
    }
    const inflate = search.get('compress') === 'off' ? undefined : rawInflater();
    if (inflate) params.set('compress', 'deflate');
    const primaryPort = session ? location.port : wsPort;
    const explicitQuic = port && /^\d{1,5}$/.test(port) && +port > 0 && +port <= 65535
      ? viewQuicOffer(`https://${location.hostname}:${port}/dmrun-view-quic`, loopback ? search.get('viewQuicPin') : undefined)
      : undefined;
    const supportsQuic = typeof globalThis.WebTransport === 'function';
    const quicDisabled = search.get('quic') === '0' || search.get('viewQuic') === '0';
    const negotiatedQuic = supportsQuic && !quicDisabled;
    let quic = explicitQuic;
    if (search.get('rescue') !== 'off' && (!requestedPort || (supportsQuic && !!explicitQuic))) {
      params.set('rescue', 'main');
      if (negotiatedQuic && !explicitQuic) params.set('viewQuic', '1');
      const override = loopback ? search.get('rescueWs') : null;
      const aux = socketUrl(location.href, override || primaryPort, new URLSearchParams({ rescue: 'aux' }));
      this.viewRescue = new ViewRescue(aux, () => this.input?.movementDirection ?? 0, () => this.send({ t: 'rescue_open' }), {
        openAuxiliary: url => quic ? new ViewQuicSocket(quic) : new WebSocket(url.href),
        retryDelay: () => quic ? 60_000 : 0,
        getIntentRevision: () => this.input?.movementRevision ?? 0,
        failDelivery: () => this.ws.close(4002, 'Invalid rescued game message'),
      });
    }
    this.mapFormat = undefined;
    this.ws = new WebSocket(socketUrl(location.href, primaryPort, params).href);
    this.ws.binaryType = 'arraybuffer';
    const appearances = new ViewAppearances();
    const dmrb = new DmrbDecoder();
    const trackEntry = trackWorldEntry(key);
    const handshakeTimeout = setTimeout(() => {
      if (this.ws.readyState === WebSocket.CONNECTING) this.ws.close();
    }, 30_000);
    type Arrival = { at: number; trace?: SocketReceipt };
    const deliver = (m: ServerMsg, bytes: number, receipt?: Arrival, textReadyAt = 0, rescued = false) => {
      if (m.t === 'view' || m.t === 'view_delta') {
        if (receipt?.trace) this.devtools.movement?.viewTextReady(m, receipt.trace, textReadyAt);
        if (rescued) this.devtools.movement?.viewRescued(m);
        appearances.decode(m);
      }
      trackEntry(m.t);
      if (m.t === 'bridge_entered') { this.bridge = true; return; }
      if (m.t === 'bridge_login') {
        // The fragment stays on this device. Each tab keeps its own profile
        // across world reboots and only presents it to this gateway.
        const params = new URLSearchParams(location.hash.slice(1));
        const supplied = params.get('bridge-ticket');
        const storageKey = 'dmrun-bridge.' + new URL(this.ws.url).host;
        let ticket = supplied ?? '';
        try {
          if (supplied !== null) {
            sessionStorage.setItem(storageKey, ticket);
            params.delete('bridge-ticket');
            const rest = params.toString();
            history.replaceState(history.state, '', location.pathname + location.search + (rest ? '#' + rest : ''));
          } else ticket = sessionStorage.getItem(storageKey) ?? '';
        } catch { /* Keep the fragment usable across reconnects if session storage is blocked. */ }
        this.send({ t: 'bridge_login', ticket });
        return;
      }
      // The name's token (first login under it), or a name that is someone else's.
      if (m.t === 'token') { saveNameToken(key, m.token); return; }
      if (m.t === 'denied' || m.t === 'reboot' || m.t === 'replaced') this.panelKeys.reset();
      if (m.t === 'denied' && m.reason === 'session_expired' && session) { reloadGamePage(); return; }
      if (m.t === 'denied') { nameRefused(key, m.reason, m.message); return; }
      if (m.t === 'reboot') { serverRebooting(); return; }
      if (m.t === 'replaced') { replacedElsewhere(key); return; }
      this.devtools.recordPacket(bytes, m);
      try {
        if (m.t === 'pong') this.onMessage(m, undefined, receipt?.at);
        else if (m.t === 'skin' && this.pending) {
          this.installSkin(m.skin);
          this.flushPending();
        } else if (this.pending) this.pending.push(m);
        else this.onMessage(m, undefined, receipt?.at);
      } catch (err) {
        if (err instanceof ProtocolError) throw err;
        console.error(`[dmrun] error handling "${m.t}" message:`, err);
      }
    };
    let decoder: SocketDecoder<Arrival> | undefined;
    let pendingQueue: Promise<void> | null = null;
    let socketClosed = false;
    const failed = (err?: unknown) => {
      if (err !== undefined) console.error('[dmrun] closing WebSocket on protocol error:', err);
      this.ws.close(4002, 'Invalid game message');
    };
    const runOrdered = (fn: () => void | Promise<void>) => {
      if (!pendingQueue) {
        try {
          const maybe = fn();
          if (maybe) {
            const p = maybe.then(
              () => { if (pendingQueue === p) pendingQueue = null; },
              (err) => { if (pendingQueue === p) pendingQueue = null; failed(err); },
            );
            pendingQueue = p;
          }
        } catch (err) { failed(err); }
        return;
      }
      const p = pendingQueue.then(async () => {
        if (socketClosed) return;
        await fn();
      }).then(
        () => { if (pendingQueue === p) pendingQueue = null; },
        (err) => { if (pendingQueue === p) pendingQueue = null; failed(err); },
      );
      pendingQueue = p;
    };
    const receive = (text: string, bytes: number, receipt?: Arrival) => {
      const textReadyAt = receipt?.trace?.compressed ? performance.now() : 0;
      const packet = JSON.parse(text) as RescueWire;
      if (packet.t === 'rescue_capable') {
        if (supportsQuic && !quicDisabled && packet.quic && typeof packet.quic.url === 'string') {
          quic = explicitQuic ?? viewQuicOffer(packet.quic.url, packet.quic.pin);
        }
        if (this.viewRescue) {
          this.viewRescue.capable = true;
          this.viewRescue.proactive = !!quic;
          if (quic) this.viewRescue.connectNow();
        }
        return;
      }
      if (packet.t === 'rescue_offer') {
        this.viewRescue?.offer(packet.ticket, session ?? '', (m, bytes) => deliver(m, bytes, undefined, 0, true));
        return;
      }
      if (packet.t === 'rescue_packet') {
        const message = this.viewRescue?.primary(packet, performance.now());
        if (message) deliver(message, bytes, receipt, textReadyAt);
        return;
      }
      deliver(packet, bytes, receipt, textReadyAt);
    };
    const receiveBinary = (data: Uint8Array, bytes: number, receipt?: Arrival) => {
      if (!dmrbNeedsInflate(data) && !pendingQueue) {
        try {
          const readyAt = receipt?.trace?.compressed ? performance.now() : 0;
          deliver(dmrb.decode(data), bytes, receipt, readyAt);
        } catch (err) { failed(err); }
        return;
      }
      const owned = data.slice();
      runOrdered(async () => {
        const view = await dmrb.decodeAsync(owned, inflateRawBytes);
        if (socketClosed) return;
        const readyAt = receipt?.trace?.compressed ? performance.now() : 0;
        deliver(view, bytes, receipt, readyAt);
      });
    };
    this.ws.onmessage = e => {
      const movement = this.devtools.movement;
      // Capture the callback boundary even when tracing is off. Ordered
      // decompression and preceding view layout are not part of ping RTT.
      const at = performance.now();
      const receipt: Arrival = { at, trace: movement && !document.hidden
        ? movement.socketCallback(at, typeof e.data !== 'string') : undefined };
      const bytes = wireBytes(e.data);
      if (this.settings.display.performanceHud && !document.hidden) this.performanceMeter.receive(bytes);
      if (typeof e.data === 'string') {
        const text = e.data;
        runOrdered(() => receive(text, bytes, receipt));
        return;
      }
      const raw = new Uint8Array(e.data as ArrayBuffer);
      if (isDmrbFrame(raw)) {
        receiveBinary(raw, bytes, receipt);
        return;
      }
      if (!inflate) { failed(new Error('Unexpected binary frame without deflate stream')); return; }
      decoder ??= new SocketDecoder(
        inflate,
        (text, wire, r) => runOrdered(() => receive(text, wire, r)),
        failed,
        receiveBinary,
      );
      try { void decoder.write(e.data, receipt).catch(failed); } catch (err) { failed(err); }
    };
    const unsubscribe = onPlayerSettingsChange(settings => this.applySettings(settings));
    let pingTimer: number | undefined;
    let pingId = 0;
    this.ws.onclose = async () => {
      this.panelKeys.reset();
      this.viewRescue?.close();
      for (const w of this.windows.values()) w.box.classList.remove('overlay-blur');
      this.verbMenu.close();
      if (decoder) await decoder.finish().catch(failed);
      if (pendingQueue) await pendingQueue.catch(failed);
      socketClosed = true;
      clearTimeout(handshakeTimeout);
      clearInterval(pingTimer);
      this.pendingPings.clear();
      this.pending = null;
      this.sounds.play({ file: '' });
      for (const w of this.windows.values()) w.frame.contentWindow?.postMessage({ dmrunMuted: true }, '*');
      this.devtools.setNetworkRtt(null);
      this.cancelMousePress();
      this.input.dispose();
      void this.mapCursor.set(null);
      unsubscribe();
      connection(key, 'disconnected');
    };
    this.ws.onopen = () => {
      clearTimeout(handshakeTimeout);
      connection(key, 'connecting');
      pingTimer = window.setInterval(() => {
        if (this.ws.readyState !== WebSocket.OPEN) return;
        const ts = performance.now();
        if (this.lastPongAt !== null && ts - this.lastPongAt >= 12_000) {
          this.lastPongAt = null;
          this.devtools.setNetworkRtt(null);
        }
        this.pendingPings.set(++pingId, ts);
        this.pendingPings.delete(pingId - 10);
        this.send({ t: 'ping', id: pingId, ts });
      }, 3000);
    };
    this.devtools = new DevTools((msg) => this.send(msg), () => ({
      ops: this.ops, masters: this.masters, map: this.canvas, preference: this.gpuMode, webgpu: this.webgpuStatus, gpuMs: this.gpu?.lastGpuMs,
      localLightingBytes: this.localLighting ? this.gpu?.localLightingBytes ?? 0 : undefined,
      output: this.canvas.dataset.renderer && this.canvas.dataset.renderer !== 'canvas' && this.gpu
        ? this.gpu.canvas : this.canvasPresentation?.style.display === 'block' ? this.canvasPresentation : this.canvas,
    }), (negotiatedQuic || requestedPort) ? () => quic && this.viewRescue
      ? this.viewRescue.quicStatus()
      : { state: 'primary', repairedViews: 0, parityRepairs: 0, datagrams: 0 } : undefined);
    $('retry-webgpu').addEventListener('click', () => {
      if (this.gpuMode !== 'auto' && this.gpuMode !== 'webgpu' || this.gpu?.kind === 'webgpu') return;
      this.cancelWebGPURequest();
      this.startWebGPU();
    });
    this.fitCanvas();
    this.fitWindows();
    const centerWindowsBtn = document.getElementById('btn-center-windows') as HTMLButtonElement | null;
    if (centerWindowsBtn) centerWindowsBtn.onclick = () => this.centerFloatingWindows();
    this.updateCenterWindowsButton();
    this.updateFramelessActions();
    this.bindInput();
    setSummaryReader(() => ({
      renderer: this.canvas.dataset.renderer,
      requested: this.gpuMode,
      fallback: this.canvasFallback,
      audio: this.sounds.outputState,
    }));
    // Debugging from the console or automation: the running game.
    (window as unknown as { dmrun: Game }).dmrun = this;
    $<HTMLSelectElement>('live-locale').value = locale;
    void this.loadSkin();
    new ResizeObserver(() => this.fitCanvas()).observe($('stage'));
    const observeToolbar = new ResizeObserver(() => this.fitWindows());
    observeToolbar.observe($('side-head'));
    observeToolbar.observe($('side-tabs'));
    requestAnimationFrame(this.draw);
  }

  private applySettings(settings: PlayerSettings) {
    const mode = rendererPreference(new URLSearchParams(location.search), settings.display.renderer);
    if (mode !== this.gpuMode) {
      // Switching back from an explicit software WebGL choice must reapply Auto.
      if (this.gpu?.kind === 'webgl' && (mode === 'webgpu' || (mode === 'auto' && this.gpu.gpuInfo.tier !== 'software'))) this.cancelWebGPURequest();
      else this.disposeGpu();
      this.gpuMode = mode;
      this.webgpuPresented = false;
      this.reportWebGPU();
      this.gpuDisabled = false;
      this.startWebGPU();
    }
    if (this.settings.audio.muted !== settings.audio.muted) {
      for (const w of this.windows.values()) w.frame.contentWindow?.postMessage({ dmrunMuted: settings.audio.muted }, '*');
    }
    if (settings.display.performanceHud !== this.settings.display.performanceHud) {
      this.performanceMeter.reset();
      setPerformanceSample();
    }
    if (settings.display.developerMode !== this.settings.display.developerMode) {
      this.devtools.setDeveloperMode(settings.display.developerMode);
    }
    if (!settings.display.clickRipples) this.feedback.clearPulses();
    if (!settings.display.pixelMovement && this.settings.display.pixelMovement) {
      this.clearGlides();
      if (this.view) this.camera.setCenter(this.view.cx * TILE, this.view.cy * TILE, true);
      this.lastPipelineOps = null;
    }
    if (settings.display.sightShade !== this.settings.display.sightShade) {
      this.shadeGeometry = undefined;
      this.shadeLights = undefined;
      this.pipelineRendered.clear();
      this.lastPipelineOps = null;
    }
    const rescale = settings.display.scaling !== this.settings.display.scaling ||
      settings.quality.resolutionScale !== this.settings.quality.resolutionScale ||
      settings.quality.hidpiMaptext !== this.settings.quality.hidpiMaptext;
    if (settings.quality !== this.settings.quality) {
      if (settings.quality.reducePlaneFilters !== this.settings.quality.reducePlaneFilters) {
        this.pipelineRendered.clear();
      }
      this.gpuSize = '';
      this.lastPipelineOps = null;
    }
    this.settings = settings;
    if (rescale) this.fitCanvas();
  }

  private skinRevision = 0;
  private skinStyle?: HTMLStyleElement;
  private skinClasses = new Set<string>();
  private declaredFonts: ReturnType<typeof skinFontFaces> = [];
  private skinFontsReady: Promise<unknown> = Promise.resolve();
  private tooltipFontDefaults = '';
  private tooltipFontFamily = '';

  private tooltipFontCss(): string {
    // The legacy tooltip's .content sets a font shorthand. Apply the DMF
    // family on that container while preserving the tooltip's size and weight.
    return `${tooltipFontFaces(location.origin)}\n:where(body){${this.tooltipFontDefaults}}\n:where(#wrap.wrap) > .content[id="content"]{${this.tooltipFontFamily}}`;
  }

  private syncTooltipFonts(w = this.findWindow('tooltip')) {
    if (!w) return;
    const state = this.frameOutput.get(w.frame);
    if (state?.ready) {
      w.frame.contentWindow?.postMessage({ dmrunTooltipFonts: this.tooltipFontCss(), generation: state.gen }, '*');
    }
  }

  private fontsReady = () => {
    // The maptext revision redraws the scene even when there is no new view.
    this.hoverGeometryChanged = true;
    this.syncTooltipFonts();
  };

  private sanitizeOutput(html: string, onTopic: (href: string) => void = () => {}) {
    return sanitize(html, onTopic, { allowStyle: true, classes: this.skinClasses, cacheScope: this.cacheScope });
  }

  async loadSkin(rev = 0) {
    if (rev < this.skinRevision) return;
    this.skinRevision = rev;
    try {
      const response = await fetch(serverPath(rev ? `/skin?v=${rev}` : '/skin'), { cache: 'no-cache' });
      if (!response.ok) throw new Error(`skin HTTP ${response.status}`);
      const skin = await response.json() as Skin;
      if (this.skinRevision === rev && (this.pending || rev)) this.installSkin(skin);
    } catch (error) {
      console.warn('skin unavailable', error);
    }
    this.flushPending();
  }

  private flushPending() {
    const queued = this.pending ?? [];
    this.pending = null;
    for (const m of queued) {
      try {
        this.onMessage(m);
      } catch (err) {
        if (err instanceof ProtocolError) throw err;
        console.error(`[dmrun] error handling queued "${m.t}" message:`, err);
      }
    }
  }

  /** The reverse gateway learns the upstream DMF during native login. */
  private installSkin(skin: Skin) {
    const firstSkin = this.skin === null;
    this.skin = skin;
    if (this.skinWindows) this.skinWindows.replace(skin);
    else this.skinWindows = new SkinWindows(skin, (command) => this.runCommand(command), this.floating, () => this.updateCommandBar());
    const maps = Object.entries(skin.windows).flatMap(([winName, w]) =>
      w.elems.filter(e => e.type?.toUpperCase() === 'MAP').map(e => ({ winName, elem: e })));
    const chosen = maps.find(({ elem }) => skinFlag(elem['is-default'], false))
      ?? maps.find(({ elem }) => elem.style) ?? maps[0];
    const map = chosen?.elem;
    this.mainMapId = map?.id.toLowerCase() ?? 'map';
    this.mainMapQualifiedId = chosen
      ? (this.mainMapId.startsWith(chosen.winName.toLowerCase() + '.')
        ? this.mainMapId
        : `${chosen.winName.toLowerCase()}.${this.mainMapId}`)
      : 'map';
    const family = map?.['font-family'];
    // A DMF family name is a literal, including dimension-like words such as "12px".
    const familyCss = family && (/^[\w-]+$/.test(family) || family.includes(',') ? family : JSON.stringify(family));
    this.tooltipFontFamily = familyCss ? safeStyle(`font-family:${familyCss}`) : '';
    const defaults = safeStyle([
      familyCss && `font-family:${familyCss}`,
      map?.['font-size'] && `font-size:${/^\d+(?:\.\d+)?$/.test(map['font-size']) ? map['font-size'] + 'pt' : map['font-size']}`,
    ].filter(Boolean).join(';'));
    this.tooltipFontDefaults = defaults;
    this.skinClasses = new Set();
    const rules = map?.style ?? '';
    const css = (defaults ? `#maptext{${defaults}}\n` : '') + maptextStyle(rules, '#maptext', this.skinClasses);
    this.skinStyle?.remove();
    this.skinStyle = undefined;
    if (css) {
      this.skinStyle = document.createElement('style');
      this.skinStyle.textContent = `${css}\n${maptextStyle(rules, '#out')}`;
      document.head.append(this.skinStyle);
    }
    setMaptextCss(css);

    const resourceUrl = (path: string) => serverPath(`/rsc/${path.split('/').map(encodeURIComponent).join('/')}`);
    const fonts = new Set(skin.fonts ?? []);
    this.declaredFonts = skinFontFaces(rules);
    const aliases = new Map<string, string[]>();
    for (const { family, file } of this.declaredFonts) {
      if (file.startsWith('browse/')) continue;
      const path = fonts.has(file) ? file : [...fonts].find(path => path.endsWith('/' + file)) ?? file;
      const families = aliases.get(path) ?? [];
      families.push(family);
      aliases.set(path, families);
      fonts.add(path);
    }
    this.skinFontsReady = Promise.all([...fonts].map(path =>
      loadFonts([path], resourceUrl, this.fontsReady, aliases.get(path))));
    this.syncTooltipFonts();
    this.mapControls.clear();
    for (const c of mapOverlayControls(skin)) {
      this.mapControls.set(c.id.toLowerCase(), c);
    }
    this.browserControlAliases = skinBrowserAliases(skin, this.mapControls);
    this.controlDefaults = skinControlDefaults(skin, this.browserControlAliases);
    if (firstSkin) {
      const input = this.controlDefaults.get('inputwindow.input') ?? this.controlDefaults.get('input');
      if (input) this.winset('input', input);
    }
    for (const [id,w] of this.windows) {
      if (!w.overlay) continue;
      const control = this.mapControls.get(id);
      if (!control) { this.closeWindow(id); continue; }
      w.overlay = control;
      this.show(w, this.visibleControl(id) ?? control.visible);
    }
    this.layoutOverlays();
    this.macroState = loadSkinMacros(skin);
    this.refreshMacros();
    this.renderSkinActionButtons();
  }

  private renderSkinActionButtons() {
    const bar = document.getElementById('skin-actions');
    if (!bar) return;
    const buttons = skinTopActionButtons(this.skin, this.controlOverrides);
    const key = JSON.stringify(buttons);
    if (key === this.lastSkinActionsKey) return;
    this.lastSkinActionsKey = key;
    bar.replaceChildren(...buttons.map((btn) => {
      const el = document.createElement('button');
      el.type = 'button';
      el.className = 'skin-action-btn';
      el.textContent = btn.label;
      el.dataset.skinActionId = btn.qualifiedId;
      el.dataset.skinCommand = btn.command;
      el.setAttribute('aria-pressed', btn.isChecked ? 'true' : 'false');
      if (btn.tooltip) el.title = btn.tooltip;
      if (btn.backgroundColor) el.style.backgroundColor = btn.backgroundColor;
      if (btn.textColor) el.style.color = btn.textColor;
      el.addEventListener('click', () => {
        this.runCommand(btn.command);
        if (document.activeElement === el) {
          el.blur();
          focusGameControl('view');
        }
      });
      return el;
    }));
  }

  createOverlay(id: string, control: MapControl): GameWindow {
    const box = document.createElement('div');
    box.className = 'overlay';
    const frame = document.createElement('iframe');
    frame.setAttribute('sandbox', 'allow-scripts allow-modals');
    labelControl(frame, id === 'statbrowser' ? 'stat' : 'chat');
    box.append(frame);
    $('overlays').append(box);
    const w: GameWindow = { id, box, frame, keep: true, overlay: control };
    this.windows.set(id, w);
    this.layoutOverlays();
    return w;
  }

  layoutOverlays() {
    const stage = $('stage');
    for (const w of this.windows.values()) {
      if (!w.overlay) continue;
      const [x, y, width, height] = controlBox(w.overlay, stage.clientWidth, stage.clientHeight, this.controlOverrides.get(w.id));
      Object.assign(w.box.style, floatingPosition(x, y), { width: `${width}px`, height: `${height}px` });
      this.postBox(w);
      this.syncSubMaps(w);
      const covering = stage.clientWidth > 0 && stage.clientHeight > 0 &&
        x <= 0 && y <= 0 && x + width >= stage.clientWidth && y + height >= stage.clientHeight;
      w.box.classList.toggle('overlay-blur', covering && this.shown(w) &&
        this.ws.readyState === WebSocket.OPEN && (w.id === 'escape_menu' || !!w.overlay.transparent));
    }
  }

  send(msg: object) {
    if (this.ws.readyState === WebSocket.OPEN) this.ws.send(JSON.stringify(msg));
  }

  print(text: string, muted = false) {
    const div = document.createElement('div');
    div.append(this.sanitizeOutput(text, href => this.send({ t: 'topic', href })));
    if (muted) div.className = 'muted';
    this.appendChat(div);
  }

  private noteAppliedMovement(previous: ViewMsg | null | undefined, next: ViewMsg, delta?: ViewDelta) {
    this.viewRescue?.noteView(performance.now(), previous, next);
    const movement = this.devtools.movement;
    if (!movement || document.hidden) return;
    const now = performance.now();
    movement.hold(now, this.input?.movementDirection ?? 0, previous);
    movement.receive(now, next, delta);
  }

  private sameClientAnim(a?: ViewMsg['clientAnim'], b?: ViewMsg['clientAnim']): boolean {
    if (a === b) return true;
    if (!a?.length && !b?.length) return true;
    if (!a?.length || !b?.length || a.length !== b.length) return false;
    return JSON.stringify(a) === JSON.stringify(b);
  }

  onMessage(m: ServerMsg, delta?: ViewDelta, receivedAt?: number) {
    switch (m.t) {
      case 'movement_transport':
        this.devtools.movement?.transportFlushed(performance.now(), m.capture, m.samples);
        break;
      case 'view_delta': {
        if (!this.view) break;
        let atoms: Atom[];
        let screen: ScreenObj[];
        try {
          atoms = applyPoses(applyRows(this.view.atoms, m.atoms, m.atom_order), m.poses);
          screen = applyRows(this.view.screen ?? [], m.screen, m.screen_order);
        } catch (err) {
          throw new ProtocolError(err instanceof Error ? err.message : String(err));
        }
        this.onMessage({ t: 'view', wt: m.wt, mobId: m.mobId, eyeId: m.eyeId, eyeStep: m.eyeStep,
          eyePixel: m.eyePixel, clientAnim: m.clientAnim,
          eyeGlide: m.eyeGlide, eyeMount: m.eyeMount, moveTrace: m.moveTrace,
          edgeGuard: m.edgeGuard, edgeForget: m.edgeForget, sightShade: m.sightShade,
          sightOpaque: m.sightOpaque, sightTurfOpaque: m.sightTurfOpaque, sightFlags: m.sightFlags, cz: m.cz,
          cx: m.cx, cy: m.cy, rx: m.rx, ry: m.ry, tl: m.tl, pipeline: m.pipeline, mf: m.mf,
          atoms, screen }, m, receivedAt);
        break;
      }
      case 'view': {
        const now = performance.now();
        if (m.wt !== undefined) this.clock = { wt: m.wt, at: now };
        const previous = this.view;
        if (!previous && this.devtools.movement) this.send({ t: 'movement_trace', enabled: true, transportCapture: this.devtools.movement.transportCapture });
        this.rememberDepartingSurfaces(m);
        if (this.dragPreview && previous?.mobId !== m.mobId) this.clearDragPreview();
        // Identical rows cannot add atlas paths, so skip both the scan and layout.
        if (previous && !m.edgeForget?.length && m.atoms === previous.atoms && m.screen === previous.screen &&
            m.cx === previous.cx && m.cy === previous.cy && m.cz === previous.cz && m.eyeId === previous.eyeId && m.eyeMount === previous.eyeMount &&
            m.eyeStep?.[0] === previous.eyeStep?.[0] && m.eyeStep?.[1] === previous.eyeStep?.[1] &&
            m.eyePixel?.[0] === previous.eyePixel?.[0] && m.eyePixel?.[1] === previous.eyePixel?.[1] &&
            this.sameClientAnim(m.clientAnim, previous.clientAnim) &&
            m.edgeGuard?.length === previous.edgeGuard?.length && (!m.edgeGuard || m.edgeGuard.every((id, i) => id === previous.edgeGuard?.[i])) &&
            m.rx === previous.rx && m.ry === previous.ry && m.pipeline === previous.pipeline) {
          if (m.sightShade !== previous.sightShade || m.sightOpaque !== previous.sightOpaque ||
              m.sightTurfOpaque !== previous.sightTurfOpaque || m.sightFlags !== previous.sightFlags) this.lastPipelineOps = null;
          this.view = m;
          this.noteAppliedMovement(previous, m, delta);
          break;
        }
        const step = previous ? Math.max(Math.abs(m.cx - previous.cx), Math.abs(m.cy - previous.cy)) : 0;
        const eyeStepChanged = m.eyeStep?.[0] !== previous?.eyeStep?.[0] || m.eyeStep?.[1] !== previous?.eyeStep?.[1];
        const warped = !!previous && (step > 1 || previous.eyeId !== m.eyeId || previous.cz !== m.cz);
        if (warped) this.lastWalkingStep = -Infinity;
        else if (step === 1 || eyeStepChanged) this.lastWalkingStep = now;
        this.atlasPrefetch.update(m, now, this.walking(now), warped);
        if (!this.view || this.view.rx !== m.rx || this.view.ry !== m.ry) {
          this.canvas.width = (m.rx * 2 + 1) * TILE;
          this.canvas.height = (m.ry * 2 + 1) * TILE;
          this.fitCanvas();
        }
        if (this.painted && this.view && !this.priorPick) {
          this.priorPick = { ops: this.mouseOps, masters: this.masters, planeHitModes: this.planeHitModes, groups: this.pickGroups,
            view: this.view, glides: new Map(this.glides), camera: this.cameraOffset, phase: this.cameraPhase, now: this.frameNow };
        }
        // Discount ordered decoding time without retargeting behind the last
        // displayed pose or replaying a suspended tab's entire backlog.
        const at = Math.min(now, Math.max(receivedAt ?? now, this.frameNow, now - 50));
        this.startGlides(this.view, m, at);
        this.view = m;
        this.noteAppliedMovement(previous, m, delta);
        if (this.flicks.size) {
          const visible = new Set([...m.atoms.map(a => a[0]), ...m.screen.map(s => s[0]), ...this.departingAtoms.map(a => a[0])]);
          for (const id of this.flicks.keys()) if (!visible.has(id)) this.flicks.delete(id);
        }
        this.layout(m);
        break;
      }
      case 'msg':
        this.print(m.text);
        break;
      case 'reload_assets':
        invalidateSprites(m.paths, m.rev);
        this.sounds.invalidate(m.paths);
        // Atlas identity and per-resource revisions invalidate the affected
        // frame, plane and mask entries. Unrelated loads keep the current layout.
        break;
      case 'reload_skin':
        void this.loadSkin(m.rev);
        break;
      case 'reload_client':
        reloadClient(m.resume);
        break;
      case 'sound':
        this.sounds.play(m);
        break;
      case 'statpanels':
        this.renderStatPanels(m.panels, m.active);
        break;
      case 'pong':
        if (typeof m.ts === 'number' && this.pendingPings.get(m.id) === m.ts) {
          this.lastPongAt = receivedAt ?? performance.now();
          this.devtools.setNetworkRtt(Math.max(0, this.lastPongAt - m.ts));
          for (const id of this.pendingPings.keys()) if (id <= m.id) this.pendingPings.delete(id);
        }
        break;
      case 'locale':
        if (m.locale === 'en' || m.locale === 'zh-Hans') setLocale(m.locale);
        break;
      case 'map_cursor':
        void this.mapCursor.set(m.cursor);
        break;
      case 'clock':
        this.clock = { wt: m.wt, at: performance.now() };
        break;
      case 'map_format': {
        const changed = this.mapFormat !== m.format;
        this.mapFormat = m.format;
        if (changed && this.view) {
          this.layout(this.view);
          this.lastPipelineOps = null;
        }
        break;
      }
      case 'flick': {
        const app = this.view?.atoms.find(a => a[0] === m.id)?.[5] ?? this.view?.screen.find(s => s[0] === m.id)?.[3];
        const path = m.kind === 'icon' ? m.value : m.icon === undefined ? app?.i : m.icon;
        if (!path || !app) break;
        const now = performance.now();
        this.flicks.set(m.id, { icon: path, state: m.kind === 'icon' ? '' : m.value, playback: {}, queued: now });
        this.updateFlicks(now);
        if (this.view) this.layout(this.view);
        break;
      }
      case 'measure': {
        // Measure with the view's maptext styles in unscaled CSS pixels.
        const box = document.createElement('div');
        box.className = 'mt';
        box.style.cssText = `visibility:hidden;left:-10000px;top:0;width:${m.width ? `${m.width}px` : 'max-content'};`;
        const inner = document.createElement('div');
        inner.setAttribute('style', safeStyle(m.style));
        inner.append(this.sanitizeOutput(m.text));
        box.append(inner);
        $('maptext').append(box);
        void Promise.all([this.skinFontsReady, decodeInlineImages(box)]).finally(() => {
          const size = `${box.offsetWidth}x${box.offsetHeight}`;
          box.remove();
          this.send({ t: 'winget_reply', id: m.id, values: { size } });
        });
        break;
      }
      case 'skin':
        this.installSkin(m.skin);
        break;
      case 'world_cache_scope':
      case 'cache_scope':
        if (/^[a-f0-9]{8}(-[a-f0-9]{4}){3}-[a-f0-9]{12}$/.test(m.id)) {
          if (m.id !== this.cacheScope) {
            this.surfaceMemory.clear();
            this.presentedSurfaces = undefined;
            this.lastPipelineOps = null;
          }
          this.cacheScope = m.id;
        }
        break;
      case 'font_resource': {
        if (!this.cacheScope) break;
        const url = cacheResourceUrl(this.cacheScope, m.file.split('/').map(encodeURIComponent).join('/'));
        const families = this.declaredFonts.filter(face => face.file === `browse/${m.file}`
          || face.file === `browse/${m.name}`).map(face => face.family);
        void loadFonts([m.name], () => url, this.fontsReady, families);
        break;
      }
      case 'winget': {
        this.whenWingetReady(m.controls, m.props, () => {
          const values: Record<string, string> = {};
          for (const c of m.controls) for (const p of m.props) values[`${c}.${p}`] = this.skinWinget(c, p);
          this.send({ t: 'winget_reply', id: m.id, values });
        });
        break;
      }
      case 'browse':
        this.browse(m.options, m.html);
        if (autoTopic) {
          const link = m.html.match(new RegExp(`href='(byond://\\?[^']*${autoTopic}[^']*)'`));
          if (link) this.send({ t: 'topic', href: link[1] });
        }
        break;
      case 'output': {
        this.output(m.control, m.text);
        break;
      }
      case 'ftp': {
        const a = document.createElement('a');
        a.href = m.url.split('/').map((p, i) => (i < 2 ? p : encodeURIComponent(p))).join('/');
        a.download = m.name;
        a.click();
        break;
      }
      case 'run':
        window.open(m.url.split('/').map((p, i) => (i < 2 ? p : encodeURIComponent(p))).join('/'), '_blank', 'noopener');
        break;
      case 'render_icon':
        void this.renderIcon(m.app).then((png) => this.send({ t: 'winget_reply', id: m.id, values: { png } }));
        break;
      case 'soundquery':
        this.send({ t: 'winget_reply', id: m.id, values: { sounds: this.sounds.query() } });
        break;
      case 'link': {
        // link(url): a game Topic for ?query / byond://?query, else a new tab.
        const url = String(m.url ?? '');
        if (url.startsWith('?') || url.startsWith('byond://?')) this.send({ t: 'topic', href: url.replace(/^byond:\/\//, '') });
        else if (/^https?:\/\//i.test(url) && !window.open(url, '_blank', 'noopener')) {
          const a = document.createElement('a');
          a.href = url;
          a.target = '_blank';
          a.rel = 'noopener noreferrer';
          a.textContent = url;
          this.print(a.outerHTML);
        }
        break;
      }
      case 'prompt':
        if (autoYes && m.choices.includes('Yes')) this.send({ t: 'prompt_reply', id: m.id, value: 'Yes' });
        else this.prompt(m);
        break;
      case 'winset': {
        this.winset(m.control, parseWinsetParams(m.params));
        break;
      }
      case 'winclone':
        this.winclone(String(m.src), String(m.id));
        break;
      case 'stats':
        this.devtools.recordServerStats(m);
        break;
      case 'inspect_reply':
        this.devtools.recordInspectReply(m);
        break;
      case 'popup_mode':
        this.popupMenusEnabled = m.enabled;
        if (!m.enabled) this.verbMenu.close();
        break;
      case 'context_menu':
        this.verbMenu.show(m.request, m.x, m.y, m.items);
        break;
      case 'verbs': {
        this.verbs = m.list;
        if (autoCmd && !autoCmdSent && m.list.includes(autoCmd)) {
          autoCmdSent = true;
          setTimeout(() => this.send({ t: 'cmd', verb: autoCmd, arg: '' }), 3000);
        }
        showCommands(m.list);
        break;
      }
    }
  }

  /** browse(html, "window=id;size=WxH"): a floating window; empty html closes it. */
  browse(options: string, html: string) {
    const p = parseParams(options);
    const id = this.browserControlId(p.window || 'browser');
    if (!html) {
      this.closeWindow(id);
      return;
    }
    // asset_cache's "did the files arrive" probe: they did once we have them.
    const probe = html.match(/byond:\/\/\?asset_cache_confirm_arrival=(\d+)/);
    if (probe) {
      this.send({ t: 'topic', href: `?asset_cache_confirm_arrival=${probe[1]}` });
      return;
    }
    const dock = dockedBrowserPanel(id, this.skin);
    if (dock) {
      const w = this.windows.get(id) ?? this.createDocked(id, dock);
      this.setWindowHtml(w, html);
      return;
    }
    // Windows with a skin file (tgui windows, tgui-say, the escape menu) are
    // drawn by their page (titlebar=0) and stay hidden until it winsets
    // is-visible.
    const control = this.mapControls.get(id);
    if (control) {
      const w = this.windows.get(id) ?? this.createOverlay(id, control);
      w.wantFocus ??= skinFlag(this.controlProps(id)?.focus, false);
      w.utility = hiddenBrowserGeometry({ size: control.size.join('x') }, innerWidth, innerHeight, false);
      this.setWindowHtml(w, html);
      this.show(w, this.visibleControl(id) ?? control.visible);
      return;
    }
    const saved = this.controlProps(id);
    const tgui = Boolean(p.file) || id.startsWith('tgui-window-');
    const assetCache = id === 'asset_cache_browser';
    if (!tgui && !assetCache && p.display !== '0') {
      const redir = extractExternalRedirect(html);
      if (redir) {
        if (window.open(redir.url, '_blank', 'noopener')) {
          this.closeWindow(id);
          return;
        }
        const a = document.createElement('a');
        a.href = redir.url;
        a.target = '_blank';
        a.rel = 'noopener noreferrer';
        a.textContent = redir.title ? `${redir.title} (${redir.url})` : redir.url;
        this.print(a.outerHTML);
        this.closeWindow(id);
        return;
      }
    }
    const size = p.size || saved?.size || (tgui ? '400x600' : '400x300');
    const props: Record<string, string> = { ...saved, ...p, size };
    const frameless = assetCache || tgui || !skinWindowOptions(props).titlebar || (saved?.type?.toLowerCase() === 'browser' && props.titlebar === undefined);
    const utility = this.isUtilityBrowser(props, frameless && !tgui);
    const visible = !assetCache && p.display !== '0' && skinFlag(p['is-visible'], this.visibleControl(id) ?? !tgui);
    const existing = this.windows.get(id);
    const wasShown = existing ? this.shown(existing) : false;
    const w = existing ?? this.createWindow(id, p.title || id, !frameless && !utility, props, tgui, false);
    w.utility = utility;
    if (p.focus !== undefined) w.wantFocus = !w.utility && skinFlag(p.focus, false);
    if (tgui && !w.selfManaged) {
      this.floating.restore(id);
      w.box.querySelector('.win-bar')?.remove();
      w.box.classList.remove('framed');
      w.minimizeButton = undefined;
      w.closeButton = undefined;
      w.selfManaged = true;
      w.frame.allow = 'focus-without-user-activation *';
      this.registerWindow(w, props);
    }
    if (tgui || frameless || !visible || utility) w.keep = true;
    if (w.browseSize !== size) {
      w.browseSize = size;
      const [sw, sh] = size.split('x').map(Number);
      this.resizeWindow(w, sw, sh);
    }
    if (p.title !== undefined) this.titleWindow(w, p.title);
    if (props.pos && !w.placed && !utility) {
      this.setBrowserBounds(w, { pos: props.pos }, props.parent);
    } else if (!w.placed && visible && !utility) {
      this.centerWindow(w);
    }
    this.setWindowHtml(w, html);
    this.show(w, visible);
    if (!wasShown && visible && !w.docked && !w.overlay && !w.utility && !w.box.inert && props.focus === undefined) {
      w.wantFocus = true;
      this.focusWindowIfRequested(w);
    }
  }

  /** Assign iframe srcdoc and buffer output() calls until the document's load
   * event confirms its window bridge and JS handlers are ready. */
  private setWindowHtml(w: GameWindow, html: string) {
    if (this.activeIframeDrag?.windowId === w.id) this.activeIframeDrag.stop(false);
    const oldFrame = w.frame;
    this.panelKeys.release(this.frameOutput.get(oldFrame));
    this.input?.setFrameWalk(oldFrame, false);
    const prev = this.frameOutput.get(oldFrame);
    if (prev?.commitRaf !== undefined && typeof cancelAnimationFrame === 'function') {
      cancelAnimationFrame(prev.commitRaf);
    }
    const hadFocus = document.activeElement === oldFrame;
    const geometry = this.browserBox(w);
    const gen = (prev?.gen ?? 0) + 1;
    const state: FrameState = {
      gen, ready: false, dockReady: prev?.dockReady ?? false, queue: [], geometrySequence: 0, geometryRevision: 0,
    };

    const replacing = prev !== undefined || oldFrame.hasAttribute('srcdoc') || oldFrame.hasAttribute('src');
    const frame = replacing
      ? createReplacementFrame(
          document,
          oldFrame,
          !w.docked && !w.overlay
            ? () => { if (!w.box.inert) this.floating.focus(w.id); }
            : undefined,
        )
      : oldFrame;
    if (replacing) {
      if (w.overlay) labelControl(frame, w.id === 'statbrowser' ? 'stat' : 'chat');
      else if (w.docked) labelControl(frame, 'windowContentNamed', { name: w.id });
      else if (w.title) labelControl(frame, 'windowContentNamed', { name: w.title });
      else labelControl(frame, 'windowContent');
      this.frameOutput.delete(oldFrame);
      w.frame = frame;
      if (w.dragStrip) w.dragStrip.style.display = 'none';
      if (hadFocus) w.wantFocus = true;
      for (const [mapId, m] of this.subMaps) {
        if (m.parent === w.id) {
          m.canvas.remove();
          this.subMaps.delete(mapId);
        }
      }
    }
    this.frameOutput.set(frame, state);
    // A hit on the iframe element while Chromium swaps surfaces can leave
    // the host focused but route no keys to the panel's own document.
    if (w.selfManaged) frame.addEventListener('click', e => {
      if (e.isTrusted && document.hasFocus() && document.activeElement === frame &&
          w.frame === frame && this.shown(w) && !w.box.inert && !frame.inert) {
        frame.contentWindow?.focus();
      }
    });

    const mountReplacement = () => {
      if (!replacing) return;
      if (oldFrame.parentNode) oldFrame.replaceWith(frame);
      else w.box.append(frame);
    };

    const ext = !w.selfManaged && !w.docked && !w.overlay
      ? extractExternalIframe(html, typeof location !== 'undefined' && location.protocol === 'https:')
      : null;
    const bar = w.box.querySelector('.win-bar');
    bar?.querySelector('.dmrun-ext-link')?.remove();
    if (ext) {
      if (ext.title) this.titleWindow(w, ext.title);
      const crossOrigin = typeof location === 'undefined' || new URL(ext.url).origin !== location.origin;
      const sandbox = crossOrigin
        ? 'allow-scripts allow-same-origin allow-forms allow-popups allow-popups-to-escape-sandbox'
        : 'allow-scripts allow-forms allow-popups';
      if (frame.getAttribute('sandbox') !== sandbox) frame.setAttribute('sandbox', sandbox);
      if (frame.hasAttribute('srcdoc')) frame.removeAttribute('srcdoc');
      mountReplacement();
      frame.src = ext.url;
      if (bar) {
        const openTab = document.createElement('button');
        openTab.type = 'button';
        openTab.className = 'dmrun-ext-link';
        openTab.textContent = '↗';
        openTab.title = ext.url;
        openTab.setAttribute('aria-label', ext.url);
        openTab.onclick = () => { window.open(ext.url, '_blank', 'noopener'); };
        bar.append(openTab);
      }
      return;
    }
    const sandbox = 'allow-scripts allow-modals';
    if (frame.getAttribute('sandbox') !== sandbox) frame.setAttribute('sandbox', sandbox);
    if (frame.hasAttribute('src')) frame.removeAttribute('src');
    const audio = `<script>(${installFrameMute.toString()})(${this.settings.audio.muted})</script>`;
    const ids = w.selfManaged ? [w.id, `${w.id}.browser`, ...[...this.browserControlAliases]
      .filter(([, id]) => id === w.id).map(([alias]) => alias)] : undefined;
    const tooltipCss = w.id === 'tooltip' ? this.tooltipFontCss() : undefined;
    // Attach the replacement iframe to the live DOM before assigning `srcdoc`
    // so browsers never stall or abort a detached `about:srcdoc` navigation.
    mountReplacement();
    frame.srcdoc = prepareDocument(html + audio, w, gen, this.cacheScope, geometry, ids, tooltipCss);
  }

  /** output(text, "control:func"): call func in that window, or print to chat. */
  output(control: string, text: string, single?: true) {
    const func = control.split(':')[1] ?? '';
    const w = this.findWindow(control);
    if (func) {
      if (!w) return;
      const item: FrameOutput = { func, text, ...(single && { single }) };
      const state = this.frameOutput.get(w.frame);
      if (state && !state.ready) {
        state.queue.push(item);
        return;
      }
      w.frame.contentWindow?.postMessage({ dmrunOutput: item, generation: state?.gen }, '*');
    } else if (!w) this.print(text);
  }

  createWindow(id: string, title: string, titlebar: boolean, props: Record<string, string> = {}, selfManaged = false, visible = true): GameWindow {
    const box = document.createElement('div');
    box.className = titlebar ? 'win framed' : 'win';
    const frame = document.createElement('iframe');
    frame.setAttribute('sandbox', 'allow-scripts allow-modals');
    if (selfManaged) frame.allow = 'focus-without-user-activation *';
    const w: GameWindow = { id, box, frame, selfManaged, wantFocus: skinFlag(props.focus, false) };
    if (props['is-disabled'] !== undefined) w.disabled = skinFlag(props['is-disabled'], false);
    if (!visible) box.classList.add('win-hidden');
    this.updateWindowInput(w, visible);
    box.tabIndex = -1;
    const options = skinWindowOptions(props);
    w.canClose = options.canClose;
    if (titlebar) {
      const bar = document.createElement('div');
      bar.className = 'win-bar';
      bar.append(document.createElement('span'));
      w.minimizeButton = windowButton('−', 'windowMinimize', () => this.floating.minimize(id));
      w.closeButton = windowButton('×', 'windowClose', () => this.closeWindow(id, true));
      w.minimizeButton.hidden = !options.canMinimize;
      w.closeButton.hidden = !options.canClose;
      bar.append(windowButton('+', 'windowRecenter', () => this.centerWindow(w)), w.minimizeButton, w.closeButton);
      box.append(bar);
    }
    this.titleWindow(w, title);
    frame.addEventListener('focus', () => { if (!box.inert) this.floating.focus(id); });
    box.append(frame);
    document.body.append(box);
    this.windows.set(id, w);
    this.registerWindow(w, props);
    if (options.minimized) this.floating.minimize(id);
    return w;
  }

  private centerableFloatingWindows(): { game: GameWindow[]; skinIds: string[] } {
    const game: GameWindow[] = [];
    const skinIds: string[] = [];
    for (const id of this.floating.visibleIds) {
      const w = this.windows.get(id);
      if (w) {
        if (!w.docked && !w.overlay && !w.utility && !w.box.inert && this.shown(w)) game.push(w);
      } else if (!this.floating.isInert(id)) {
        skinIds.push(id);
      }
    }
    return { game, skinIds };
  }

  private updateCenterWindowsButton() {
    const button = document.getElementById('btn-center-windows') as HTMLButtonElement | null;
    if (!button) return;
    const { game, skinIds } = this.centerableFloatingWindows();
    button.disabled = game.length === 0 && skinIds.length === 0;
  }

  private updateFramelessActions(id = this.floating.activeId) {
    let w = id ? this.windows.get(id) : undefined;
    if (w && (w.box.inert || w.docked || w.overlay || w.utility || !this.shown(w))) {
      w = undefined;
    }
    if (!w) {
      let top = -Infinity;
      for (const candidate of this.windows.values()) {
        const z = this.floating.getZIndex(candidate.id);
        if (!candidate.box.inert && !candidate.docked && !candidate.overlay && !candidate.utility &&
            this.shown(candidate) && z !== undefined && z > top) {
          w = candidate;
          top = z;
        }
      }
    }
    const bar = document.getElementById('frameless-actions');
    const center = document.getElementById('frameless-center') as HTMLButtonElement | null;
    const minimize = document.getElementById('frameless-minimize') as HTMLButtonElement | null;
    const close = document.getElementById('frameless-close') as HTMLButtonElement | null;
    if (!bar || !center || !minimize || !close) return;

    bar.hidden = !w || !!w.minimizeButton;
    if (bar.hidden || !w) {
      center.onclick = minimize.onclick = close.onclick = null;
      return;
    }
    const titleEl = document.getElementById('frameless-title');
    if (titleEl) titleEl.textContent = w.title || w.id;
    center.onclick = () => this.centerWindow(w!);
    minimize.hidden = !this.floating.canMinimize(w.id, true);
    minimize.onclick = () => {
      const hadFocus = document.activeElement === minimize;
      if (this.floating.minimize(w!.id, true) && hadFocus) w!.restoreButton?.focus({ preventScroll: true });
    };
    // TGUI's native close action returns its UI to the game's window pool.
    close.hidden = !!w.selfManaged || !w.canClose;
    close.onclick = close.hidden ? null : () => {
      const hadFocus = document.activeElement === close;
      this.closeWindow(w!.id, true);
      if (hadFocus) focusGameControl('view');
    };
  }

  /** Recenter all open floating windows (including TGUI popups like tgui_say and tgui-window-*) onto the viewport. */
  centerFloatingWindows() {
    const { game, skinIds } = this.centerableFloatingWindows();
    for (const w of game) this.centerWindow(w);
    if (skinIds.length) {
      const stage = $('stage').getBoundingClientRect();
      const area = stage.width && stage.height
        ? { x: stage.left, y: stage.top, width: stage.width, height: stage.height } : undefined;
      for (const id of skinIds) this.floating.recenter(id, area);
    }
  }

  private titleWindow(w: GameWindow, title: string) {
    w.title = title;
    const label = w.box.querySelector('.win-bar')?.querySelector('span');
    if (label) label.textContent = title;
    if (title) labelControl(w.frame, 'windowContentNamed', { name: title });
    else labelControl(w.frame, 'windowContent');
    if (w.restoreButton) nameRestoreButton(w.restoreButton, title || w.id);
    if (this.floating.activeId === w.id) this.updateFramelessActions(w.id);
  }

  private registerWindow(w: GameWindow, props: Record<string, string>) {
    const { id, box, frame } = w;
    const titlebar = box.querySelector<HTMLElement>('.win-bar') ?? undefined;
    const { canResize, canMinimize } = skinWindowOptions(props);
    w.chrome = w.selfManaged ? undefined : { width: box.offsetWidth - frame.offsetWidth, height: box.offsetHeight - frame.offsetHeight };
    const bounds = this.floating.getPreferredBounds(id) ??
      { x: box.offsetLeft, y: box.offsetTop, width: box.offsetWidth, height: box.offsetHeight };
    this.floating.register(id, bounds, {
      box, titlebar, canResize, canMinimize, selfManaged: w.selfManaged, fitViewport: true, visible: this.shown(w),
      applyBounds: bounds => this.applyWindowBounds(w, bounds),
      onMinimizedChange: (minimized, hadFocus) => {
        if (minimized) {
          if (this.activeIframeDrag?.windowId === id) this.activeIframeDrag.stop(true);
          w.restoreButton = windowRestoreButton(w.title || id, () => {
            if (this.floating.restore(id) && this.frameOutput.has(w.frame)) w.frame.focus();
          });
          if (hadFocus) w.restoreButton.focus({ preventScroll: true });
        } else {
          w.restoreButton?.remove();
          w.restoreButton = undefined;
        }
      },
    });
  }

  private applyWindowBounds(w: GameWindow, bounds: WindowBounds) {
    Object.assign(w.box.style, floatingPosition(bounds.x, bounds.y));
    w.frame.style.width = Math.max(0, bounds.width - (w.chrome?.width ?? 0)) + 'px';
    w.frame.style.height = Math.max(0, bounds.height - (w.chrome?.height ?? 0)) + 'px';
    this.syncSubMaps(w);
    if (this.activeIframeDrag?.windowId === w.id) return;
    this.postBox(w);
    if (w.selfManaged) {
      const state = this.frameOutput.get(w.frame);
      if (state && typeof requestAnimationFrame === 'function') {
        if (state.commitRaf !== undefined && typeof cancelAnimationFrame === 'function') {
          cancelAnimationFrame(state.commitRaf);
        }
        const gen = state.gen;
        state.commitRaf = requestAnimationFrame(() => {
          const cur = this.frameOutput.get(w.frame);
          if (!cur || cur.gen !== gen) return;
          cur.commitRaf = undefined;
          w.frame.contentWindow?.postMessage({
            dmrunBoxCommitted: this.browserBox(w),
            generation: cur.gen,
            geometrySequence: cur.geometrySequence,
            geometryRevision: cur.geometryRevision,
          }, '*');
        });
      }
    }
  }

  private startIframeDrag(w: GameWindow, state: FrameState, payload: IframeDragStartPayload) {
    this.activeIframeDrag?.stop(true);
    if (state.commitRaf !== undefined && typeof cancelAnimationFrame === 'function') {
      cancelAnimationFrame(state.commitRaf);
      state.commitRaf = undefined;
    }
    this.floating.focus(w.id);
    const initialBox = this.browserBox(w);
    const bounds = this.floating.getBounds(w.id);
    const gen = state.gen;
    const frame = w.frame;
    const drag = startIframeMoveDrag({
      doc: document,
      win: window,
      windowId: w.id,
      box: w.box,
      frame,
      generation: gen,
      chromeHeight: w.chrome?.height ?? 0,
      startX: initialBox.x,
      startY: initialBox.y,
      width: bounds?.width || w.box.offsetWidth || initialBox.width,
      height: bounds?.height || w.box.offsetHeight || initialBox.height,
      viewportTop: this.floating.viewportTop,
      clamp: (x, y) => this.floating.clampPosition(w.id, x, y),
      payload,
      onMove: (x, y) => {
        if (this.windows.get(w.id) !== w || w.frame !== frame || this.frameOutput.get(frame)?.gen !== gen) {
          drag.stop(false);
          return;
        }
        w.placed = true;
        this.setWindowBounds(w, { x, y });
      },
      onEnd: (notifyFrame, offsetX, offsetY) => {
        if (this.activeIframeDrag === drag) this.activeIframeDrag = undefined;
        if (this.windows.get(w.id) !== w || w.frame !== frame) return;
        this.syncSubMaps(w);
        if (!notifyFrame) return;
        const cur = this.frameOutput.get(frame);
        if (!cur || cur.gen !== gen) return;
        const finalBox = this.browserBox(w);
        frame.contentWindow?.postMessage({
          dmrunBox: finalBox,
          dmrunBoxCommitted: finalBox,
          dmrunDragEnd: { x: finalBox.x, y: finalBox.y, offsetX, offsetY },
          generation: cur.gen,
          geometrySequence: cur.geometrySequence,
          geometryRevision: ++cur.geometryRevision,
        }, '*');
      },
    });
    this.activeIframeDrag = drag;
    frame.contentWindow?.postMessage({ dmrunDragActive: true, generation: gen }, '*');
  }

  private updateWindowDragStrip(w: GameWindow, zone: DragZoneRect | null) {
    if (!zone || !w.selfManaged || w.docked || w.overlay || w.utility) {
      if (w.dragStrip) w.dragStrip.style.display = 'none';
      return;
    }
    let strip = w.dragStrip;
    if (!strip) {
      strip = document.createElement('div');
      strip.className = 'tgui-drag-strip';
      strip.addEventListener('pointerdown', (e) => {
        if (e.button !== 0 || e.pointerType !== 'mouse' || w.box.inert || !this.shown(w)) return;
        const state = this.frameOutput.get(w.frame);
        if (!state) return;
        e.preventDefault();
        e.stopPropagation();
        this.activeIframeDrag?.stop(true);
        if (state.commitRaf !== undefined && typeof cancelAnimationFrame === 'function') {
          cancelAnimationFrame(state.commitRaf);
          state.commitRaf = undefined;
        }
        this.floating.focus(w.id);
        const initialBox = this.browserBox(w);
        const gen = state.gen;
        const frame = w.frame;
        const drag = startParentWindowDrag({
          doc: document,
          win: window,
          windowId: w.id,
          strip: strip!,
          pointerEvent: e,
          startX: initialBox.x,
          startY: initialBox.y,
          onMove: (x, y) => {
            if (this.windows.get(w.id) !== w || w.frame !== frame || this.frameOutput.get(frame)?.gen !== gen) {
              drag.stop(false);
              return;
            }
            w.placed = true;
            this.setWindowBounds(w, { x, y });
          },
          onEnd: (moved, offsetX, offsetY) => {
            if (this.activeIframeDrag === drag) this.activeIframeDrag = undefined;
            if (this.windows.get(w.id) !== w || w.frame !== frame) return;
            if (!w.box.inert && this.shown(w)) {
              try { frame.focus({ preventScroll: true }); } catch { /* ignore */ }
            }
            this.syncSubMaps(w);
            if (!moved) return;
            const cur = this.frameOutput.get(frame);
            if (!cur || cur.gen !== gen) return;
            const finalBox = this.browserBox(w);
            frame.contentWindow?.postMessage({
              dmrunBox: finalBox,
              dmrunBoxCommitted: finalBox,
              dmrunDragEnd: { x: finalBox.x, y: finalBox.y, offsetX, offsetY, fromParentStrip: true },
              generation: cur.gen,
              geometrySequence: cur.geometrySequence,
              geometryRevision: ++cur.geometryRevision,
            }, '*');
          },
        });
        this.activeIframeDrag = drag;
      });
      w.box.append(strip);
      w.dragStrip = strip;
    }
    strip.style.display = '';
    strip.style.left = `${Math.round(w.frame.offsetLeft + zone.x)}px`;
    strip.style.top = `${Math.round(w.frame.offsetTop + zone.y)}px`;
    strip.style.width = `${Math.round(zone.width)}px`;
    strip.style.height = `${Math.round(zone.height)}px`;
  }

  private setWindowBounds(w: GameWindow, change: Partial<WindowBounds>) {
    const current = this.floating.getPreferredBounds(w.id);
    if (!current) return;
    const displayed = w.selfManaged && this.floating.getBounds(w.id);
    if (displayed) ({ x: current.x, y: current.y } = displayed);
    const bounds = { ...current, ...change };
    this.floating.setBounds(w.id, bounds);
  }

  /** winclone(): a copy of a skin window under a new name, hidden until shown. */
  winclone(src: string, id: string) {
    if (this.skinWindows?.clone(src, id)) return;
    id = id.toLowerCase();
    const def = this.skin?.windows[src] ?? Object.entries(this.skin?.windows ?? {}).find(([k]) => k.toLowerCase() === src.toLowerCase())?.[1];
    const main = def?.elems.find((e) => e.type?.toUpperCase() === 'MAIN');
    if (!main || this.windows.has(id)) return;
    const w = this.createWindow(id, main.title ?? '', skinWindowOptions(main).titlebar, main, id.startsWith('tgui-window-'), false);
    w.keep = true;
    this.show(w, false);
    const [x, y] = (main.size ?? '').split('x').map(Number);
    if (Number.isFinite(x) && Number.isFinite(y)) this.resizeWindow(w, x, y);
  }

  /**
   * The window a skin control name refers to: "id", "id.browser",
   * "mapwindow.escape_menu" (a control inside another window), "id:func".
   */
  findWindow(control: string): GameWindow | undefined {
    return this.windows.get(this.browserControlId(control.split(':')[0]));
  }

  private browserControlId(control: string): string {
    const lower = control.toLowerCase();
    const declared = this.browserControlAliases.get(lower);
    if (declared) return declared;
    if (this.windows.has(lower)) return lower;
    const name = lower.replace(/\.browser$/, '');
    const parent = this.browserControlAliases.get(name);
    if (parent) return parent;
    const leaf = name.split('.').at(-1)!;
    if (this.windows.has(name)) return name;
    if (this.windows.has(leaf) || this.mapControls.has(leaf) || dockedBrowserPanel(leaf, this.skin)) return leaf;
    return name;
  }

  private isUtilityBrowser(props: Record<string, string>, frameless: boolean): boolean {
    const inMap = props.parent?.toLowerCase() === 'mapwindow';
    const stage = $('stage');
    const width = inMap && stage.clientWidth || innerWidth;
    const height = inMap && stage.clientHeight || innerHeight;
    return hiddenBrowserGeometry(props, width, height, frameless);
  }

  /** A browser control docked in the side column; shown once it is ready. */
  createDocked(id: string, docked: 'stat' | 'chat'): GameWindow {
    const box = document.createElement('div');
    box.className = `docked docked-${docked}`;
    box.style.display = 'none';
    const frame = document.createElement('iframe');
    frame.setAttribute('sandbox', 'allow-scripts allow-modals');
    if (docked === 'chat') frame.allow = 'focus-without-user-activation *';
    labelControl(frame, 'windowContentNamed', { name: id });
    box.append(frame);
    // The stat panel takes the verb bar's place; the chat panel the chat's.
    (docked === 'stat' ? $('verbs') : this.out).before(box);
    const w: GameWindow = { id, box, frame, docked, wantFocus: skinFlag(this.controlProps(id)?.focus, false) };
    this.windows.set(id, w);
    return w;
  }

  /**
   * Show or hide a window. Windows that draw themselves stay rendered while
   * hidden (as in BYOND), so their page can focus an input before it shows.
   */
  show(w: GameWindow, visible: boolean) {
    visible &&= !w.utility;
    if (!visible && this.activeIframeDrag?.windowId === w.id) this.activeIframeDrag.stop(true);
    w.box.classList.toggle('win-utility', !!w.utility);
    this.updateWindowInput(w, visible);
    this.floating.setVisible(w.id, visible);
    if (w.restoreButton) w.restoreButton.hidden = !visible;
    if (w.docked) {
      const fallback = w.docked === 'stat' ? $('verbs') : this.out;
      const dockVisible = visible || [...this.windows.values()].some(other => other !== w && other.docked === w.docked && this.shown(other));
      fallback.style.display = dockVisible ? 'none' : '';
    }
    w.box.classList.toggle('win-hidden', !visible);
    if (w.keep) {
      w.box.style.display = '';
    } else {
      w.box.style.display = visible ? '' : 'none';
    }
    if (w.overlay) this.layoutOverlays();
    if (w.docked === 'chat') this.updateCommandBar();
    this.syncSubMaps(w);
    this.updateCenterWindowsButton();
    this.updateFramelessActions();
    if (visible) {
      const state = this.frameOutput.get(w.frame);
      if (state) w.frame.contentWindow?.postMessage({ dmrunSyncSubmaps: true, generation: state.gen }, '*');
      this.focusWindowIfRequested(w);
    }
  }

  private updateCommandBar() {
    const hasInput = this.skinWindows?.hasVisibleInput() ||
      [...this.windows.values()].some(w => w.docked === 'chat' && w.providesInput && this.shown(w));
    $('cmdbar').hidden = !!hasInput;
    if (hasInput && document.activeElement === $('cmd')) focusGameControl('view');
  }

  private showDocked(w: GameWindow) {
    const show = this.frameOutput.get(w.frame)?.dockReady && (this.visibleControl(w.id) ?? true);
    this.show(w, !!show);
    if (show && w.docked === 'stat') showInitialStatusPanel();
  }

  private updateWindowInput(w: GameWindow, visible: boolean) {
    // The legacy tooltip is a passive popup. Watch the map underneath it
    // even if the popup is resized or clamped over the pointer.
    const hasDoc = this.frameOutput.has(w.frame);
    const mapOnly = !hasDoc && [...this.subMaps.values()].some(m => m.parent === w.id);
    if (mapOnly) w.box.dataset.mapOnly = '1';
    else delete w.box.dataset.mapOnly;
    const disabled = w.disabled ?? skinFlag(this.controlProps(w.id)?.['is-disabled'], w.id === 'tooltip');
    const inert = !!w.utility || (!visible && !w.selfManaged) || disabled;
    if (!visible || inert) {
      this.panelKeys.release(this.frameOutput.get(w.frame));
      this.input?.setFrameWalk(w.frame, false);
    }
    if ((!visible || inert) && w.box.contains(document.activeElement)) focusGameControl('view');
    w.box.inert = inert;
    w.box.style.pointerEvents = disabled ? 'none' : '';
    w.frame.tabIndex = visible && !inert && !mapOnly ? 0 : -1;
    w.frame.style.pointerEvents = mapOnly ? 'none' : '';
  }

  private focusWindowIfRequested(w: GameWindow) {
    const state = this.frameOutput.get(w.frame);
    // Never auto-focus an empty about:blank iframe that has no loaded document
    // (e.g. map-only submap popups cloned from popupwindow like AI 1984 cameras).
    if (!w.wantFocus || !this.shown(w) || !state || (!state.ready && !state.dockReady)) return;
    w.wantFocus = false;
    setTimeout(() => {
      if (this.windows.get(w.id) !== w || !this.shown(w) || w.box.inert) return;
      const cur = this.frameOutput.get(w.frame);
      if (!cur || (!cur.ready && !cur.dockReady)) return;
      if (w.docked) revealDockedPanel(w.docked);
      this.floating.focus(w.id);
      if (document.activeElement !== w.frame) w.frame.focus({ preventScroll: true });
      w.frame.contentWindow?.postMessage({ dmrunRestoreFocus: true, generation: cur.gen }, '*');
    });
  }

  shown(w: GameWindow): boolean {
    return !w.utility && !this.floating.isMinimized(w.id) && w.box.style.display !== 'none' && !w.box.classList.contains('win-hidden');
  }

  /** A new floating window opens centered over the map. */
  centerWindow(w: GameWindow) {
    const stage = $('stage').getBoundingClientRect();
    this.floating.recenter(w.id, stage.width && stage.height
      ? { x: stage.left, y: stage.top, width: stage.width, height: stage.height } : undefined);
    w.placed = true;
  }

  /** Tell a window where it now is (see BRIDGE). */
  postBox(w: GameWindow) {
    const state = this.frameOutput.get(w.frame);
    if (!state) return;
    w.frame.contentWindow?.postMessage({
      dmrunBox: this.browserBox(w), generation: state.gen,
      geometrySequence: state.geometrySequence, geometryRevision: ++state.geometryRevision,
    }, '*');
  }

  private browserBox(w: GameWindow) {
    return windowBox(w, this.floating.getBounds(w.id), this.floating.getPreferredBounds(w.id), this.floating.viewportTop);
  }

  resizeWindow(w: GameWindow, width: number, height: number) {
    this.setWindowBounds(w, {
      ...(Number.isFinite(width) && width > 0 && { width: width + (w.chrome?.width ?? 0) }),
      ...(Number.isFinite(height) && height > 0 && { height: height + (w.chrome?.height ?? 0) }),
    });
  }

  /** Apply size and position together so there is only one viewport clamp. */
  private setBrowserBounds(w: GameWindow, props: Record<string, string>, parent?: string) {
    const change = browserGeometry(props);
    if (change.width !== undefined) change.width += w.chrome?.width ?? 0;
    if (change.height !== undefined) change.height += w.chrome?.height ?? 0;
    if (change.x !== undefined && change.y !== undefined) {
      const parentId = parent?.toLowerCase() ?? (w.id === 'tooltip' ? 'mapwindow' : undefined);
      if (!w.selfManaged && parentId && (parentId === 'mapwindow' || this.mapControls.has(parentId))) {
        const parentBox = this.windows.get(parentId)?.box ?? $('stage');
        const rect = parentBox.getBoundingClientRect();
        if (rect.width > 0 && rect.height > 0) {
          change.x += rect.left;
          change.y += rect.top;
        }
      }
      w.placed = true;
    }
    this.setWindowBounds(w, change);
  }

  /** winset(): the subset of window parameters browser windows use. */
  winset(control: string, p: Record<string, string>) {
    // winset(null, "command=..."): run a command as if typed. Commands on
    // controls (macros, buttons) only fire on their event.
    if (control === '') {
      // winset(null, {"tgui_say.is-visible": true, "map.focus": true}): per-control keys.
      const byControl = new Map<string, Record<string, string>>();
      for (const [k, v] of Object.entries(p)) {
        const dot = k.lastIndexOf('.');
        if (dot < 0) continue;
        const [c, prop] = [k.slice(0, dot), k.slice(dot + 1)];
        byControl.set(c, { ...byControl.get(c), [prop]: v });
      }
      for (const [c, props] of byControl) this.winset(c, props);
      if (p.command) this.runCommand(p.command);
      return;
    }
    if (this.isMainMap(control) && p['right-click'] !== undefined) {
      this.controlOverrides.set('map', { ...this.controlOverrides.get('map'), 'right-click': p['right-click'] });
    }
    const macros = editSkinMacros(this.macroState, control, p);
    if (macros) {
      if (macros !== this.macroState) {
        this.macroState = macros;
        this.refreshMacros();
      }
      if (p.macro === undefined || !isMacroMainControl(macros, control)) return;
    }
    control = control.toLowerCase();
    const legacyInput = control === 'input' || control === 'inputwindow.input';
    if (!legacyInput && this.skinWindows?.set(control, p)) {
      this.controlOverrides.set(control, { ...this.controlOverrides.get(control), ...p });
      if (isSkinActionPropertyUpdate(p)) this.renderSkinActionButtons();
      return;
    }
    if (legacyInput || control.endsWith('.input')) {
      const cmd = $<HTMLInputElement>('cmd');
      if (p.command !== undefined) {
        if (p.command.startsWith('!')) { cmd.value = p.command.slice(1); this.inputCommand = ''; }
        else this.inputCommand = p.command;
      }
      if (p.text !== undefined) cmd.value = p.text;
      if (p.focus === 'true' || p.focus === '1') focusGameControl('cmd');
      else if (p.focus === 'false' || p.focus === '0') {
        if (document.activeElement === cmd) {
          cmd.blur();
          focusGameControl('view');
        }
      }
      return;
    }
    if (p.type?.toLowerCase() === 'map' || this.subMaps.has(control)) {
      this.subMap(control, p);
      return;
    }
    const id = this.browserControlId(control);
    // Dynamic browser controls created/removed via winset(id, "parent=...;type=browser;...").
    if (isDetachedParent(p.parent)) {
      const existing = this.windows.get(id);
      if (existing && !existing.docked && !existing.overlay) {
        this.closeWindow(id);
        this.controlOverrides.delete(id);
        this.controlVisible.delete(id);
        return;
      }
    }
    if ((control === 'map' || control.endsWith('.map')) && (p.focus === 'true' || p.focus === '1')) {
      focusGameControl('view');
      return;
    }
    const leaf = control.split('.').pop() ?? control;
    if (leaf.includes('split') && p.splitter !== undefined) {
      const pct = Number(p.splitter);
      const gameW = $('game').getBoundingClientRect().width || innerWidth;
      if (Number.isFinite(pct) && gameW > 0) {
        setSkinSidebarWidth(gameW * (1 - pct / 100) - 6);
        this.fitCanvas();
      }
      const lower = control.toLowerCase();
      this.controlOverrides.set(lower, { ...this.controlOverrides.get(lower), ...p });
      if (isSkinActionPropertyUpdate(p)) this.renderSkinActionButtons();
      return;
    }
    const props = { ...this.controlProps(id), ...p };
    this.controlOverrides.set(id, { ...this.controlOverrides.get(id), ...p });
    if (id !== leaf && !this.browserControlAliases.has(control) && !this.windows.has(id)) {
      this.controlOverrides.set(leaf, { ...this.controlOverrides.get(leaf), ...p });
    }
    if (p['is-visible'] !== undefined) this.controlVisible.set(id, skinFlag(p['is-visible'], true));
    if (isSkinActionPropertyUpdate(p)) this.renderSkinActionButtons();
    let w = this.windows.get(id);
    if (!w && p.type?.toLowerCase() === 'browser' && props.parent && !isDetachedParent(props.parent) &&
        !this.mapControls.has(id) && !dockedBrowserPanel(id, this.skin)) {
      const framed = skinFlag(props.titlebar, false) && !this.isUtilityBrowser(props, false);
      w = this.createWindow(id, props.title ?? '', framed, props, id.startsWith('tgui-window-'), false);
      w.keep = true;
    }
    if (!w) return;
    const wasShown = this.shown(w);
    const wasUtility = w.utility;
    if (!w.docked && !w.overlay && (p.type || p.size || p.pos || p.titlebar !== undefined)) {
      w.utility = this.isUtilityBrowser({ size: w.browseSize ?? '', ...props }, !w.selfManaged && !w.box.classList.contains('framed'));
    }
    if (w.utility !== wasUtility) {
      const state = this.frameOutput.get(w.frame);
      if (state) w.frame.contentWindow?.postMessage({ dmrunUtility: w.utility, generation: state.gen }, '*');
    }
    const options = skinWindowOptions(p);
    if (p['can-resize'] !== undefined || p.can_resize !== undefined) this.floating.setCanResize(w.id, options.canResize);
    if (p['can-close'] !== undefined) {
      w.canClose = options.canClose;
      if (w.closeButton) w.closeButton.hidden = !options.canClose;
      this.updateFramelessActions();
    }
    if (p['can-minimize'] !== undefined) {
      if (w.minimizeButton) w.minimizeButton.hidden = !options.canMinimize;
      this.floating.setCanMinimize(w.id, options.canMinimize);
      this.updateFramelessActions();
    }
    if (p['is-disabled'] !== undefined) {
      w.disabled = skinFlag(p['is-disabled'], false);
      this.updateWindowInput(w, this.shown(w));
      this.updateCenterWindowsButton();
      this.updateFramelessActions();
    }
    if (p.title !== undefined) this.titleWindow(w, p.title);
    if (p['on-close'] !== undefined) w.onClose = p['on-close'];
    if (p.size || p.pos) {
      if (w.overlay) this.layoutOverlays();
      else if (!w.docked && (!w.utility || w.selfManaged)) this.setBrowserBounds(w, p, props.parent);
    }
    // Keyboard focus to that window (tgui-say's input after it opens). A
    // hidden window takes it once it is shown.
    if (p.focus !== undefined) w.wantFocus = !w.utility && skinFlag(p.focus, false);
    if (w.docked) {
      if (p['is-visible'] !== undefined) this.showDocked(w);
      else this.focusWindowIfRequested(w);
      return;
    }
    if (p['is-visible'] !== undefined || w.utility !== wasUtility) {
      const visible = this.visibleControl(id) ?? (wasUtility ? !!this.frameOutput.get(w.frame) : this.shown(w));
      this.show(w, visible);
      if (visible && !w.utility && !w.placed && !w.overlay) this.centerWindow(w);
      if (!wasShown && visible && !w.docked && !w.overlay && !w.utility && !w.box.inert && p.focus === undefined && this.frameOutput.has(w.frame)) {
        w.wantFocus = true;
      }
    }
    if (p['is-minimized'] !== undefined) {
      if (options.minimized) this.floating.minimize(w.id);
      else this.floating.restore(w.id);
    }
    this.focusWindowIfRequested(w);
  }

  /**
   * A command line as BYOND's client runs it (macros, buttons, winset
   * command=): one per line; ".output" and ".winset" are handled here,
   * anything else is a verb for the server.
   */
  runCommand(command: string, key = '') {
    for (let line of skinCommandLines(command)) {
      // Embedded expressions: [[*]] is the macro's key.
      line = line
        .replace(/\[\[\*\]\]/g, key)
        .replace(/\[\[map\.mouse-pos\]\]/g, `${this.mouse[0]} ${this.mouse[1]}`)
        .replace(/\[\[map\.size\]\]/g, `${this.canvas.width} ${this.canvas.height}`);
      if (/^\.output(?:\s|$)/i.test(line)) {
        const output = line.match(/^\.output\s+(\S+)(?:\s+(.*))?$/i);
        if (output) this.output(output[1], output[2] ?? '', true);
      } else if (/^\.winset(?:\s|$)/i.test(line)) {
        this.clientWinset(line.slice(7).trim().replace(/^"(.*)"$/, '$1').replace(/\\"/g, '"'));
      } else if (/^\.add-particles(?:\s|$)/i.test(line)) {
        const burst = parseParticleCommand(line);
        if (burst) {
          let changed = false;
          let needsSubMapLayout = false;
          const prefix = `${burst.owner}:`;
          const burstNow = performance.now();
          for (const [id, emitter] of this.emitters) {
            if (id.startsWith(prefix) && emitter.burst(burst.count, burstNow)) {
              changed = true;
              this.dirtyParticleEmitters.add(emitter);
              if (this.subMapEmitters.has(emitter)) needsSubMapLayout = true;
            }
          }
          if (changed) {
            if (needsSubMapLayout && this.view) this.layout(this.view, burstNow);
            else this.lastPipelineOps = null;
          }
        }
      } else if (/^\.reconnect(?:\s|$)/i.test(line)) {
        reconnectGame(this.playerKey);
      } else if (['.configure', '.quit'].includes(line)) {
        // These client-side commands do not apply.
      } else {
        this.send({ t: 'command', text: line });
      }
    }
  }

  /** .winset "a.b=c;d.e=f" or conditional clauses "a.b=x?a.b=y:a.b=z". */
  clientWinset(spec: string) {
    let i = 0;
    const n = spec.length;
    const skipSep = () => { while (i < n && (spec[i] === ';' || spec[i] === ' ' || spec[i] === '\t')) i++; };
    const readVal = (stopAt: string): string => {
      while (i < n && (spec[i] === ' ' || spec[i] === '\t')) i++;
      if (i < n && spec[i] === '"') {
        i++;
        let out = '';
        while (i < n) {
          const ch = spec[i++];
          if (ch === '\\' && i < n) out += spec[i++];
          else if (ch === '"') break;
          else out += ch;
        }
        return out;
      }
      let out = '';
      while (i < n && !stopAt.includes(spec[i])) out += spec[i++];
      return out.trim();
    };
    const readAssign = (stopAt: string): [string, string, string] | null => {
      skipSep();
      const start = i;
      if (spec.slice(i, i + 5).toLowerCase() === ':map.') i++;
      const lhsStart = i;
      while (i < n && spec[i] !== '=' && !stopAt.includes(spec[i])) i++;
      if (i >= n || spec[i] !== '=') { i = start; return null; }
      const lhs = spec.slice(lhsStart, i).trim();
      i++;
      const val = readVal(stopAt);
      const dot = lhs.lastIndexOf('.');
      if (dot < 0) return null;
      return [lhs.slice(0, dot), lhs.slice(dot + 1).toLowerCase(), val];
    };
    let target = '';
    let properties: Record<string, string> = {};
    const flush = () => {
      if (!target) return;
      this.winset(target, properties);
      target = '';
      properties = {};
    };
    const apply = ([control, prop, value]: [string, string, string]) => {
      if (target !== control || Object.hasOwn(properties, prop)) flush();
      target = control;
      properties[prop] = value;
    };
    while (i < n) {
      skipSep();
      if (i >= n) break;
      const first = readAssign('?;:');
      if (!first) break;
      while (i < n && (spec[i] === ' ' || spec[i] === '\t')) i++;
      if (i < n && spec[i] === '?') {
        flush();
        i++;
        const [c, prop, expected] = first;
        const current = this.skinWinget(c, prop) || String(this.winget(c, [prop])[prop] ?? '');
        const expectedValue = /^(?:true|false|0|1)$/i.test(expected) && /^(?:true|false)$/.test(current)
          ? String(skinFlag(expected, false)) : expected;
        const matched = current === expectedValue;
        const applyBranch = (run: boolean, stopChars: string) => {
          while (i < n) {
            while (i < n && (spec[i] === ';' || spec[i] === ' ' || spec[i] === '\t')) i++;
            if (i >= n || (stopChars.includes(spec[i]) && spec.slice(i, i + 5).toLowerCase() !== ':map.')) break;
            if (/^[^\s;=?:"]+\.[^\s;=?:"]+=(?:"(?:\\.|[^"])*"|[^;?:]*)\s*\?/.test(spec.slice(i))) break;
            const assign = readAssign(`${stopChars};`);
            if (!assign) break;
            if (run) apply(assign);
          }
          flush();
        };
        applyBranch(matched, ':');
        if (i < n && spec[i] === ':') {
          i++;
          applyBranch(!matched, '');
        }
      } else {
        apply(first);
      }
    }
    flush();
  }

  /** The game's winget(): skin controls as this page lays them out, in
   * BYOND's text form ("640x480", "true"). Unknown values are "". */
  skinWinget(control: string, prop: string): string {
    if (this.isMainMap(control) && prop === 'right-click') {
      const value = this.controlOverrides.get('map')?.[prop]
        ?? this.controlDefaults.get(this.mainMapQualifiedId)?.[prop]
        ?? this.controlDefaults.get(this.mainMapId)?.[prop];
      return String(skinFlag(value, false));
    }
    if (!control && prop === 'hwmode') return String(this.mapHardwareMode());
    if (!control && prop === 'dpi') return '1';
    const macroVal = skinMacroProperty(this.macroState, control, prop);
    if (macroVal !== undefined) return macroVal;
    const lower = control.toLowerCase();
    const skinVal = lower === 'input' || lower === 'inputwindow.input' ? undefined : this.skinWindows?.get(control, prop);
    if (skinVal !== undefined) return skinVal;
    const leaf = lower.split('.').pop() ?? '';
    const id = this.browserControlId(control);
    const w = this.windows.get(id);
    const size = (el: Element | null) => {
      const r = el?.getBoundingClientRect();
      return r ? `${Math.round(r.width)}x${Math.round(r.height)}` : '';
    };
    const pos = (el: Element | null) => {
      const r = el?.getBoundingClientRect();
      return r ? `${Math.round(r.left)},${Math.round(r.top)}` : '';
    };
    const known: Record<string, Element | null> = {
      map: this.canvas, mapwindow: $('stage'), mainwindow: document.documentElement, split: $('game'),
      mainwindow_split: $('game'), info: $('stat-pane'), statwindow: $('stat-pane'), output: $('chat-pane'), outputwindow: $('chat-pane'),
      browseroutput: $('chat-pane'), input: $('cmd'),
    };
    const el = known[leaf];
    switch (prop) {
      case 'type': return (this.controlProps(lower)?.type ?? this.controlProps(id)?.type ?? this.controlProps(leaf)?.type ??
        (this.findWindow(control) ? 'BROWSER' : '')).toUpperCase();
      case 'inner-size':
      case 'outer-size': {
        if (leaf === 'mainwindow') return size(document.documentElement);
        const box = w && this.browserBox(w);
        const outer = w && prop === 'outer-size' && this.floating.getBounds(w.id);
        return outer ? `${Math.round(outer.width)}x${Math.round(outer.height)}` : box ? `${box.width}x${box.height}` : '';
      }
      case 'size':
      case 'pos': {
        if (!w) return prop === 'size' ? size(el) : pos(el);
        const box = this.browserBox(w);
        return prop === 'size' ? `${box.width}x${box.height}` : `${box.x},${box.y}`;
      }
      case 'is-visible': return String(w ? this.shown(w) : this.visibleControl(id) ?? this.mapControls.get(id)?.visible ??
        (leaf === 'input' ? !$('cmdbar').hidden : !!el));
      case 'is-maximized': return 'true';
      case 'is-minimized': return String(this.floating.isMinimized(this.findWindow(control)?.id ?? control));
      case 'is-fullscreen': return document.fullscreenElement ? 'true' : 'false';
      case 'zoom': return '0';
      case 'icon-size': return '0';
      case 'zoom-mode': return 'normal';
      case 'focus': return String(document.activeElement === (w?.frame ?? el));
      case 'text': return leaf === 'input' ? ($('cmd') as HTMLInputElement).value : (this.controlProps(lower)?.text ?? this.controlProps(leaf)?.text ?? '');
      case 'command': return leaf === 'input' ? this.inputCommand : (this.controlProps(lower)?.command ?? this.controlProps(leaf)?.command ?? '');
      case 'splitter': return leaf.includes('split') ? String(Math.round(100 * $('stage').getBoundingClientRect().width / Math.max(1, innerWidth))) : '';
      default: return this.controlProps(id)?.[prop] ?? this.controlProps(leaf)?.[prop] ?? '';
    }
  }

  /** winget() from a browser window: answer with what we know of it. */
  winget(control: string, props: string[]): Record<string, unknown> {
    const out: Record<string, unknown> = {};
    const lower = control.toLowerCase();
    if (lower !== 'input' && lower !== 'inputwindow.input' && this.skinWindows?.has(control)) {
      for (const prop of props) {
        const val = this.skinWindows.get(control, prop) ?? '';
        if (prop === 'pos' || prop === 'size' || prop === 'inner-size' || prop === 'outer-size') {
          const [x, y] = val.split(prop === 'pos' ? ',' : 'x').map(Number);
          if (Number.isFinite(x) && Number.isFinite(y)) out[prop] = { x, y };
        } else if (prop === 'is-visible' || prop === 'is-checked' || prop === 'is-disabled' || prop === 'focus') {
          out[prop] = val === 'true';
        } else {
          out[prop] = val;
        }
      }
      return out;
    }
    const w = this.findWindow(control);
    const box = w && props.some(p => p === 'pos' || p === 'size') ? this.browserBox(w) : undefined;
    const leaf = lower.split('.').pop() ?? '';
    for (const prop of props) {
      if (leaf === 'map' && (prop === 'size' || prop === 'view-size')) {
        const bounds = (prop === 'size' ? $('stage') : this.canvas).getBoundingClientRect();
        out[prop] = { x: Math.round(bounds.width), y: Math.round(bounds.height) };
        continue;
      }
      if (prop === '*' && lower.endsWith('.*')) {
        const expanded = skinMacroWildcardProperties(this.macroState, control);
        if (expanded) {
          Object.assign(out, expanded);
          continue;
        }
      }
      const macroVal = skinMacroProperty(this.macroState, control, prop);
      if (macroVal !== undefined) {
        out[prop] = prop === 'is-disabled' ? macroVal === 'true' : macroVal;
        continue;
      }
      if (this.isMainMap(control) && prop === 'right-click') {
        out[prop] = this.skinWinget(control, prop) === 'true';
        continue;
      }
      if (!control && prop === 'hwmode') {
        out[prop] = this.mapHardwareMode();
        continue;
      }
      if (!control && prop === 'dpi') {
        out[prop] = 1;
        continue;
      }
      if (prop === 'inner-size' || prop === 'outer-size') {
        const dims = this.skinWinget(control, prop);
        if (dims) {
          const [x, y] = dims.split('x').map(Number);
          out[prop] = { x, y };
        }
        continue;
      }
      if (prop === 'is-visible') {
        out[prop] = this.skinWinget(control, prop) === 'true';
        continue;
      }
      if (leaf === 'input' && (prop === 'text' || prop === 'command' || prop === 'focus')) {
        const value = this.skinWinget(control, prop);
        out[prop] = prop === 'focus' ? value === 'true' : value;
        continue;
      }
      if (w) {
        if (prop === 'is-minimized') { out[prop] = this.floating.isMinimized(w.id); continue; }
        if (prop === 'focus') { out[prop] = document.activeElement === w.frame; continue; }
        if (prop === 'pos' && box) { out.pos = { x: box.x, y: box.y }; continue; }
        if (prop === 'size' && box) { out.size = { x: box.width, y: box.height }; continue; }
      }
      const fallback = this.controlProps(this.browserControlId(control))?.[prop] ?? this.controlProps(leaf)?.[prop];
      if (fallback !== undefined) {
        out[prop] = (prop === 'is-visible' || prop === 'is-checked' || prop === 'is-disabled') ? (fallback === 'true' || fallback === '1') : fallback;
      }
    }
    return out;
  }

  /** Sanitize stored TGUI window geometry so corrupt localStorage never traps windows offscreen or jumping. */
  private sanitizeTguiStorageValue(raw: string): string {
    try {
      const parsed = JSON.parse(raw);
      if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return raw;
      const obj = parsed as { pos?: unknown; size?: unknown };
      if (!Array.isArray(obj.pos) && !Array.isArray(obj.size)) return raw;
      let changed = false;
      const vw = Math.max(320, innerWidth), vh = Math.max(240, innerHeight);
      let sw = 400, sh = 400;
      if (Array.isArray(obj.size) && obj.size.length >= 2) {
        const w = Number(obj.size[0]), h = Number(obj.size[1]);
        if (!Number.isFinite(w) || !Number.isFinite(h) || w < 120 || h < 80 || w > vw || h > vh) {
          sw = Math.min(vw, Math.max(150, Number.isFinite(w) ? w : 400));
          sh = Math.min(vh, Math.max(100, Number.isFinite(h) ? h : 400));
          obj.size = [Math.round(sw), Math.round(sh)];
          changed = true;
        } else {
          sw = w; sh = h;
        }
      }
      if (Array.isArray(obj.pos) && obj.pos.length >= 2) {
        const x = Number(obj.pos[0]), y = Number(obj.pos[1]);
        if (!Number.isFinite(x) || !Number.isFinite(y) || Math.abs(x) > 10000 || Math.abs(y) > 10000) {
          obj.pos = [Math.round(Math.max(0, (vw - sw) / 2)), Math.round(Math.max(0, (vh - sh) / 2))];
          changed = true;
        } else {
          const cx = Math.max(0, Math.min(Math.max(0, vw - sw), x));
          const cy = Math.max(0, Math.min(Math.max(0, vh - sh), y));
          if (cx !== x || cy !== y) {
            obj.pos = [Math.round(cx), Math.round(cy)];
            changed = true;
          }
        }
      }
      return changed ? JSON.stringify(obj) : raw;
    } catch {
      return raw;
    }
  }

  private isCorruptedTguiGeometry(raw: string): boolean {
    try {
      const parsed = JSON.parse(raw);
      if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return false;
      const obj = parsed as { pos?: unknown; size?: unknown };
      if (obj.pos !== undefined) {
        if (!Array.isArray(obj.pos) || obj.pos.length < 2) return true;
        const x = obj.pos[0], y = obj.pos[1];
        if (typeof x !== 'number' || typeof y !== 'number' || !Number.isFinite(x) || !Number.isFinite(y) ||
            Math.abs(x) > 20000 || Math.abs(y) > 20000) return true;
      }
      if (obj.size !== undefined) {
        if (!Array.isArray(obj.size) || obj.size.length < 2) return true;
        const w = obj.size[0], h = obj.size[1];
        if (typeof w !== 'number' || typeof h !== 'number' || !Number.isFinite(w) || !Number.isFinite(h) ||
            w <= 0 || h <= 0 || w > 10000 || h > 10000) return true;
      }
      return false;
    } catch {
      return false;
    }
  }

  /** hubStorage for browser windows, namespaced in this page's localStorage. */
  storage(st: { op: string; key?: unknown; value?: unknown }): string | null {
    const prefix = 'dmrun-hub:';
    try {
      const key = prefix + String(st.key);
      if (st.op === 'get') {
        let v: string | null = null;
        try { v = localStorage.getItem(key); } catch { /* Use the first-visit defaults. */ }
        if (v !== null && this.isCorruptedTguiGeometry(v)) {
          try { localStorage.removeItem(key); } catch {}
          v = null;
        }
        // Seed tg's first chat page. SPLURT's v5 migration expects an explicit
        // boolean for every type in tgui-panel/chat/constants.ts's MESSAGE_TYPES.
        if (v === null && String(st.key).endsWith('chat-state')) {
          return JSON.stringify({
            version: 5,
            currentPageId: 'main',
            scrollTracking: true,
            pages: ['main'],
            pageById: {
              main: {
                id: 'main',
                isMain: true,
                name: 'Main',
                acceptedTypes: {
                  system: true, localchat: true, radio: true, entertainment: true,
                  info: true, warning: true, deadchat: true, ooc: true,
                  looc: true, subtle: true, mentor: true, adminpm: true,
                  combat: true, unknown: true, adminchat: true, modchat: true,
                  prayer: true, adminlog: true, attacklog: true, debug: true,
                  rlooc: true,
                },
                unreadCount: 0,
                hideUnreadCount: false,
                createdAt: Date.now(),
              },
            },
          });
        }
        return v === null ? null : this.sanitizeTguiStorageValue(v);
      }
      if (st.op === 'set') localStorage.setItem(key, this.sanitizeTguiStorageValue(String(st.value)));
      if (st.op === 'remove') localStorage.removeItem(key);
      if (st.op === 'clear') {
        for (const k of Object.keys(localStorage)) {
          if (k.startsWith(prefix)) localStorage.removeItem(k);
        }
      }
    } catch {
      // Storage blocked (private mode): windows just start with defaults.
    }
    return null;
  }

  /** A byond:// call from a browser window: Topic(), winset or winget. */
  windowCall(from: GameWindow, url: string, geometrySequence?: unknown) {
    const rest = url.replace(/^byond:\/\//, '');
    const q = rest.indexOf('?');
    const path = q < 0 ? rest : rest.slice(0, q);
    const query = q < 0 ? '' : rest.slice(q + 1);
    if (path === '') {
      this.send({ t: 'topic', href: `?${query}` });
      return;
    }
    const p = parseParams(query);
    if (path === 'winset') {
      if (p.id === undefined && p.command === undefined) return;
      const { id = '', ...props } = p;
      const state = this.frameOutput.get(from.frame);
      if (state && from.selfManaged && !id && props.command && Object.keys(props).length === 1 &&
          !this.panelKeys.accept(state, props.command,
            this.ws.readyState === WebSocket.OPEN && document.hasFocus() && document.activeElement === from.frame &&
            !from.frame.inert && !from.box.inert && this.shown(from))) return;
      if (this.activeIframeDrag?.windowId === from.id && this.findWindow(id) === from && props.pos !== undefined) {
        delete props.pos;
        if (!Object.keys(props).length) return;
      }
      if (state && from.selfManaged && this.findWindow(id) === from && typeof geometrySequence === 'number' &&
          Number.isSafeInteger(geometrySequence) && (props.pos || props.size)) {
        if (geometrySequence <= state.geometrySequence) return;
        state.geometrySequence = geometrySequence;
      }
      this.winset(id, props);
    } else if (path === 'winget' && p.callback) {
      const control = p.id ?? '', props = (p.property ?? '').split(',');
      const state = this.frameOutput.get(from.frame);
      const generation = state?.gen;
      this.whenWingetReady([control], props, () => {
        if (this.frameOutput.get(from.frame)?.gen !== generation) return;
        const value = this.winget(control, props);
        const geometrySequence = from.selfManaged && this.findWindow(control) === from ? state?.geometrySequence : undefined;
        from.frame.contentWindow?.postMessage({ dmrunCallback: { name: p.callback, value }, generation,
          ...(geometrySequence !== undefined && { geometrySequence }) }, '*');
      });
    }
  }

  /** alert()/input(): a modal; the server-side proc waits for the answer. */
  prompt(m: Extract<ServerMsg, { t: 'prompt' }>) {
    const back = document.createElement('div');
    back.className = 'modal';
    const box = document.createElement('div');
    box.className = 'modal-box';
    const title = document.createElement('div');
    title.className = 'muted';
    title.textContent = m.title;
    const text = document.createElement('p');
    text.textContent = m.message;
    box.append(title, text);
    const answer = (value: string | null) => {
      if (!back.classList.contains('modal')) return;
      this.send({ t: 'prompt_reply', id: m.id, value });
      if (this.settings.display.interfaceMotion && !reducedMotion()) {
        back.className = 'modal-closing';
        back.inert = true;
        setTimeout(() => back.remove(), 120);
      } else back.remove();
      if (!document.querySelector('.modal')) focusGameControl('view');
      this.refreshInputMode();
    };
    const actions = document.createElement('div');
    actions.className = 'modal-buttons modal-actions';
    let initialFocus: HTMLElement | undefined;
    if (m.kind === 'list' && m.choices.length > 20) {
      const list = buildPromptList(m, answer);
      box.append(...list.controls);
      actions.append(list.confirm);
      initialFocus = list.select;
    } else if (m.kind === 'alert' || m.kind === 'list') {
      const row = document.createElement('div');
      row.className = 'modal-buttons modal-choices';
      m.choices.forEach((c, i) => {
        const b = document.createElement('button');
        b.textContent = m.labels?.[i] ?? c; // shown localized, answered as the value
        b.onclick = () => answer(c);
        row.append(b);
      });
      box.append(row);
      initialFocus = row.querySelector('button') ?? undefined;
    } else {
      const input = document.createElement(m.kind === 'message' ? 'textarea' : 'input');
      if (m.kind === 'num') input.setAttribute('type', 'number');
      input.value = m.default ?? '';
      const ok = document.createElement('button');
      translatedText(ok, 'confirm');
      ok.onclick = () => answer(input.value);
      const composing = compositionGuard(input);
      input.addEventListener('keydown', (e) => {
        if (!composing(e as KeyboardEvent) && (e as KeyboardEvent).key === 'Enter' && m.kind !== 'message') answer(input.value);
      });
      box.append(input);
      actions.append(ok);
      initialFocus = input;
    }
    if (m.cancelable) {
      const cancel = document.createElement('button');
      translatedText(cancel, 'promptCancel');
      cancel.onclick = () => answer(null);
      actions.append(cancel);
    }
    if (actions.childElementCount) box.append(actions);
    box.setAttribute('role', 'dialog');
    box.setAttribute('aria-modal', 'true');
    if (m.title || m.message) box.setAttribute('aria-label', m.title || m.message);
    box.addEventListener('keydown', e => {
      if (isCompositionKey(e)) return;
      if (e.key === 'Escape' && m.cancelable) {
        e.preventDefault();
        answer(null);
        return;
      }
      if (e.key !== 'Tab') return;
      const controls = Array.from(box.querySelectorAll<HTMLButtonElement | HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement>('button, input, textarea, select'))
        .filter(control => !control.disabled);
      const first = controls[0], last = controls.at(-1);
      if (!first || !last) return;
      if (document.activeElement === (e.shiftKey ? first : last)) {
        e.preventDefault();
        (e.shiftKey ? last : first).focus();
      }
    });
    back.append(box);
    document.body.append(back);
    if (m.kind === 'alert' || m.kind === 'list') initialFocus?.focus();
    else setTimeout(() => { if (back.matches('.modal') && back.isConnected) initialFocus?.focus(); });
    this.refreshInputMode();
  }

  /** byPlayer: the player closed it, so run its on-close command. */
  closeWindow(id: string, byPlayer = false) {
    if (this.activeIframeDrag?.windowId === id) this.activeIframeDrag.stop(false);
    const w = this.windows.get(id);
    if (w) {
      this.panelKeys.release(this.frameOutput.get(w.frame));
      this.input?.setFrameWalk(w.frame, false);
    }
    if (byPlayer && w?.onClose) this.send({ t: 'command', text: w.onClose });
    if (w && (w.box.contains(document.activeElement) || w.restoreButton === document.activeElement)) focusGameControl('view');
    if (w?.docked) this.show(w, false);
    this.floating.unregister(id);
    w?.restoreButton?.remove();
    w?.box.remove();
    this.windows.delete(id);
    for (const [mapId, m] of this.subMaps) {
      if (m.parent === id) {
        m.canvas.remove();
        this.subMaps.delete(mapId);
      }
    }
    this.updateCenterWindowsButton();
    this.updateFramelessActions();
  }

  private syncSubMaps(w: GameWindow) {
    const ox = w.frame.offsetLeft;
    const oy = w.frame.offsetTop;
    for (const m of this.subMaps.values()) {
      if (m.parent !== w.id) continue;
      if (m.canvas.parentElement !== w.box) w.box.append(m.canvas);
      const cssW = Math.max(0, Math.round(m.size[0]));
      const cssH = Math.max(0, Math.round(m.size[1]));
      Object.assign(m.canvas.style, {
        left: `${Math.round(ox + m.pos[0])}px`,
        top: `${Math.round(oy + m.pos[1])}px`,
        width: `${cssW}px`,
        height: `${cssH}px`,
        clipPath: m.clip ? `inset(${Math.round(m.clip[0])}px ${Math.round(m.clip[1])}px ${Math.round(m.clip[2])}px ${Math.round(m.clip[3])}px)` : '',
      });
      const width = Math.max(1, cssW), height = Math.max(1, cssH);
      if (m.canvas.width !== width) m.canvas.width = width;
      if (m.canvas.height !== height) m.canvas.height = height;
      m.canvas.hidden = !!m.hidden || cssW <= 0 || cssH <= 0;
    }
  }

  private applySubMapSync(from: GameWindow, sync: SubMapSyncPayload) {
    const m = this.subMaps.get(sync.id.toLowerCase());
    if (!m || m.parent !== from.id) return;
    m.pos = [sync.pos[0], sync.pos[1]];
    m.size = [sync.size[0], sync.size[1]];
    m.clip = Array.isArray(sync.clip) && sync.clip.length >= 4
      ? [sync.clip[0], sync.clip[1], sync.clip[2], sync.clip[3]]
      : undefined;
    if (sync.visible !== undefined) m.hidden = !sync.visible;
    this.syncSubMaps(from);
  }

  /** winset of a secondary map control: created with type=map inside a window
   * (tgui's ByondUi), moved/resized by pos and size, removed by parent="". */
  subMap(id: string, p: Record<string, string>) {
    const key = id.toLowerCase();
    let m = this.subMaps.get(key);
    if (isDetachedParent(p.parent)) {
      const prevParent = m?.parent ? this.windows.get(m.parent) : undefined;
      m?.canvas.remove();
      this.subMaps.delete(key);
      if (prevParent) this.updateWindowInput(prevParent, this.shown(prevParent));
      return;
    }
    const parent = p.parent ? this.browserControlId(p.parent) : m?.parent;
    const w = parent ? this.windows.get(parent) : undefined;
    if (!parent || !w) return;
    if (!m) {
      const canvas = document.createElement('canvas');
      canvas.className = 'submap';
      m = { parent, canvas, pos: [0, 0], size: [0, 0] };
      this.subMaps.set(key, m);
    }
    m.parent = parent;
    if (p.pos) {
      const [x, y] = p.pos.split(',').map(Number);
      if (Number.isFinite(x) && Number.isFinite(y)) {
        m.pos = [x, y];
        m.clip = undefined;
      }
    }
    if (p.size) {
      const [x, y] = p.size.split('x').map(Number);
      if (Number.isFinite(x) && Number.isFinite(y)) {
        m.size = [x, y];
        m.clip = undefined;
      }
    }
    if (p['background-color'] !== undefined) {
      const bg = p['background-color'].trim();
      m.background = bg && !/^(?:none|transparent)$/i.test(bg) ? bg : undefined;
    }
    if (p['is-visible'] !== undefined) m.hidden = p['is-visible'] === 'false';
    // Positions are relative to the window's page (its iframe).
    this.updateWindowInput(w, this.shown(w));
    this.syncSubMaps(w);
  }

  /** Draw each secondary map: its screen objects, scaled to fit the control
   * (BYOND's zoom=0) and centered. */
  drawSubMaps(now: number, animationChanged = false) {
    const assets = assetRevision();
    for (const [id, m] of this.subMaps) {
      if (m.canvas.hidden) continue;
      const rawOps = this.subOps.get(id.toLowerCase());
      const { width, height } = m.canvas;
      const last = this.subFrames.get(m);
      if (!animationChanged && last && last.ops === rawOps && last.assets === assets &&
          last.width === width && last.height === height) continue;
      this.subFrames.delete(m);
      const ctx = m.canvas.getContext('2d')!;
      ctx.clearRect?.(0, 0, width, height);
      if (typeof ctx.fillRect === 'function') {
        ctx.fillStyle = m.background || '#000';
        ctx.fillRect(0, 0, width, height);
      }
      if (!rawOps?.length) {
        this.subFrames.set(m, { ops: rawOps, assets, width, height });
        continue;
      }
      let stable = true;
      let order = this.subOrders.get(rawOps);
      if (!order) {
        // subMapOps drops render targets; members of a removed '*' group (and of
        // removed nested groups) must stay hidden with their anchor.
        const presentAnchors = new Map(rawOps.filter((op) => op.groupAnchor).map((op) => [op.group!, op]));
        const groupVisible = (id: number | undefined): boolean => {
          while (id !== undefined) {
            const anchor = presentAnchors.get(id);
            if (!anchor) return false;
            id = anchor.parentGroup;
          }
          return true;
        };
        const ops = this.orderOps(rawOps.filter((op) => op.group === undefined || groupVisible(op.group)));
        order = { ops, subAnchors: presentAnchors };
        this.subOrders.set(rawOps, order);
      }
      const { ops, subAnchors } = order;
      const frames: { op: DrawOp; ic: LoadedIcon; sx: number; sy: number; x: number; y: number }[] = [];
      let [x0, y0, x1, y1] = [Infinity, Infinity, -Infinity, -Infinity];
      let [fx0, fy0, fx1, fy1] = [Infinity, Infinity, -Infinity, -Infinity];
      for (const op of ops) {
        if (op.filters?.length) stable = false;
        if (op.groupAnchor) continue;
        if (op.clip && (op.clip.w <= 0 || op.clip.h <= 0)) continue;
        let w = 0, h = 0;
        if (!op.particleSurface) {
          const ic = icon(op.icon);
          const st = ic && (ic.meta.states[op.state] ?? ic.meta.states['']);
          if (!ic || !st) continue;
          if (st.f > 1) stable = false;
          const idx = opFrameIndex(st, op, now, true, !op.screen && this.isAtomMoving(op.id, now));
          const { cols } = ic.meta;
          ({ w, h } = ic.meta);
          const x = (op.abs?.[0] ?? 0) + op.px, y = (op.abs?.[1] ?? 0) + op.py;
          frames.push({ op, ic, sx: (idx % cols) * w, sy: Math.floor(idx / cols) * h, x, y });
          fx0 = Math.min(fx0, Math.floor(x / TILE) * TILE); fy0 = Math.min(fy0, Math.floor(y / TILE) * TILE);
          fx1 = Math.max(fx1, Math.ceil((x + w) / TILE) * TILE); fy1 = Math.max(fy1, Math.ceil((y + h) / TILE) * TILE);
        }
        const fit = subMapFitBox(op, w, h);
        if (!fit) continue;
        const [x, y, fitW, fitH] = fit;
        x0 = Math.min(x0, Math.floor(x / TILE) * TILE); y0 = Math.min(y0, Math.floor(y / TILE) * TILE);
        x1 = Math.max(x1, Math.ceil((x + fitW) / TILE) * TILE); y1 = Math.max(y1, Math.ceil((y + fitH) / TILE) * TILE);
      }
      if (!(x1 > x0 && y1 > y0)) [x0, y0, x1, y1] = [fx0, fy0, fx1, fy1];
      if (stable) this.subFrames.set(m, { ops: rawOps, assets, width, height });
      if (!frames.length || !(x1 > x0 && y1 > y0)) continue;
      const scale = Math.min(m.canvas.width / (x1 - x0), m.canvas.height / (y1 - y0));
      const ox = (m.canvas.width - (x1 - x0) * scale) / 2, oy = (m.canvas.height - (y1 - y0) * scale) / 2;
      ctx.imageSmoothingEnabled = false;
      ctx.setTransform(scale, 0, 0, scale, ox, oy);
      ctx.save();
      ctx.beginPath();
      ctx.rect(0, 0, x1 - x0, y1 - y0);
      ctx.clip();
      try {
        const frameOf = new Map(frames.map((frame) => [frame.op, frame]));
        const place = (op: DrawOp, _sw: number, sh: number): [number, number] => [
          (op.abs?.[0] ?? 0) + op.px - x0,
          y1 - ((op.abs?.[1] ?? 0) + op.py) - sh,
        ];
        const imageFor = (op: DrawOp) => {
          const frame = frameOf.get(op);
          if (!frame) return null;
          const { ic, sx, sy } = frame;
          return { image: tint(ic.img, sx, sy, ic.meta.w, ic.meta.h, op.colors), sw: ic.meta.w, sh: ic.meta.h };
        };
        const subClip = (op: DrawOp, ox: number, oy: number) => submapClip(op, x0 + ox, y1 - oy);
        for (let index = 0; index < ops.length;) {
          const op = ops[index];
          if (op.groupAnchor && op.group !== undefined) {
            const run = this.groupRun(ops, index, subAnchors);
            if (!op.target?.startsWith('*')) {
              const rendered = this.renderGroupSurface(op, run.members, imageFor, place, subClip, subAnchors, []);
              if (rendered) {
                ctx.globalAlpha = rendered.alpha;
                ctx.globalCompositeOperation = blendMode(rendered.blend);
                ctx.drawImage(rendered.canvas, rendered.x, rendered.y);
                ctx.globalAlpha = 1;
                ctx.globalCompositeOperation = 'source-over';
              }
            }
            index = run.end;
            continue;
          }
          index++;
          if (op.group !== undefined) continue; // Drawn with its anchor's composite.
          const frame = frameOf.get(op);
          if (frame) drawSubmapFrame(ctx, frame, x0, y1, (...args) => this.renderFilteredAt(...args));
        }
      } finally {
        ctx.restore();
        ctx.globalAlpha = 1;
        ctx.globalCompositeOperation = 'source-over';
        ctx.setTransform(1, 0, 0, 1, 0, 0);
      }
    }
  }

  /** client.RenderIcon(): one appearance with its overlays, as PNG base64. */
  async renderIcon(app: App): Promise<string> {
    const ops: DrawOp[] = [];
    flatten([0, 0, 0, 3, '', app] as Atom, ops, { n: 0 }, [0, 0]);
    ops.sort((a, b) => a.layer - b.layer || a.seq - b.seq);
    // Wait (up to 5 s) for the icons to load.
    for (let i = 0; i < 100 && ops.some((op) => op.icon && !icons.get(op.icon) && !failedIcon(op.icon)); i++) {
      for (const op of ops) icon(op.icon);
      await new Promise((r) => setTimeout(r, 50));
    }
    const frames: { op: DrawOp; ic: LoadedIcon; sx: number; sy: number }[] = [];
    let [x0, y0, x1, y1] = [Infinity, Infinity, -Infinity, -Infinity];
    for (const op of ops) {
      if (op.groupAnchor) continue;
      const ic = icon(op.icon);
      const st = ic && (ic.meta.states[op.state] ?? ic.meta.states['']);
      if (!ic || !st) continue;
      const idx = frameIndex(st, op.dir, 0);
      const { w, h, cols } = ic.meta;
      frames.push({ op, ic, sx: (idx % cols) * w, sy: Math.floor(idx / cols) * h });
      x0 = Math.min(x0, op.px); y0 = Math.min(y0, op.py);
      x1 = Math.max(x1, op.px + w); y1 = Math.max(y1, op.py + h);
    }
    const canvas = document.createElement('canvas');
    canvas.width = Math.max(1, frames.length ? x1 - x0 : 32);
    canvas.height = Math.max(1, frames.length ? y1 - y0 : 32);
    const ctx = canvas.getContext('2d')!;
    for (const { op, ic, sx, sy } of frames) {
      const { w, h } = ic.meta;
      ctx.globalAlpha = op.alpha;
      ctx.globalCompositeOperation = blendMode(op.blend);
      withTransform(ctx, op.transform, op.px - x0, y1 - op.py - h, w, h, (tx, ty) => {
        if (op.colors.length) ctx.drawImage(tint(ic.img, sx, sy, w, h, op.colors), tx, ty);
        else ctx.drawImage(ic.img, sx, sy, w, h, tx, ty, w, h);
      });
    }
    return canvas.toDataURL('image/png').split(',')[1] ?? '';
  }

  private fitWindows() {
    let top = 0;
    if (innerWidth <= 900) {
      for (const id of ['side-head', 'side-tabs']) {
        const component = $(id);
        if (component.offsetParent) top = Math.max(top, component.getBoundingClientRect().bottom);
      }
    }
    this.floating.setViewport({
      width: innerWidth, height: innerHeight, top: Math.ceil(Math.min(top, Math.max(0, innerHeight - 40))),
    });
  }

  fitCanvas() {
    const wrap = this.canvas.parentElement!;
    const stage = $('stage');
    if (!stage.clientWidth || !stage.clientHeight) return;
    const { hidpiMaptext } = this.settings.quality;
    const mode = this.settings.display.scaling;
    const { width, height } = mapDisplaySize(this.canvas.width, this.canvas.height,
      stage.clientWidth, stage.clientHeight, mode, window.devicePixelRatio || 1);
    this.presentationDpr = window.devicePixelRatio || 1;
    const physical = backingSize(width, height, this.presentationDpr);
    if (physical.width !== this.presentationSize.width || physical.height !== this.presentationSize.height) {
      this.presentationSize = physical;
      this.gpuSize = '';
      this.lastPipelineOps = null;
    }
    this.maptextLayer.setDisplayScale(hidpiMaptext ? Math.max(physical.width / this.canvas.width, physical.height / this.canvas.height) : 0);
    this.canvas.style.width = `${width}px`;
    this.canvas.style.height = `${height}px`;
    if (this.canvasPresentation) {
      this.canvasPresentation.style.width = this.canvas.style.width;
      this.canvasPresentation.style.height = this.canvas.style.height;
    }
    if (this.gpu) {
      this.gpu.canvas.style.width = this.canvas.style.width;
      this.gpu.canvas.style.height = this.canvas.style.height;
    }
    wrap.style.width = this.canvas.style.width;
    wrap.style.height = this.canvas.style.height;
    // Maptext layout and its fallback positions are in logical map pixels.
    const layer = $('maptext');
    layer.style.width = `${this.canvas.width}px`;
    layer.style.height = `${this.canvas.height}px`;
    const x = width / this.canvas.width, y = height / this.canvas.height;
    // Legacy views and failed rasters use native browser text layout. Zoom
    // lays out the glyphs at display size; stretch only the remaining axis.
    layer.style.zoom = String(Math.max(x, y));
    layer.style.transform = x === y ? '' : `scale(${x / Math.max(x, y)}, ${y / Math.max(x, y)})`;
    this.layoutOverlays();
    this.hoverGeometryChanged = true;
  }

  /** Canvas pixel under the mouse, y measured from the bottom. */
  canvasPoint(ev: Pick<MouseEvent, 'clientX' | 'clientY'>): [number, number] {
    const rect = this.canvas.getBoundingClientRect();
    // DOM pixels include their top edge. In Y-up coordinates the top edge
    // belongs to the row immediately below it (including the first canvas row).
    const y = (rect.bottom - ev.clientY) / rect.height * this.canvas.height;
    return [(ev.clientX - rect.left) / rect.width * this.canvas.width,
      Number.isInteger(y) ? y - Number.EPSILON * Math.max(1, Math.abs(y)) : y];
  }

  /** Where a sprite lands: left and bottom in canvas pixels (y up). */
  spriteBox(op: Pick<DrawOp, 'id' | 'tx' | 'ty' | 'px' | 'py' | 'abs'>, scene?: Game['priorPick']): [number, number] {
    const v = scene?.view ?? this.view!;
    if (op.abs) return [op.abs[0] + op.px, op.abs[1] + op.py];
    const glide = (scene?.glides ?? this.glides).get(op.id);
    const [cx, cy] = scene?.camera ?? this.cameraOffset;
    const [gx, gy] = glide ? glideAt(glide, scene?.now ?? this.frameNow) : ZERO_OFFSET;
    return [(op.tx - v.cx + v.rx) * TILE + op.px + Math.round(gx + cx), (op.ty - v.cy + v.ry) * TILE + op.py + Math.round(gy + cy)];
  }

  private setGlide(id: number, glide: StepGlide) {
    if (!this.glides.has(id)) this.glideIdsVersion++;
    this.glides.set(id, glide);
  }

  private deleteGlide(id: number) {
    if (this.glides.delete(id)) this.glideIdsVersion++;
  }

  private clearGlides() {
    if (this.glides.size) {
      this.glides.clear();
      this.glideIdsVersion++;
    }
    this.glideSideRows.clear();
  }

  private glideSideDepthChanged(v: ViewMsg, now: number): boolean {
    if (!this.isSideMap(v)) return this.glideSideRows.size > 0;
    if (this.glides.size === 0 && this.glideSideRows.size === 0) return false;
    for (const [id, prevDelta] of this.glideSideRows) {
      const g = this.glides.get(id);
      const curDelta = g ? sideMapGlideRowDelta(glideAt(g, now)[1]) : 0;
      if (curDelta !== prevDelta) return true;
    }
    for (const [id, g] of this.glides) {
      if (this.glideSideRows.has(id)) continue;
      if (sideMapGlideRowDelta(glideAt(g, now)[1]) !== 0) return true;
    }
    return false;
  }

  /** World-anchored coordinates in an overscanned world plane (without cameraOffset),
   * coupled to cameraOffset rounding so living-mob sprites never jitter by 1px vs the tile grid. */
  worldBox(op: Pick<DrawOp, 'id' | 'tx' | 'ty' | 'px' | 'py' | 'abs'>, pad: number): [number, number] {
    const v = this.view!;
    if (op.abs) return [op.abs[0] + op.px + pad, op.abs[1] + op.py + pad];
    const glide = this.glides.get(op.id);
    const [gx, gy] = glide ? glideAt(glide, this.frameNow) : ZERO_OFFSET;
    const [cx, cy] = this.cameraOffset;
    const dx = Math.round(gx + cx) - Math.round(cx);
    const dy = Math.round(gy + cy) - Math.round(cy);
    return [(op.tx - v.cx + v.rx) * TILE + pad + op.px + dx, (op.ty - v.cy + v.ry) * TILE + pad + op.py + dy];
  }

  /** Whether an atom currently has an active step/throw glide (for `movement = 1` DMI states). */
  private isAtomMoving(id: number, now: number): boolean {
    const glide = this.glides.get(id);
    return !!glide && !glide.pixelOnly && now < glide.t0 + glide.ms + 50;
  }

  /** Sprite data supplies tile positions. Only world-anchored content
   * depends on the camera and the current pixel offsets of moving atoms. */
  private positionKey(ops: readonly Pick<DrawOp, 'id' | 'abs'>[], texts: readonly MaptextOp[] = [], panAnchored = false): number[] {
    const view = this.view!;
    const [cx, cy] = this.cameraOffset;
    const ix = Math.round(cx), iy = Math.round(cy);
    let key: number[] | undefined;
    const append = (op: Pick<DrawOp, 'id' | 'abs'>) => {
      if (op.abs) return;
      key ??= panAnchored ? [view.cx, view.cy, view.rx, view.ry] : [view.cx, view.cy, view.rx, view.ry, ix, iy];
      const glide = this.glides.get(op.id);
      if (glide) {
        const [x, y] = glideAt(glide, this.frameNow);
        const dx = Math.round(x + cx) - ix;
        const dy = Math.round(y + cy) - iy;
        if (dx || dy) key.push(op.id, dx, dy);
      }
    };
    ops.forEach(append);
    texts.forEach(append);
    return key ?? [];
  }

  private clipRect(op: DrawOp, overscan?: number): SurfaceClip | undefined {
    if (!op.clip) return undefined;
    const [x, y] = overscan !== undefined ? this.worldBox(op.clip, overscan) : this.spriteBox(op.clip);
    return placeParticleClip(op.clip, x, y);
  }

  private withParticleClip(ctx: CanvasRenderingContext2D, op: DrawOp, draw: () => void) {
    withSurfaceClip(ctx, this.localClip(op, 0, 0), draw);
  }

  /** Active client camera pixel offset (`client.pixel_x + pixel_w`, `client.pixel_y + pixel_z`),
   * sampling `animate(client, ...)` tracks when present. */
  clientCameraPixel(now = performance.now()): [number, number] {
    const [bx, by] = this.view?.eyePixel ?? [0, 0];
    const tracks = this.view?.clientAnim;
    if (!tracks?.length) return [bx, by];
    const wt = this.serverTime(now);
    if (wt === null) return [bx, by];
    let hasX = false, hasY = false, hasW = false, hasZ = false;
    for (const track of tracks) {
      for (const step of track.st) {
        for (const [key] of step.v) {
          if (key === 'x') hasX = true;
          else if (key === 'y') hasY = true;
          else if (key === 'w') hasW = true;
          else if (key === 'z') hasZ = true;
        }
      }
    }
    const base: App = {
      x: hasW && !hasX ? 0 : bx,
      y: hasZ && !hasY ? 0 : by,
      w: hasW && !hasX ? bx : 0,
      z: hasZ && !hasY ? by : 0,
    };
    const sampled = sample(tracks, wt, undefined, base);
    if (!sampled) return [bx, by];
    const px = typeof sampled.x === 'number' ? sampled.x : base.x!;
    const py = typeof sampled.y === 'number' ? sampled.y : base.y!;
    const pw = typeof sampled.w === 'number' ? sampled.w : base.w!;
    const pz = typeof sampled.z === 'number' ? sampled.z : base.z!;
    return [px + pw, py + pz];
  }

  private sampleCamera(now: number) {
    const eyeId = this.view?.eyeId ?? this.view?.mobId;
    const eye = eyeId === undefined ? undefined : this.glides.get(eyeId);
    const [x, y] = glideAt(eye, now);
    const [sx, sy] = this.view?.eyeStep ?? [0, 0];
    const [cpx, cpy] = this.clientCameraPixel(now);
    const follow = this.camera.sample(now, -sx - x, -sy - y, this.settings.display.cameraSmoothing, !!eye);
    this.followCameraOffset = follow;
    this.cameraOffset = [follow[0] - cpx, follow[1] - cpy];
  }

  private glidePositions(view: ViewMsg, pixelEye: boolean): ReadonlyMap<number, Atom> {
    const cached = this.glideRows.get(view);
    const eyeId = view.eyeId ?? view.mobId;
    const synthesizeEye = eyeId !== undefined && (pixelEye || view.eyeGlide !== undefined);
    if (cached?.synthesizeEye === synthesizeEye) return cached.rows;
    const rows = new Map<number, Atom>();
    for (const row of view.atoms) {
      if (row[3] > 0 && (row[7] === undefined || !rows.has(row[7]))) rows.set(row[7] ?? row[0], row);
    }
    // A ghost may be represented only by a private override image, or
    // omitted from its own scene. The eye's physical position still arrives.
    if (synthesizeEye) {
      const eye = rows.get(eyeId);
      if (!eye || eye[7] !== undefined) {
        rows.set(eyeId, [eyeId, view.cx, view.cy, 1, '', { step: view.eyeStep }, view.eyeGlide ?? eye?.[6]]);
      }
    }
    this.glideRows.set(view, { synthesizeEye, rows });
    return rows;
  }

  /** Move adjacent atoms at their DM glide speed, and keep the eye on the same glide. */
  startGlides(old: ViewMsg | null, next: ViewMsg, now = performance.now()) {
    const tickMs = Math.max(1, (next.tl ?? 1) * 100);
    let snap = this.camera.setCenter(next.cx * TILE, next.cy * TILE,
      !old || old.rx !== next.rx || old.ry !== next.ry || old.eyeId !== next.eyeId || old.mobId !== next.mobId || old.cz !== next.cz ||
      !old.atoms.length || !next.atoms.length ||
      Math.max(Math.abs(next.cx - old.cx), Math.abs(next.cy - old.cy)) > 3);
    const [sx, sy] = next.eyeStep ?? [0, 0];
    if (!snap && this.settings.display.pixelMovement) {
      const pixelEye = old?.eyeStep !== undefined || next.eyeStep !== undefined;
      const before = old ? this.glidePositions(old, pixelEye) : undefined;
      const after = this.glidePositions(next, pixelEye);
      for (const [id, g] of this.glides) {
        const keep = g.authorityTime === undefined ? g.ms : Math.max(g.ms, MAX_STEP_INTERVAL_MS);
        if (!after.has(id) || now - g.t0 >= keep + tickMs * 2) this.deleteGlide(id);
      }
      const mount = next.eyeId !== undefined && next.eyeId === next.mobId && next.eyeMount !== undefined && after.has(next.eyeMount) ? next.eyeMount : undefined;
      const targetEyeId = next.eyeId ?? next.mobId;
      for (const [id, a] of after) {
        if (id === mount) continue;
        // NO_STEPS atoms animate their own pixel offsets.
        const speed = a[6] ?? (id === targetEyeId ? next.eyeGlide : undefined) ?? 0;
        if (speed < 0) { this.deleteGlide(id); continue; }
        const p = before?.get(id);
        if (!p || p === a) continue;
        const [px, py] = (p[7] === undefined ? p[5]?.step : undefined) ?? [0, 0];
        const [ax, ay] = (a[7] === undefined ? a[5]?.step : undefined) ?? [0, 0];
        let dx = (p[1] - a[1]) + (px - ax) / TILE, dy = (p[2] - a[2]) + (py - ay) / TILE;
        const worldMoved = Math.abs(dx) >= 1e-4 || Math.abs(dy) >= 1e-4;
        const isEye = targetEyeId !== undefined && id === targetEyeId;
        const useTrajectory = !isEye && a[3] > 0 && a[7] === undefined;
        const oldVisPx = (p[5]?.x ?? 0) + (p[5]?.w ?? 0) - px;
        const oldVisPy = (p[5]?.y ?? 0) + (p[5]?.z ?? 0) - py;
        const newVisPx = (a[5]?.x ?? 0) + (a[5]?.w ?? 0) - ax;
        const newVisPy = (a[5]?.y ?? 0) + (a[5]?.z ?? 0) - ay;
        const dpx = oldVisPx - newVisPx;
        const dpy = oldVisPy - newVisPy;
        const visChanged = Math.abs(dpx) >= 1e-4 || Math.abs(dpy) >= 1e-4;
        const oldAnim = !!(p[5]?.an?.length);
        const hasAnim = !!(a[5]?.an?.length);
        if (useTrajectory && !oldAnim && !hasAnim) {
          if (Math.abs(dpx) <= TILE && Math.abs(dpy) <= TILE) {
            dx += dpx / TILE;
            dy += dpy / TILE;
          } else if (!worldMoved) {
            this.deleteGlide(id);
          }
        } else if (!worldMoved && visChanged && hasAnim) {
          this.deleteGlide(id);
        }
        if (Math.abs(dx) < 1e-4 && Math.abs(dy) < 1e-4) continue;
        const stamp = this.motionCadence && next.wt !== undefined ? next.wt * 100 : undefined;
        if (useTrajectory) {
          const g = trajectoryGlide(this.glides.get(id), dx, dy, speed, tickMs, now, stamp, !worldMoved);
          if (g) this.setGlide(id, g);
          else this.deleteGlide(id);
          continue;
        }
        const tileMs = TILE / (speed > 0 ? speed : 4) * tickMs;
        if (Math.abs(dx) > 1 || Math.abs(dy) > 1) {
          if (speed > 0 && Math.max(Math.abs(dx), Math.abs(dy)) <= MAX_THROW_GLIDE_TILES) {
            this.setGlide(id, throwGlide(this.glides.get(id), dx, dy, tileMs, tickMs, now, stamp));
          } else {
            this.deleteGlide(id);
          }
          continue;
        }
        this.setGlide(id, stepGlide(this.glides.get(id), dx, dy, tileMs, tickMs, now, stamp));
      }
      // The server only binds a visible, actually ridden vehicle at the
      // same world position. Keep authored sprite offsets and use the same
      // glide for rendering and pointer hits. Glide records are immutable:
      // the first independent step after detaching starts from its last pose.
      if (mount !== undefined && next.eyeId !== undefined) {
        const rider = this.glides.get(next.eyeId);
        if (rider) this.setGlide(mount, rider);
        else this.deleteGlide(mount);
      }
    }
    if (!snap && old) {
      const dx = next.cx - old.cx, dy = next.cy - old.cy;
      const eyeId = next.eyeId ?? next.mobId;
      const [eyeX, eyeY] = glideAt(eyeId === undefined ? undefined : this.glides.get(eyeId), now);
      const gx = -sx - eyeX, gy = -sy - eyeY;
      const x = this.followCameraOffset[0] + dx * TILE, y = this.followCameraOffset[1] + dy * TILE;
      if (x || y || gx || gy || this.departingAtoms.length) {
        const previous = this.departingAtoms.length
          ? { ...old, atoms: [...old.atoms, ...this.departingAtoms] } : old;
        const edge = departingViewEdge(previous, next, Math.abs(x) > Math.abs(gx) ? x : gx, Math.abs(y) > Math.abs(gy) ? y : gy);
        if (edge === null) snap = this.camera.setCenter(next.cx * TILE, next.cy * TILE, true);
        else this.departingAtoms = edge;
      }
    }
    if (snap) {
      this.followCameraOffset = [0, 0];
      this.departingAtoms = [];
      this.clearGlides();
      this.feedback.clearPulses();
    }
  }

  private particleMaxLive(view = this.view): number {
    return view?.pipeline && this.gpuMode !== 'canvas' && !this.gpuDisabled && this.canvas.dataset.renderer !== 'canvas'
      ? 2000 : 1000;
  }

  private fillParticleSlot(
    slot: DrawOp,
    binding: ParticleSlotBinding,
    sample: InterpolatedParticle,
    raw: Particle,
    projected: { position: number[]; axes: [number, number, number, number, number, number] },
    frac: number,
  ): boolean {
    const { spec, base, originX, originY, clip, baseLinear, anchorSeq } = binding;
    const path = sample.icon || PARTICLE_DOT;
    const loaded = icon(path);
    const w = loaded?.meta.w ?? 1, h = loaded?.meta.h ?? 1;
    let local: Transform | undefined;
    if (sample.rotation !== 0 || sample.scale[0] !== 1 || sample.scale[1] !== 1) {
      const angle = sample.rotation * Math.PI / 180, c = Math.cos(angle), s = Math.sin(angle);
      local = [c * sample.scale[0], s * sample.scale[1], 0, -s * sample.scale[0], c * sample.scale[1], 0];
    }
    const surface = spec.transform ? (local ? compose(local, projected.axes) : projected.axes) : local;
    const transform = baseLinear && surface ? compose(surface, baseLinear) : baseLinear ?? surface;
    const [ex, ey] = projected.position;
    const posX = base.transform ? base.transform[0] * ex + base.transform[1] * ey + base.transform[2] : ex;
    const posY = base.transform ? base.transform[3] * ex + base.transform[4] * ey + base.transform[5] : ey;
    const pCorners = spec.transform?.length === 16 ? projectParticleCorners(raw, w, h, spec.transform, base.transform, frac) : null;
    const color = particleColor(sample, spec);
    const iconStateChanged = slot.icon !== path || slot.state !== sample.state;
    slot.icon = path;
    slot.state = sample.state;
    slot.seq = anchorSeq;
    slot.px = originX + posX - w / 2;
    slot.py = originY + posY - h / 2;
    slot.alpha = base.alpha * sample.alpha;
    if (color && color !== '#ffffff') {
      if (slot.colors === base.colors || slot.colors.length !== base.colors.length + 1 || slot.colors[0] !== color) {
        slot.colors = [color, ...base.colors];
      }
    } else {
      slot.colors = base.colors;
    }
    slot.transform = transform;
    if (slot.playback?.start !== sample.born) slot.playback = { start: sample.born };
    slot.clip = clip;
    slot.pOrigin = pCorners ? [originX, originY] : undefined;
    slot.pCorners = pCorners ?? undefined;
    invalidateOpKey(slot);
    if (iconStateChanged) this.leafIcons.delete(slot);
    return iconStateChanged;
  }

  private populateParticleSlot(binding: ParticleSlotBinding, now: number, target: DrawOp[]): void {
    const frac = binding.emitter.frac(now);
    const { spec, base } = binding;
    binding.slots.length = 0;
    binding.emitter.forEachInterpolated(now, (sample, raw) => {
      const projected = projectParticle(sample.position, spec.transform);
      if (!projected) return;
      const slot: DrawOp = { ...base };
      this.fillParticleSlot(slot, binding, sample, raw, projected, frac);
      binding.slots.push(slot);
      target.push(slot);
    });
  }

  private findParticleInsertIndex(list: readonly DrawOp[], binding: ParticleSlotBinding, groupAnchors?: ReadonlyMap<number, DrawOp>): number {
    const targetGroup = binding.base.group;
    if (targetGroup === undefined) {
      for (let i = 0; i < list.length; i++) {
        const op = list[i];
        if (op.group !== undefined && (!op.groupAnchor || op.parentGroup !== undefined)) continue;
        if (compareDrawOps(op, binding.sortKey, this.drawSequence) > 0) return i;
      }
      return list.length;
    }
    let anchorIdx = -1;
    for (let i = 0; i < list.length; i++) {
      const op = list[i];
      if (op.groupAnchor && op.group === targetGroup) { anchorIdx = i; break; }
    }
    if (anchorIdx < 0) return -1;
    const isInside = (group: number | undefined): boolean => {
      let g = group;
      while (g !== undefined) {
        if (g === targetGroup) return true;
        const a = groupAnchors?.get(g) ?? list.find(o => o.groupAnchor && o.group === g);
        g = a?.parentGroup;
      }
      return false;
    };
    let end = anchorIdx + 1;
    while (end < list.length && isInside(list[end].group)) end++;
    for (let i = anchorIdx + 1; i < end; i++) {
      const op = list[i];
      const isDirect = op.group === targetGroup || (op.groupAnchor && op.parentGroup === targetGroup);
      if (!isDirect) continue;
      if (compareDrawOps(op, binding.sortKey, this.drawSequence) > 0) return i;
    }
    return end;
  }

  private updateParticleBinding(binding: ParticleSlotBinding, now: number, revision: number): boolean {
    const { emitter, spec, base, slots, plane } = binding;
    const oldCount = slots.length;
    const oldFirst = oldCount > 0 ? slots[0] : undefined;
    const frac = emitter.frac(now);
    let nextCount = 0;
    let iconStateChanged = false;
    let added: DrawOp[] | undefined;
    emitter.forEachInterpolated(now, (sample, raw) => {
      const projected = projectParticle(sample.position, spec.transform);
      if (!projected) return;
      if (nextCount < oldCount) {
        if (this.fillParticleSlot(slots[nextCount], binding, sample, raw, projected, frac)) {
          iconStateChanged = true;
        }
      } else {
        const slot: DrawOp = { ...base };
        this.fillParticleSlot(slot, binding, sample, raw, projected, frac);
        added ??= [];
        added.push(slot);
      }
      nextCount++;
    });
    if (oldCount === 0 && nextCount === 0) return false;
    const scene = this.indexedScene && this.indexedScene.ops === this.ops ? this.indexedScene : undefined;
    if (nextCount !== oldCount) {
      const delta = nextCount - oldCount;
      const opsStart = oldFirst
        ? (this.ops[binding.opsHint] === oldFirst ? binding.opsHint : this.ops.indexOf(oldFirst))
        : this.findParticleInsertIndex(this.ops, binding, scene?.groupAnchors);
      if (opsStart < 0) return false;
      if (delta > 0) {
        spliceRange(this.ops, opsStart + oldCount, 0, added!);
        for (let i = 0; i < added!.length; i++) slots.push(added![i]);
      } else {
        this.ops.splice(opsStart + nextCount, -delta);
        slots.length = nextCount;
      }
      binding.opsHint = opsStart;
      if (scene) {
        for (const [anchor, idx] of scene.indices) {
          if (idx >= opsStart + oldCount) scene.indices.set(anchor, idx + delta);
        }
        let planeList = scene.planeOps.get(plane);
        if (!planeList && delta > 0) {
          planeList = slots.slice();
          scene.planeOps.set(plane, planeList);
          const key = `plane:${plane}`;
          scene.localContents.set(key, (scene.localContents.get(key) ?? 0) | (base.screen ? 2 : 1));
          if (this.gpuLayout?.scene === scene && !this.gpuLayout.planes.has(plane)) {
            this.gpuLayout.planes.set(plane, { metadata: '', keys: [], revision: ++this.nextLayoutRevision });
          }
          binding.planeHint = 0;
        } else if (planeList) {
          const planeStart = oldFirst
            ? (planeList[binding.planeHint] === oldFirst ? binding.planeHint : planeList.indexOf(oldFirst))
            : this.findParticleInsertIndex(planeList, binding, scene.groupAnchors);
          if (planeStart >= 0) {
            if (delta > 0) spliceRange(planeList, planeStart + oldCount, 0, added!);
            else planeList.splice(planeStart + nextCount, -delta);
            binding.planeHint = planeStart;
          }
          this.planeInputs.delete(planeList);
        }
        if (base.group !== undefined) {
          for (const targetOp of scene.spriteTargets.values()) this.spriteTargetInputs.delete(targetOp);
        }
      }
      this.lastAnimOps = null;
      this.sceneOps = undefined;
    } else if (iconStateChanged) {
      if (scene) {
        const planeList = scene.planeOps.get(plane);
        if (planeList) this.planeInputs.delete(planeList);
      }
      this.lastAnimOps = null;
      this.sceneOps = undefined;
    }
    this.animationRevisions.set(plane, revision);
    return true;
  }

  /** Build the ordered scene and bind numeric timelines to their flattened slots. */
  layout(m: ViewMsg, now = performance.now()) {
    flattenState.animTime = this.lastAnimationSample = this.serverTime(now);
    let staticAppearance = false;
    flattenState.sprite = (id, app, top) => {
      const flick = top ? this.flicks.get(id) : undefined;
      const selection = this.spriteTimelines.select(id, app, top, flick?.playback.start === undefined
        ? undefined : { icon: flick.icon, state: flick.state, playback: flick.playback, oneShot: true });
      if (app.an || app.particles || selection.playback) staticAppearance = false;
      return selection;
    };
    this.animEnd = m.clientAnim?.length ? appearanceEnd({ an: m.clientAnim }) : -Infinity;
    this.structuralAnimationEnd = -Infinity;
    this.bindings.length = 0;
    this.animationRevisions.clear();
    const atoms = this.departingAtoms.length ? [...this.departingAtoms, ...m.atoms] : m.atoms;
    const ops: DrawOp[] = [];
    const hitBoxes: DrawOp[] = [];
    const masters = new Map<number, App>();
    const seq = { n: 0 };
    // A scene owns its ranks independently of the sprites retained from it.
    const previousOrder = this.opOrder;
    this.opOrder = new Map();
    const maptexts: MaptextOp[] = [];
    const seenEmitters = new Set<string>();
    this.particleSlots.clear();
    this.subMapEmitters.clear();
    const maxLive = this.particleMaxLive(m);
    let inPlaneMasterCarrier = false;
    flattenState.maptext = maptexts;
    flattenState.particles = (owner, spec, base, sequence, target) => {
      const key = `${owner}:${spec.id}`;
      seenEmitters.add(key);
      let emitter = this.emitters.get(key);
      if (!emitter) { emitter = new ParticleEmitter(spec, now); this.emitters.set(key, emitter); }
      else emitter.spec = spec;
      emitter.maxLive = maxLive;
      emitter.worldCameraLocked = inPlaneMasterCarrier;
      const width = Math.max(0, spec.width ?? 100), height = Math.max(0, spec.height ?? 100);
      const originX = base.px + TILE / 2, originY = base.py + TILE / 2;
      const clip = particleSurfaceClip(base, originX, originY, width, height);
      const baseLinear: Transform | undefined = base.transform
        ? [base.transform[0], base.transform[1], 0, base.transform[3], base.transform[4], 0]
        : undefined;
      const anchorSeq = sequence.n++;
      const binding: ParticleSlotBinding = {
        emitter, spec, base, originX, originY, clip, baseLinear,
        plane: base.plane, anchorSeq, sortKey: { ...base, seq: anchorSeq },
        slots: [], opsHint: -1, planeHint: -1,
      };
      this.populateParticleSlot(binding, now, target);
      if (target !== ops) {
        this.subMapEmitters.add(emitter);
      } else {
        const list = this.particleSlots.get(emitter);
        if (list) list.push(binding);
        else this.particleSlots.set(emitter, [binding]);
      }
      return clip;
    };
    const sideMap = this.isSideMap(m);
    this.glideSideRows.clear();
    const add: typeof flatten = (row, target, order, pos, hits, particleSurface) => {
      const end = appearanceEnd(row[5]);
      const start = target.length, hit = hits?.length ?? 0, text = maptexts.length, sequence = order.n;
      const glideY = sideMap && !pos ? glideAt(this.glides.get(row[0]), now)[1] : 0;
      const glideRowDelta = glideY ? sideMapGlideRowDelta(glideY) : 0;
      if (glideRowDelta !== 0) this.glideSideRows.set(row[0], glideRowDelta);
      flatten(row, target, order, pos, hits, particleSurface, sideMap, glideY);
      if (end === -Infinity || end <= (this.lastAnimationSample ?? -Infinity)) return;
      this.animEnd = Math.max(this.animEnd, end);
      const binding = bindAnimation(row, end, this.lastAnimationSample, sequence, pos,
        target.slice(start), hits?.slice(hit), maptexts.slice(text), sideMap);
      if (binding && target !== ops) {
        const secondaryPlanes = new Set<number>();
        this.bindings.push({ end, update: wt => binding.update(wt, secondaryPlanes) });
      } else if (binding) this.bindings.push(binding);
      else this.structuralAnimationEnd = Math.max(this.structuralAnimationEnd, end);
    };
    const revision = assetRevision();
    const addStatic = (row: Atom, pos?: [number, number], hits?: DrawOp[]) => {
      const sequence = seq.n;
      const glideY = sideMap && !pos ? glideAt(this.glides.get(row[0]), now)[1] : 0;
      const eligible = !this.flicks.has(row[0]) && Math.round(glideY) === 0;
      const cached = eligible ? this.staticRows.get(row) : undefined;
      // An unrelated decode or upload retry does not change this tree's playback.
      if (cached && cached.revision !== revision && this.spriteRevision(cached.ops) <= cached.revision) cached.revision = revision;
      if (cached && cached.sideMap === sideMap && cached.revision === revision && (cached.sequence === sequence || cached.relocatable)) {
        const offset = sequence - cached.sequence;
        for (const op of cached.ops) {
          if (offset) this.opOrder.set(op, op.seq + offset);
          ops.push(op);
        }
        if (hits) for (const op of cached.hits) {
          if (offset) this.opOrder.set(op, op.seq + offset);
          hits.push(op);
        }
        for (const text of cached.texts) maptexts.push(text);
        seq.n += cached.count;
        return;
      }
      const start = ops.length, hit = hits?.length ?? 0, text = maptexts.length;
      staticAppearance = eligible;
      add(row, ops, seq, pos, hits);
      if (staticAppearance) {
        const entries = ops.slice(start);
        this.staticRows.set(row, { revision, sequence, count: seq.n - sequence, ops: entries,
          hits: hits?.slice(hit) ?? [], texts: maptexts.slice(text),
          relocatable: text === maptexts.length && !entries.some(op => op.group !== undefined), sideMap });
      }
    };
    const edgeGuard = m.edgeGuard?.length ? new Set(m.edgeGuard) : undefined;
    for (let i = 0; i < atoms.length; i++) {
      const row = atoms[i];
      if (i >= this.departingAtoms.length && !edgeGuard?.has(row[0])) addStatic(row, undefined, hitBoxes);
      else {
        const start = ops.length;
        add(row, ops, seq);
        for (let j = start; j < ops.length; j++) ops[j].mo = 0;
      }
    }
    // The HUD joins the same plane/layer order (it sits on high planes).
    for (const screen of m.screen ?? []) {
      const [id, loc, name, app] = screen;
      if ((app.f ?? 0) & 128) {
        if (isSecondaryMapScreenLoc(loc)) continue;
        const plane = app.p ?? 0;
        if (app.an) {
          const timeline = app.an;
          const sampled = { ...app };
          const update = (wt: number, dirty: Set<number>) => {
            const values = sample(timeline, wt, app.as, app) as Partial<App> | null;
            sampled.a = values?.a ?? app.a;
            sampled.tr = values?.tr ?? app.tr;
            sampled.c = values?.c ?? app.c;
            dirty.add(plane);
          };
          if (this.lastAnimationSample !== null) update(this.lastAnimationSample, this.dirtyPlanes);
          const end = appearanceEnd(app);
          this.animEnd = Math.max(this.animEnd, end);
          this.bindings.push({ end, update });
          masters.set(plane, sampled);
        } else masters.set(plane, app);
        if (app.o?.length || app.u?.length || app.particles) {
          // Plane masters can host weather/visual holders in vis_contents (e.g. TG's ash_storm).
          // Cache the synthesized carrier placement per screen row so staticRows can reuse it.
          let placement = this.screenRows.get(screen);
          if (!placement || placement.rx !== m.rx || placement.ry !== m.ry || placement.pipeline !== m.pipeline) {
            const carrier: App = {
              p: plane,
              m: 0,
              ...(app.x !== undefined && { x: app.x }),
              ...(app.y !== undefined && { y: app.y }),
              ...(app.w !== undefined && { w: app.w }),
              ...(app.z !== undefined && { z: app.z }),
              ...(app.o && { o: app.o }),
              ...(app.u && { u: app.u }),
              ...(app.particles && { particles: app.particles }),
            };
            const positions = screenPositions(loc || 'CENTER,CENTER', m.rx * 2 + 1, m.ry * 2 + 1);
            placement = { rx: m.rx, ry: m.ry, pipeline: m.pipeline, positions, grid: null,
              rows: positions.map(() => [id, 0, 0, 3, name, carrier]) };
            this.screenRows.set(screen, placement);
          }
          inPlaneMasterCarrier = true;
          try {
            for (let i = 0; i < placement.rows.length; i++) addStatic(placement.rows[i], placement.positions[i], undefined);
          } finally {
            inPlaneMasterCarrier = false;
          }
        }
        continue;
      }
      let placement = this.screenRows.get(screen);
      if (!placement || placement.rx !== m.rx || placement.ry !== m.ry || placement.pipeline !== m.pipeline) {
        const positions = screenPositions(loc, m.rx * 2 + 1, m.ry * 2 + 1);
        const grid = m.pipeline && app.i && !app.an && !app.particles && app.m === 0 && !app.tr && !app.rs && !app.rt && !(app.o?.length || app.u?.length) && (!app.b || app.b === 1)
          ? tileGrid(positions, TILE) : null;
        const top = { p: 40, ...app };
        const slots = grid ? positions.slice(0, 1) : positions;
        placement = { rx: m.rx, ry: m.ry, pipeline: m.pipeline, positions: slots, grid,
          rows: slots.map(() => [id, 0, 0, 3, name, top]) };
        this.screenRows.set(screen, placement);
      }
      for (let i = 0; i < placement.rows.length; i++) {
        const start = ops.length;
        addStatic(placement.rows[i], placement.positions[i], placement.grid ? undefined : hitBoxes);
        if (placement.grid && ops.length === start + 1) ops[start].grid = placement.grid;
      }
    }
    flattenState.maptext = null;
    this.subOps = subMapOps(m.screen, add);
    flattenState.sprite = null;
    this.spriteTimelines.finishLayout();
    flattenState.particles = null;
    for (const [key, emitter] of this.emitters) {
      if (!seenEmitters.has(key)) {
        this.emitters.delete(key);
        this.dirtyParticleEmitters.delete(emitter);
      }
    }
    this.particleAssetRevision = assetRevision();
    this.maptexts = maptexts;
    this.ops = this.orderOps(ops, this.ops, previousOrder);
    const eyeId = m.eyeId ?? m.mobId;
    this.drawsEye = eyeId !== undefined && this.ops.some(op => !op.screen && op.id === eyeId && !!op.icon && op.alpha > 0);
    this.mouseOps = hitBoxes.length ? this.orderOps([...ops, ...hitBoxes], this.mouseOps, previousOrder) : this.ops;
    this.pickGroups = new Map();
    for (const op of ops) if (op.groupAnchor) this.pickGroups.set(op.group!, op);
    this.masters = masters;
    this.planeHitModes = computePlaneHitModes(masters, m.screen, atoms);
    this.surfaceLighting = [...masters.values()].some(master =>
      master.rt === 'lighting_plane' || master.filters?.some(filter => filter.render_source?.includes('RENDER_PLANE_EMISSIVE')));
    this.surfaceFov = this.ops.some(op => op.screen && op.alpha > 0 && op.source?.startsWith('*FOV Game rendering plate'));
    flattenState.animTime = null;
  }

  private updateAnimations(time: number) {
    this.dirtyPlanes.clear();
    for (const binding of this.bindings) {
      if (time < binding.end || (this.lastAnimationSample ?? -Infinity) < binding.end) binding.update(time, this.dirtyPlanes);
    }
    this.lastAnimationSample = time;
    if (this.dirtyPlanes.size) {
      ++this.animationRevision;
      for (const plane of this.dirtyPlanes) this.animationRevisions.set(plane, this.animationRevision);
      this.lastPipelineOps = null;
    }
  }

  private isSideMap(m: ViewMsg): boolean {
    if (m.mf !== undefined) return m.mf === SIDE_MAP;
    if (this.mapFormat !== undefined) return this.mapFormat === SIDE_MAP;
    // Backwards-compatible detection for servers predating `map_format`: in BYOND,
    // TOPDOWN_LAYER (10000..19999) is only valid on non-topdown worlds such as SIDE_MAP.
    for (const row of m.atoms) {
      const l = row[5].l;
      if (l !== undefined && l >= TOPDOWN_LAYER && l < BACKGROUND_LAYER) return true;
    }
    return false;
  }

  /** A position-only delta usually preserves the previous sequence permutation. */
  private orderSlotsByDepth(ops: DrawOp[], previous?: readonly DrawOp[], previousOrder?: ReadonlyMap<DrawOp, number>): DrawOp[] {
    if (previous?.length === ops.length) {
      const slots = this.orderSlots;
      slots.length = 0;
      let unique = true;
      for (const op of ops) {
        const s = this.drawSequence(op);
        if (slots[s] !== undefined) { unique = false; break; }
        slots[s] = op;
      }
      if (unique) {
        let last: DrawOp | undefined;
        let ordered = true;
        const reordered: DrawOp[] = new Array(ops.length);
        for (let i = 0; i < previous.length; i++) {
          const old = previous[i];
          const prevSeq = previousOrder?.get(old) ?? old.seq;
          const next = slots[prevSeq];
          if (!next || (last && compareDrawOps(last, next, this.drawSequence) > 0)) { ordered = false; break; }
          slots[prevSeq] = undefined as unknown as DrawOp;
          reordered[i] = next;
          last = next;
        }
        slots.length = 0;
        if (ordered) {
          for (let i = 0; i < ops.length; i++) ops[i] = reordered[i];
          return ops;
        }
      } else {
        slots.length = 0;
      }
    }
    return sortDrawOps(ops, this.drawSequence);
  }

  private orderOps(ops: DrawOp[], previous?: readonly DrawOp[], previousOrder?: ReadonlyMap<DrawOp, number>): DrawOp[] {
    if (!ops.some(op => op.group !== undefined)) return this.orderSlotsByDepth(ops, previous, previousOrder);
    return orderGroupedDrawOps(
      ops,
      (roots) => this.orderSlotsByDepth(roots, previous?.filter(op => op.group === undefined || (op.groupAnchor && op.parentGroup === undefined)), previousOrder),
      this.drawSequence,
    );
  }

  /** Start after the asset is ready, then play a single DMI cycle. */
  private updateFlicks(now: number): boolean {
    let changed = false;
    for (const [id, flick] of this.flicks) {
      const loaded = icon(flick.icon);
      if (!loaded && !failedIcon(flick.icon) && now - flick.queued < 60000) continue;
      const state = loaded?.meta.states[flick.state];
      if (!state || (flick.playback.start !== undefined && now - flick.playback.start >= flickDuration(state))) {
        this.flicks.delete(id);
        changed = true;
      } else if (flick.playback.start === undefined) {
        flick.playback.start = now;
        changed = true;
      }
    }
    return changed;
  }

  /** world.time now, from the last 'clock' message (null before one came). */
  serverTime(now = performance.now()): number | null {
    if (!this.clock) return null;
    return this.clock.wt + Math.max(0, now - this.clock.at) / 100;
  }

  /** BYOND's legacy info panels (Stat(), stat(), statpanel()): one tab per
   * panel above the verb list; the shown tab is client.statpanel. */
  renderStatPanels(panels: { name: string; lines: [string, string, number?][] }[], active: string | null) {
    const pane = $('stat-pane');
    let tabs = document.getElementById('stat-tabs');
    let body = document.getElementById('stat-body');
    if (!tabs || !body) {
      tabs = document.createElement('div');
      tabs.id = 'stat-tabs';
      body = document.createElement('div');
      body.id = 'stat-body';
      pane.prepend(body);
      pane.prepend(tabs);
    }
    const current = panels.find((p) => p.name === (this.statTab ?? active)) ?? panels[0];
    tabs.replaceChildren(...panels.map((p) => {
      const b = document.createElement('button');
      b.textContent = p.name;
      b.className = p === current ? 'on' : '';
      b.onclick = () => {
        this.statTab = p.name;
        this.send({ t: 'statpanel', name: p.name });
        this.renderStatPanels(panels, p.name);
      };
      return b;
    }));
    const rows = (current?.lines ?? []).map(([label, value, id]) => {
      const row = document.createElement('div');
      row.className = 'stat-line';
      const l = document.createElement('span');
      l.textContent = label;
      const v = document.createElement(id ? 'a' : 'span');
      v.textContent = value;
      if (id) v.addEventListener('click', () => this.send({ t: 'stat_click', id }));
      row.append(l, v);
      return row;
    });
    body.replaceChildren(...rows);
  }

  /** Place each maptext box like its sprite: (maptext_x, maptext_y) from the
   * atom's pixel position in BYOND's bottom-up coordinates.
   * Legacy views use the DOM layer. Pipeline views use it for boxes whose
   * rasterization failed. */
  drawMaptext() {
    const v = this.view;
    if (!v) return;
    const H = this.canvas.height;
    const items: MaptextItem[] = [];
    for (let i = 0; i < this.maptexts.length; i++) {
      const m = this.maptexts[i];
      if (v.pipeline) {
        // Start decoding even when a cached pipeline frame skips drawing.
        const request = { html: m.html, w: m.w, h: m.h };
        this.maptextLayer.raster(request);
        if (!this.maptextLayer.rasterFailed(request)) continue;
      }
      const op = { id: m.id, tx: m.tx, ty: m.ty, abs: m.abs, px: m.px, py: m.py } as DrawOp;
      const [left, bottom] = this.spriteBox(op);
      const [x, y] = maptextDomPosition(left, bottom, H, m);
      items.push({ key: `${m.id}:${i}`, html: m.html, x, y, w: m.w, h: m.h, alpha: m.alpha });
    }
    this.maptextLayer.update(items, !v.pipeline);
  }

  /** Is anything mid-glide at `now`? */
  gliding(now: number): boolean {
    const [sx, sy] = this.view?.eyeStep ?? [0, 0];
    if (this.followCameraOffset[0] !== -sx || this.followCameraOffset[1] !== -sy) return true;
    for (const g of this.glides.values()) if (now - g.t0 < g.ms) return true;
    return false;
  }

  /** The topmost sprite under the mouse, using its displayed frame and
   * bounds. Mouse-opaque sprites also hit on transparent pixels. */
  hit(ev: Pick<MouseEvent, 'clientX' | 'clientY'>, point?: [number, number]) {
    if (!this.view) return null;
    const [mx, my] = point ?? this.canvasPoint(ev);
    const scene = this.priorPick;
    const ops = scene?.ops ?? this.mouseOps;
    const groups = scene?.groups ?? this.pickGroups;
    const [phaseX, phaseY] = scene?.phase ?? this.cameraPhase;
    const [cx, cy] = scene?.camera ?? this.cameraOffset;
    const view = scene?.view ?? this.view;
    const sightFlags = view.sightFlags ?? 0;
    let shaded = false;
    if (this.settings.display.sightShade && view.pipeline && !isFullXray(sightFlags) && sightShadeBlocks(view, mx - Math.round(cx) - phaseX, my - Math.round(cy) - phaseY)) {
      const targets = new Set<string>();
      for (const master of (scene?.masters ?? this.masters).values()) if (master.rt) targets.add(master.rt);
      for (const target of targets) if (isGameColorPlate(target, targets)) { shaded = true; break; }
    }
    let atomsById: ReadonlyMap<number, Atom> | undefined;
    if (shaded && sightFlags) {
      atomsById = this.atomRows.get(view);
      if (!atomsById) {
        const m = new Map<number, Atom>();
        for (const a of view.atoms) m.set(a[0], a);
        this.atomRows.set(view, atomsById = m);
      }
    }
    for (let i = ops.length - 1; i >= 0; i--) {
      const op = ops[i];
      if (shaded && !op.abs) {
        const row = atomsById?.get(op.id);
        const revealed = row ? (xrayRevealsOp(row[3], row[7], sightFlags) || (row[3] === 0 && (sightFlags & SEE_TURFS) !== 0)) : false;
        if (!revealed) continue;
      }
      if (op.groupAnchor || op.mo === 0 || op.target?.startsWith('*')) continue;
      if (op.source && !op.icon && op.mo !== 2) continue;
      // A mouse-transparent or un-relayed offscreen plane master (e.g. lighting,
      // emissive, or mask planes) makes its entire plane click-through, including
      // opaque overlays inherited from an interactive turf or mob.
      const master = (scene?.masters ?? this.masters).get(op.plane);
      const planeMode = (scene?.planeHitModes ?? this.planeHitModes).get(op.plane);
      if (planeMode === 'transparent' || (planeMode === 'opaque-box-only' && op.mo === 1)) continue;
      if (master?.m === 0 || (op.mo === 1 && master?.a === 0)) continue;
      const ic = op.icon ? icon(op.icon) : null;
      const w = ic?.meta.w ?? TILE, h = ic?.meta.h ?? TILE;
      const [left, bottom] = this.spriteBox(op, scene);
      let x = op.abs ? mx : mx - phaseX, y = op.abs ? my : my - phaseY;
      if (master?.tr) {
        const cx = this.canvas.width / 2, cy = this.canvas.height / 2;
        const point = inversePoint(master.tr, x - cx, y - cy);
        if (!point) continue;
        x = point[0] + cx;
        y = point[1] + cy;
      }
      const planeX = x, planeY = y;
      const inGroup = (groupId: number): [number, number] | null => {
        let gx = planeX, gy = planeY;
        const parents: DrawOp[] = [];
        for (let group = groups.get(groupId); group; group = groups.get(group.parentGroup!)) parents.push(group);
        for (const group of parents.reverse()) {
          if (group.target?.startsWith('*') || (!group.alpha && op.mo === 1)) return null;
          if (!group.transform) continue;
          const [left, bottom] = this.spriteBox(group, scene);
          const meta = icons.get(group.icon)?.meta;
          const cx = left + (meta?.w ?? TILE) / 2, cy = bottom + (meta?.h ?? TILE) / 2;
          const p = inversePoint(group.transform, gx - cx, gy - cy);
          if (!p) return null;
          gx = p[0] + cx; gy = p[1] + cy;
        }
        return [gx, gy];
      };
      if (op.group !== undefined) {
        const p = inGroup(op.group);
        if (!p) continue;
        [x, y] = p;
      }
      const point = op.transform ? inversePoint(op.transform, x - left - w / 2, y - bottom - h / 2) : [x - left - w / 2, y - bottom - h / 2];
      if (!point) continue;
      const ix = Math.floor(point[0] + w / 2), iy = Math.floor(point[1] + h / 2);
      const id = op.hitId ?? op.id;
      const hit = () => {
        let reportX = ix, reportY = iy;
        // Opacity uses the leaf pixel. Click parameters belong to the atom
        // which receives Click(), even outside the bounds of its base icon.
        const owner = op.hitOrigin;
        if (owner) {
          const meta = icons.get(owner.icon)?.meta;
          const hw = (meta?.w ?? TILE) / 2, hh = (meta?.h ?? TILE) / 2;
          const p = owner.group === op.group ? [x, y] :
            owner.group === undefined ? [planeX, planeY] : inGroup(owner.group);
          if (p) {
            const dx = p[0] - left + owner.dx - hw, dy = p[1] - bottom + owner.dy - hh;
            const local = owner.transform ? inversePoint(owner.transform, dx, dy) : [dx, dy];
            if (local) { reportX = Math.floor(local[0] + hw); reportY = Math.floor(local[1] + hh); }
          }
        }
        return { op, ops, id, ix: reportX, iy: reportY, grabX: mx - left, grabY: my - bottom, now: scene?.now ?? this.frameNow };
      };
      if (ix < 0 || iy < 0 || ix >= w || iy >= h) continue;
      if (op.mo === 2) return hit();
      if (!ic || op.alpha === 0) continue;
      const st = ic.meta.states[op.state] ?? ic.meta.states[''];
      if (!st) continue;
      const cols = ic.meta.cols;
      const idx = opFrameIndex(st, op, scene?.now ?? this.frameNow, false, !op.screen && this.isAtomMoving(op.id, scene?.now ?? this.frameNow));
      const sx = (idx % cols) * w + ix;
      const sy = Math.floor(idx / cols) * h + (h - 1 - iy);
      if (alphaAt(ic.img, sx, sy, op.colors) > 0) return hit();
    }
    return null;
  }

  private updateHover() {
    const point = this.hoverPoint;
    if (!point) return;
    const canvasPoint = this.canvasPoint(point);
    const [mx, my] = canvasPoint;
    this.mouse = [Math.floor(mx), Math.floor(this.canvas.height - my)];
    const inside = mx >= 0 && my >= 0 && mx < this.canvas.width && my < this.canvas.height;
    const h = inside ? this.hit(point, canvasPoint) : null;
    const id = h?.id ?? 0;
    if (id === this.hovered) return;
    const base = { ix: (h?.ix ?? 15) + 1, iy: (h?.iy ?? 15) + 1,
      shift: point.shiftKey, ctrl: point.ctrlKey, alt: point.altKey, sl: screenLoc(mx, my) };
    if (this.hovered) this.send({ t: 'mouse_exited', id: this.hovered, ...base });
    if (id) this.send({ t: 'mouse_entered', id, ...base });
    this.hovered = id;
  }

  /** Send a click as BYOND reports it: icon-x/y, button, modifiers, screen-loc. */
  sendClick(ev: MouseEvent, button: 'left' | 'right' | 'middle', double = false) {
    const h = this.hit(ev);
    if (!h || !this.view) return;
    const [mx, my] = this.canvasPoint(ev);
    const sl = screenLoc(mx, my);
    if (!double && this.settings.display.clickRipples && this.ws.readyState === WebSocket.OPEN) {
      const [wx, wy] = this.viewOrigin();
      this.feedback.pulse(performance.now(), () => {
        const [x, y] = this.viewOrigin();
        return this.feedbackPosition(h.op.screen ? mx : mx + wx - x, h.op.screen ? my : my + wy - y);
      });
    }
    this.send({ t: 'click', id: h.id, ix: h.ix + 1, iy: h.iy + 1, button, shift: ev.shiftKey, ctrl: ev.ctrlKey, alt: ev.altKey, sl, double });
  }

  private feedbackPosition(x: number, y: number): [number, number] {
    return [100 * x / this.canvas.width, 100 * (1 - y / this.canvas.height)];
  }

  private rasterViewOrigin(): [number, number] {
    const { cx, cy, rx, ry } = this.view!;
    return [(cx - rx) * TILE - Math.round(this.cameraOffset[0]), (cy - ry) * TILE - Math.round(this.cameraOffset[1])];
  }

  private viewOrigin(): [number, number] {
    const [x, y] = this.rasterViewOrigin();
    return [x - this.cameraPhase[0], y - this.cameraPhase[1]];
  }

  sendMouse(ev: MouseEvent, t: 'mouse_down' | 'mouse_up' | 'mouse_drag' | 'mouse_drop', button: 'left' | 'right' | 'middle') {
    const rect = this.canvas.getBoundingClientRect();
    const inside = ev.clientX >= rect.left && ev.clientX < rect.right && ev.clientY >= rect.top && ev.clientY < rect.bottom;
    const h = inside ? this.hit(ev) : null;
    const [mx, my] = this.canvasPoint(ev);
    const sl = screenLoc(mx, my);
    this.send({ t, id: h?.id ?? 0, ix: (h?.ix ?? 15) + 1, iy: (h?.iy ?? 15) + 1, button, shift: ev.shiftKey, ctrl: ev.ctrlKey, alt: ev.altKey, sl });
    return h;
  }

  private iconFrame(op: DrawOp, now: number, startPlayback = true) {
    const ic = icon(op.icon);
    const state = ic && (ic.meta.states[op.state] ?? ic.meta.states['']);
    if (!ic || !state) return null;
    const { w, h, cols } = ic.meta;
    const frame = opFrameIndex(state, op, now, startPlayback, !op.screen && this.isAtomMoving(op.id, now));
    return { image: tint(ic.img, frame % cols * w, Math.floor(frame / cols) * h, w, h, op.colors), sw: w, sh: h };
  }

  private canPreviewDrag(source: NonNullable<ReturnType<Game['hit']>>): boolean {
    if (source.op.grid) return false;
    if (source.op.screen) return (source.op.mo ?? 1) > 0;
    if (source.id === this.view?.mobId) return true;
    const row = this.view?.atoms.find(a => a[0] === source.id);
    return row ? row[3] > 0 : false;
  }

  private startDragPreview(source: NonNullable<ReturnType<Game['hit']>>) {
    const root = source.op;
    const members = source.ops;
    const anchors = new Map(members.filter(op => op.groupAnchor).map(op => [op.group!, op]));
    // Work in local coordinates so a new view during the drag cannot move the grab point.
    const result = this.renderGroupSurface({ ...root, icon: '', transform: undefined, colors: [], alpha: 1, filters: undefined },
      members, op => this.iconFrame(op, source.now, false),
      (op, _w, h) => [op.px - root.px, root.py - op.py - h], undefined, anchors, []);
    if (!result) return;
    const ghost = result.canvas;
    const rect = this.canvas.getBoundingClientRect();
    const sx = rect.width / this.canvas.width, sy = rect.height / this.canvas.height;
    ghost.className = 'drag-ghost';
    ghost.setAttribute('aria-hidden', 'true');
    Object.assign(ghost.style, { width: `${ghost.width * sx}px`, height: `${ghost.height * sy}px` });
    document.body.append(ghost);
    this.dragPreview = { ghost, offsetX: (result.x - source.grabX) * sx, offsetY: (result.y + source.grabY) * sy };
  }

  private moveDragPreview(e: MouseEvent) {
    if (!this.dragPreview) return;
    const { ghost, offsetX, offsetY } = this.dragPreview;
    Object.assign(ghost.style, floatingPosition(e.clientX + offsetX, e.clientY + offsetY));
  }

  private clearDragPreview() {
    this.dragPreview?.ghost.remove();
    this.dragPreview = undefined;
    if (!this.mousePress?.dragging) document.body.classList.remove('map-dragging');
  }

  private cancelMousePress() {
    const press = this.mousePress;
    if (!press) return;
    this.mousePress = null;
    this.clearDragPreview();
    this.suppressClick = true;
    this.suppressDblClick = true;
    this.send({ t: 'mouse_up', id: 0, button: press.button });
  }

  private refreshMacros() {
    this.macros.clear();
    for (const [name, macro] of activeSkinMacros(this.macroState)) this.macros.set(name, macro);
    this.refreshInputMode();
  }

  private refreshInputMode() {
    this.input.refresh();
    setGameInputMode(this.input.gameMode);
  }

  bindInput() {
    const cmd = $<HTMLInputElement>('cmd');
    const walk = $<HTMLButtonElement>('walk-toggle');
    // Avoid focusing the chrome (and releasing held keys) on a pointer click.
    walk.onmousedown = event => event.preventDefault();
    walk.onclick = () => {
      focusGameControl('view');
      this.input.toggleWalk();
    };
    this.input = new GameInput({
      onWalk: active => walk.setAttribute('aria-pressed', String(active)),
      stage: $('stage'), macros: this.macros,
      move: dir => {
        this.lastWalkingStep = performance.now();
        this.send({ t: 'move', dir });
      }, tickLag: () => this.view?.tl,
      tickPhase: () => this.clock?.at,
      runMacro: (command, key) => {
        if (key === 'Escape' && this.macros.has('ESCAPE') && $('game').dataset.panel !== 'map' && innerWidth <= 900) {
          focusGameControl('view');
        }
        this.runCommand(command, key);
      },
      shortcut: e => {
        if (e.ctrlKey || e.metaKey || (e.code !== 'F3' && e.code !== 'F4')) return false;
        if (e.shiftKey && (e.altKey || e.code === 'F3')) return false;
        if (!e.altKey && !e.shiftKey && (this.macros.has(e.code) || this.macros.has('ANY'))) return false;
        if (e.code === 'F3') this.devtools.toggleTelemetry();
        else this.devtools.toggleInspector();
        return true;
      },
    });
    this.refreshInputMode();
    bindCommandBar(cmd, line => {
      if (this.ws.readyState !== WebSocket.OPEN) return false;
      if (this.inputCommand) {
        const sep = this.inputCommand.endsWith(' ') || this.inputCommand.endsWith('"') ? '' : ' ';
        this.runCommand(`${this.inputCommand}${sep}${line}`);
      } else {
        const [first, ...rest] = line.split(' ');
        if (this.verbs.includes(first)) this.send({ t: 'cmd', verb: first, arg: rest.join(' ') });
        else this.send({ t: 'cmd', verb: 'say', arg: line });
      }
      return true;
    }, e => !!macroCommand(this.macros, e, false, false));
    const wantsMenu = (e: MouseEvent) =>
      !this.bridge && this.popupMenusEnabled && (e.shiftKey || !skinFlag(this.skinWinget('map', 'right-click'), false));
    const requestMenu = (e: MouseEvent) => {
      if (!this.view) return;
      const [mx, my] = this.canvasPoint(e);
      const scene = this.priorPick;
      const v = scene?.view ?? this.view;
      const camera = scene?.camera ?? this.cameraOffset;
      const phase = scene?.phase ?? this.cameraPhase;
      const x = mx - Math.round(camera[0]) - phase[0], y = my - Math.round(camera[1]) - phase[1];
      const hit = this.hit(e);
      if (this.settings.display.sightShade && !hit?.op.screen && !hit && !isFullXray(v.sightFlags ?? 0) && sightShadeBlocks(v, x, y)) return;
      const tile = [v.cx - v.rx + Math.floor(x / TILE), v.cy - v.ry + Math.floor(y / TILE)];
      this.send({ t: 'context_menu', request: this.verbMenu.begin(), id: hit?.id ?? 0, tile,
        x: Math.round(e.clientX), y: Math.round(e.clientY) });
    };
    document.addEventListener('pointerdown', e => this.verbMenu.outside(e.target), true);
    window.addEventListener('keydown', e => {
      if (e.key === 'Escape' && this.verbMenu.escape()) {
        e.preventDefault();
        e.stopImmediatePropagation();
      }
    }, true);
    let popupPress = false;
    this.canvas.addEventListener('pointerdown', (e) => {
      popupPress = e.button === 2 && wantsMenu(e);
      if (popupPress) {
        e.preventDefault();
        requestMenu(e);
        return;
      }
      this.canvas.focus({ preventScroll: true });
      if (e.button === 0 && this.devtools.shouldInterceptClick(e)) {
        const h = this.hit(e);
        if (h) this.devtools.inspectId(h.op.id);
        this.suppressClick = true;
        this.suppressDblClick = true;
        return;
      }
      if (this.mousePress || e.button > 2) return;
      const button = mouseButton(e);
      this.suppressClick = false;
      this.suppressDblClick = false;
      let source = this.sendMouse(e, 'mouse_down', button);
      if (source && button === 'left' && this.canPreviewDrag(source)) {
        // Animation can update the drawn slots before the drag threshold is reached.
        const { op: root, id, ops } = source;
        const sameAbs = (a?: [number, number], b?: [number, number]) =>
          a === b || (!!a && !!b && a[0] === b[0] && a[1] === b[1]);
        const planeModes = this.priorPick?.planeHitModes ?? this.planeHitModes;
        const members = ops.filter(op => op.id === root.id && sameAbs(op.abs, root.abs) &&
          (id === root.id || op.hitId === id) &&
          (op.groupAnchor || (op.mo !== 0 && planeModes.get(op.plane) !== 'transparent')));
        source = { ...source, op: { ...root }, ops: members.map(op => ({ ...op })) };
      }
      this.mousePress = { button, x: e.clientX, y: e.clientY, dragging: false, pointerId: e.pointerId, source };
    });
    window.addEventListener('pointermove', (e) => {
      const press = this.mousePress;
      if (!press?.source || e.pointerId !== press.pointerId) return;
      if (!press.dragging) {
        if (Math.hypot(e.clientX - press.x, e.clientY - press.y) < (press.button === 'left' ? 6 : 3)) return;
        press.dragging = true;
        document.body.classList.add('map-dragging');
        if (press.button === 'left' && this.canPreviewDrag(press.source)) {
          this.startDragPreview(press.source);
        }
      }
      this.sendMouse(e, 'mouse_drag', press.button);
      this.moveDragPreview(e);
    });
    window.addEventListener('pointerup', (e) => {
      const press = this.mousePress;
      if (!press || e.pointerId !== press.pointerId) return;
      const button = mouseButton(e);
      if (button !== press.button) return;
      if (press.dragging) this.sendMouse(e, 'mouse_drop', button);
      this.sendMouse(e, 'mouse_up', button);
      this.suppressClick = press.dragging;
      this.suppressDblClick = press.dragging;
      this.mousePress = null;
      this.clearDragPreview();
    });
    window.addEventListener('pointercancel', e => {
      if (this.mousePress?.pointerId === e.pointerId) this.cancelMousePress();
    });
    window.addEventListener('keydown', e => {
      if (e.key === 'Escape' && !isCompositionKey(e)) this.cancelMousePress();
    }, true);
    window.addEventListener('contextmenu', () => {
      if (this.mousePress?.button === 'left') this.cancelMousePress();
    }, true);
    this.canvas.addEventListener('click', (e) => {
      if (this.suppressClick) { this.suppressClick = false; return; }
      this.sendClick(e, 'left');
    });
    this.canvas.addEventListener('dblclick', (e) => {
      if (this.suppressDblClick) { this.suppressDblClick = false; return; }
      this.sendClick(e, 'left', true);
    });
    this.canvas.addEventListener('contextmenu', (e) => {
      e.preventDefault();
      if (!popupPress) {
        if (wantsMenu(e)) requestMenu(e);
        else if (this.suppressClick) this.suppressClick = false;
        else this.sendClick(e, 'right');
      }
      popupPress = false;
    });
    this.canvas.addEventListener('auxclick', (e) => {
      if (e.button === 1) {
        e.preventDefault();
        this.sendClick(e, 'middle');
      }
    });
    window.addEventListener('resize', () => {
      this.fitCanvas();
      this.fitWindows();
    });
    this.canvas.tabIndex = 0;
    this.canvas.addEventListener('mousemove', (e) => {
      const previous = this.hoverPoint;
      this.hoverPoint = e;
      if (previous?.clientX === e.clientX && previous.clientY === e.clientY) return;
      this.updateHover();
    });
    this.canvas.addEventListener('mouseleave', () => {
      if (this.hovered) this.send({ t: 'mouse_exited', id: this.hovered, ix: 16, iy: 16 });
      this.hovered = 0;
      this.hoverPoint = undefined;
    });
    this.canvas.addEventListener('wheel', (e) => {
      if (!this.view) return;
      e.preventDefault();
      const h = this.hit(e);
      const [mx, my] = this.canvasPoint(e);
      const sl = screenLoc(mx, my);
      const dx = e.deltaX > 0 ? 120 : e.deltaX < 0 ? -120 : 0;
      const dy = e.deltaY < 0 ? 120 : e.deltaY > 0 ? -120 : 0;
      this.send({ t: 'mouse_wheel', id: h?.id ?? 0, dx, dy, ix: (h?.ix ?? 15) + 1, iy: (h?.iy ?? 15) + 1, shift: e.shiftKey, ctrl: e.ctrlKey, alt: e.altKey, sl });
    }, { passive: false });
    window.addEventListener('blur', () => {
      this.cancelMousePress();
      // Focus can enter an iframe without bubbling focusin to the parent.
      setTimeout(() => {
        const frame = document.activeElement;
        for (const w of this.windows.values()) if (w.frame === frame && !w.box.inert) this.floating.focus(w.id);
      });
    });
    document.addEventListener('visibilitychange', () => {
      this.performanceMeter.reset();
      this.devtools.movement?.hold(performance.now(), 0);
      setPerformanceSample();
      if (!document.hidden) return;
      this.feedback.clearPulses();
      this.cancelMousePress();
    });
    window.addEventListener('message', (e) => {
      // Only our own browse() windows may send Topic() calls.
      const from = [...this.windows.values()].find((w) => w.frame.contentWindow === e.source);
      if (!from || !e.data || typeof e.data !== 'object') return;
      const state = this.frameOutput.get(from.frame);
      if ('dmrunReleaseDirections' in e.data) {
        if (e.source && from.selfManaged && state && state.gen === e.data.generation &&
            e.data.dmrunReleaseDirections === true && Object.keys(e.data).length === 2) this.panelKeys.release(state);
        return;
      }
      if ('dmrunWalk' in e.data) {
        if (!e.source || !from.selfManaged || !isIframeWalkMessage(e.data, state?.gen)) return;
        if (!e.data.dmrunWalk || (this.shown(from) && !from.frame.inert && !from.box.inert)) {
          this.input.setFrameWalk(from.frame, e.data.dmrunWalk);
        }
        return;
      }
      if (state && e.data?.dmrunDocumentLoaded === state.gen) {
        state.ready = true;
        if (from.id === 'tooltip') this.syncTooltipFonts(from);
        this.postBox(from);
        from.frame.contentWindow?.postMessage({ dmrunMuted: this.settings.audio.muted }, '*');
        for (const item of state.queue.splice(0)) {
          from.frame.contentWindow?.postMessage({ dmrunOutput: item, generation: state.gen }, '*');
        }
        if (from.docked === 'stat') {
          state.dockReady = true;
          this.showDocked(from);
        }
        this.focusWindowIfRequested(from);
        return;
      }
      if (e.data?.generation !== undefined && e.data.generation !== state?.gen) return;
      if (e.data.dmrunEscape === true && state && e.data.generation === state.gen && from.overlay && this.shown(from) &&
          !document.querySelector('.modal, dialog[open], #player-settings[open]')) {
        const macro = this.macros.get('ESCAPE');
        if (macro) {
          this.cancelMousePress();
          this.runCommand(macro.command, 'Escape');
        }
      }
      if (isIframeHotkeyPayload(e.data.dmrunHotkey) && state && e.data.generation === state.gen &&
          !document.hidden && !document.querySelector('.modal, dialog[open], #player-settings[open]')) {
        const hk = e.data.dmrunHotkey;
        const synth = {
          code: hk.code,
          key: hk.key,
          shiftKey: !!hk.shift,
          ctrlKey: !!hk.ctrl,
          altKey: !!hk.alt,
          metaKey: false,
          repeat: !!hk.repeat,
          isComposing: false,
          keyCode: 0,
        } as KeyboardEvent;
        if (hk.kind === 'down') {
          if (!hk.repeat) {
            const match = macroCommand(this.macros, synth, false, true);
            if (match) this.runCommand(...match);
          }
        } else {
          const match = macroCommand(this.macros, synth, true, true);
          if (match) this.runCommand(...match);
        }
      }
      if (e.data.dmrunFocus === true && state && e.data.generation === state.gen && !from.box.inert) this.floating.focus(from.id);
      if ('dmrunDragZone' in e.data && isDragZonePayload(e.data.dmrunDragZone) && state && e.data.generation === state.gen &&
          from.selfManaged && !from.docked && !from.overlay && !from.utility) {
        this.updateWindowDragStrip(from, e.data.dmrunDragZone);
      }
      if (isIframeDragStartPayload(e.data.dmrunDragStart) && state && e.data.generation === state.gen &&
          from.selfManaged && !from.docked && !from.overlay && !from.utility && !from.box.inert && this.shown(from)) {
        this.startIframeDrag(from, state, e.data.dmrunDragStart);
      }
      if (isIframeDragMovePayload(e.data.dmrunDragMove) && state && e.data.generation === state.gen &&
          this.activeIframeDrag?.windowId === from.id) {
        const move = e.data.dmrunDragMove;
        if (typeof move.dx === 'number' && typeof move.dy === 'number') {
          this.activeIframeDrag.moveByDelta(move.dx, move.dy);
        } else if (typeof move.clientX === 'number' && typeof move.clientY === 'number') {
          this.activeIframeDrag.moveByIframeClient(move.clientX, move.clientY, move.seq);
        }
      }
      if (e.data.dmrunDragCancel && state && e.data.generation === state.gen && this.activeIframeDrag?.windowId === from.id) {
        const cancel = typeof e.data.dmrunDragCancel === 'object' ? e.data.dmrunDragCancel : null;
        const notify = !!cancel?.notify;
        if (notify && typeof cancel?.dx === 'number' && Number.isFinite(cancel.dx) &&
            typeof cancel?.dy === 'number' && Number.isFinite(cancel.dy)) {
          this.activeIframeDrag.moveByDelta(cancel.dx, cancel.dy);
        }
        this.activeIframeDrag.stop(notify);
      }
      if (from.docked === 'chat' && state && e.data.generation === state.gen && typeof e.data.dmrunCommandInput === 'boolean') {
        from.providesInput = e.data.dmrunCommandInput;
        this.updateCommandBar();
      }
      if (from.docked && state && e.data.generation === state.gen && isDockedBrowserReadyMessage(e.data)) {
        state.dockReady = true;
        this.showDocked(from);
      }
      const href = e.data?.dmrunTopic;
      if (typeof href === 'string') this.send({ t: 'topic', href });
      const call = e.data?.dmrunCall;
      if (typeof call === 'string' && e.data.generation === state?.gen) this.windowCall(from, call, e.data.geometrySequence);
      if (isSubMapSyncPayload(e.data?.dmrunSubmap) && e.data.generation === state?.gen) {
        this.applySubMapSync(from, e.data.dmrunSubmap);
      }
      const lg = e.data?.dmrunLog;
      if (lg && typeof lg.text === 'string') {
        const id = [...this.windows].find(([, w]) => w === from)?.[0];
        (lg.level === 'error' ? console.error : lg.level === 'warn' ? console.warn : console.log)(`[${id}] ${lg.text}`);
      }
      const st = e.data?.dmrunStorage;
      if (st && typeof st.id === 'number') {
        from.frame.contentWindow?.postMessage({ dmrunStorageReply: { id: st.id, value: this.storage(st) }, generation: state?.gen }, '*');
      }
    });
    $<HTMLSelectElement>('live-locale').addEventListener('change', (e) => {
      const locale = (e.target as HTMLSelectElement).value as Locale;
      setLocale(locale);
      this.send({ t: 'locale', locale });
    });
  }

  private leafIcon(op: DrawOp, load: boolean) {
    const revision = assetRevision();
    const cached = this.leafIcons.get(op);
    if (cached?.revision === revision) return cached;
    const loaded = load ? icon(op.icon) : icons.get(op.icon);
    const state = loaded && (loaded.meta.states[op.state] ?? loaded.meta.states['']);
    if (!loaded || !state) return;
    const leaf = { revision, icon: loaded, state };
    this.leafIcons.set(op, leaf);
    return leaf;
  }

  private spriteRevision(ops: readonly DrawOp[]) {
    let revision = 0;
    for (const op of ops) revision = Math.max(revision, assetRevision(op.icon));
    return revision;
  }

  private sceneOps?: readonly DrawOp[];
  private sceneGeneration = -1;
  private sceneRevision = 0;
  private sceneAssets() {
    const generation = assetRevision();
    if (this.sceneOps !== this.ops || generation !== this.sceneGeneration) {
      this.sceneOps = this.ops;
      this.sceneGeneration = generation;
      this.sceneRevision = this.spriteRevision(this.ops);
      const filters = (app: { filters?: AppearanceFilter[] }) => {
        for (const filter of app.filters ?? []) {
          if (filter.icon) this.sceneRevision = Math.max(this.sceneRevision, assetRevision(filter.icon));
        }
      };
      this.ops.forEach(filters);
      this.masters.forEach(filters);
    }
    return this.sceneRevision;
  }

  private refreshAnimatedOps(rev: number) {
    if (this.lastAnimOps === this.ops && this.lastAnimAssetRev === rev) return;
    this.lastAnimOps = this.ops;
    this.lastAnimAssetRev = rev;
    this.animatedOps = this.ops.filter((op) => {
      const ic = icons.get(op.icon);
      const state = ic && (ic.meta.states[op.state] ?? ic.meta.states['']);
      return !!(!op.groupAnchor && state && state.f > 1);
    });
  }

  private recordFrame(now: number, backend: string, drawMs?: number) {
    if (drawMs !== undefined) this.reportGpuInfo(backend === 'canvas' ? canvasGpuInfo : this.gpu?.gpuInfo);
    const movement = this.devtools.movement;
    const v = this.view;
    if (movement && !document.hidden && v) {
      const at = performance.now();
      if (drawMs === undefined) movement.skipSubmit(at, this.frameDecision);
      else movement.submit(at, v.cx * TILE - Math.round(this.cameraOffset[0]) - this.cameraPhase[0],
        v.cy * TILE - Math.round(this.cameraOffset[1]) - this.cameraPhase[1]);
    }
    this.devtools.recordFrame(now, drawMs ?? 0, drawMs !== undefined, backend, this.ops.length, this.emitters.size, this.maptexts.length);
    if (this.settings.display.performanceHud && !document.hidden) {
      const sample = this.performanceMeter.frame(now, drawMs);
      if (sample) setPerformanceSample(sample);
    }
  }

  private reportGpuInfo(gpuInfo?: GpuInfo) {
    if (this.activeGpuInfo === gpuInfo) return;
    this.activeGpuInfo = gpuInfo;
    if (gpuInfo?.renderer) this.canvas.dataset.gpuRenderer = gpuInfo.renderer;
    else delete this.canvas.dataset.gpuRenderer;
    setPlayerMetrics({ gpuInfo, backend: gpuInfo?.backend });
  }

  draw = (stamp: number) => {
    requestAnimationFrame(this.draw);
    const now = this.frameClock.at(stamp);
    if (this.view && this.viewRescue?.capable) this.viewRescue.poll(performance.now());
    const allowed = this.framePacer.allows(now, this.settings.quality.fpsLimit);
    const movement = this.devtools.movement;
    if (movement && !document.hidden) {
      const at = performance.now();
      movement.hold(at, this.input?.movementDirection ?? 0, this.view);
      movement.callback(at, !allowed, stamp);
    }
    if (!allowed) {
      this.frameDecision = 'paced';
      return;
    }
    this.frameDecision = 'initializing';
    const drawStart = performance.now();
    const v = this.view;
    if (!v) return;
    // The selected adapter may still be initializing when the first view arrives.
    if (v.pipeline && this.webgpuGrace !== undefined && !this.gpu) return;
    if (this.presentationDpr !== (window.devicePixelRatio || 1)) this.fitCanvas();
    const activeBackend = this.canvas.dataset.renderer || this.gpu?.kind || 'canvas';
    const wt = this.serverTime(now);
    const animationChanged = wt !== null && (wt < this.animEnd || (this.lastAnimationSample ?? -Infinity) < this.animEnd);
    this.feedback.update(now);
    if (v.pipeline && this.gpuMode !== 'canvas' && this.gpu && !this.gpu.deviceLost &&
        activeBackend === this.gpu.kind && this.gpu.canPresentFrame?.() === false) {
      this.frameDecision = 'backpressure';
      // Keep the last submitted camera, mouse geometry and dirty revisions.
      // Views and input are event-driven; map animation samples elapsed time
      // on the next rAF that can present. Secondary map controls draw in 2D.
      if (this.subMaps.size) this.drawSubMaps(now, animationChanged);
      this.recordFrame(now, activeBackend);
      return;
    }
    this.priorPick = undefined;
    this.painted = true;
    this.frameNow = now;
    this.sampleCamera(now);
    const flicksChanged = this.updateFlicks(now);
    const maxLive = this.particleMaxLive(v);
    let particleLayout = false;
    let particleRevision: number | undefined;
    const particleAssetsChanged = this.emitters.size > 0 && this.particleAssetRevision !== assetRevision();
    if (particleAssetsChanged) this.particleAssetRevision = assetRevision();
    const worldCamX = v.cx * TILE - this.cameraOffset[0];
    const worldCamY = v.cy * TILE - this.cameraOffset[1];
    for (const emitter of this.emitters.values()) {
      emitter.maxLive = maxLive;
      const bindings = this.particleSlots.get(emitter);
      const cameraShifted = emitter.worldCameraLocked
        ? emitter.syncWorldCamera(worldCamX, worldCamY, v.cz, bindings?.[0]?.baseLinear)
        : (emitter.clearWorldCamera(), false);
      const stepped = emitter.advance(now);
      const live = emitter.hasLiveParticles();
      const burstDirty = this.dirtyParticleEmitters.delete(emitter);
      if (!stepped && !live && !burstDirty && !cameraShifted && !particleAssetsChanged) continue;
      if (this.subMapEmitters.has(emitter)) particleLayout = true;
      if (!bindings?.length) {
        if (!this.subMapEmitters.has(emitter) && (stepped || burstDirty || cameraShifted)) particleLayout = true;
        continue;
      }
      const revision = particleRevision ?? (this.animationRevision + 1);
      let updated = false;
      for (const binding of bindings) {
        if (this.updateParticleBinding(binding, now, revision)) updated = true;
      }
      if (updated && particleRevision === undefined) particleRevision = ++this.animationRevision;
    }
    if (particleRevision !== undefined) this.lastPipelineOps = null;
    const edgeExpired = this.departingAtoms.length > 0 && !this.followCameraOffset[0] && !this.followCameraOffset[1];
    if (edgeExpired) this.departingAtoms = [];
    if (flicksChanged || particleLayout || edgeExpired || this.glideSideDepthChanged(v, now) ||
        animationChanged && (this.lastAnimationSample ?? -Infinity) < this.structuralAnimationEnd) this.layout(v, now);
    else if (animationChanged) this.updateAnimations(wt);
    if (this.subMaps.size) this.drawSubMaps(now, animationChanged);
    // Sub-pixel relay presentation shifts the entire game plate in physical pixels.
    // Only enable it for detached observers (when the followed eye sprite is not drawn
    // inside the world plate), because the followed player sprite is rasterized onto the
    // integer-pixel overscan plate and fractional relay panning would shift the centered
    // player sprite backward by up to 1 map pixel on every integer pixel crossing.
    this.phaseRelay = this.physicalCamera && !this.drawsEye && this.gpu && v.pipeline && this.gpuMode !== 'canvas' &&
      (!this.canvas.dataset.renderer || this.canvas.dataset.renderer === this.gpu.kind)
      ? this.physicalCameraRelay() : undefined;
    this.cameraPhase = this.phaseRelay ? this.sampleCameraPhase() : [0, 0];
    const moved = this.frameMotion.sample(v, this.cameraOffset, this.glides, now, this.cameraPhase);
    const cameraAt = movement && !document.hidden ? performance.now() : undefined;
    if (movement && cameraAt !== undefined) {
      const detailGlide = movement.samplingViewDetail && v.eyeId !== undefined ? this.glides.get(v.eyeId) : undefined;
      const glideSample = !detailGlide ? 'none' : now < detailGlide.t0 && 'before' in detailGlide && detailGlide.before
        ? 'prior' : now <= detailGlide.t0 ? 'anchor' : now < detailGlide.t0 + detailGlide.ms ? 'slide' : 'settled';
      const active = glideSample !== 'none' && glideSample !== 'settled';
      movement.sampleCamera(cameraAt, v.cx * TILE - Math.round(this.cameraOffset[0]) - this.cameraPhase[0],
        v.cy * TILE - Math.round(this.cameraOffset[1]) - this.cameraPhase[1], now, active,
        this.phaseRelay ? this.cameraPhase : undefined, glideSample);
    }
    // Both renderers can keep the last pixels until a view, resource,
    // animated DMI frame or maptext changes.
    const timing: SlowFrameStages | undefined = movement?.timingFrame && cameraAt !== undefined ? {
      beforeCameraMs: cameraAt - drawStart, assetsMs: 0, hoverMs: 0,
      gpuPipelineMs: 0, gpuGraphMs: 0, gpuPresentMs: 0, canvasMs: 0, maptextMs: 0,
    } : undefined;
    let stageAt = timing ? performance.now() : 0;
    const assets = this.sceneAssets();
    this.refreshAnimatedOps(assets);
    let framesChanged = false;
    if (this.frameIndices.length < this.animatedOps.length) this.frameIndices = new Int32Array(this.animatedOps.length);
    for (let i = 0; i < this.animatedOps.length; i++) {
      const op = this.animatedOps[i];
      const ic = icons.get(op.icon)!;
      const state = (ic.meta.states[op.state] ?? ic.meta.states[''])!;
      const frame = opFrameIndex(state, op, now, true, !op.screen && this.isAtomMoving(op.id, now));
      if (frame !== this.frameIndices[i]) framesChanged = true;
      this.frameIndices[i] = frame;
    }
    const maptextChanged = this.lastMaptextRevision !== maptextRevision();
    const spritesChanged = moved || this.lastPipelineOps !== this.ops ||
      this.lastPipelineAssets !== assets || framesChanged;
    if (timing) {
      const at = performance.now();
      timing.assetsMs = at - stageAt;
      stageAt = at;
    }
    // Re-pick with the geometry sampled for this frame. The press retains its own hit.
    if (spritesChanged || this.hoverGeometryChanged) this.updateHover();
    this.hoverGeometryChanged = false;
    if (timing) timing.hoverMs = performance.now() - stageAt;
    if (!this.gpu?.deviceLost && !spritesChanged && !maptextChanged) {
      this.frameDecision = this.gliding(now) ? 'between-pixels' :
        this.input?.directionHeld ? 'awaiting-step' : 'stationary';
      this.recordFrame(now, activeBackend);
      return;
    }
    this.frameDecision = moved ? 'motion' : 'scene';
    this.frameMotion.submitted();
    this.lastPipelineOps = this.ops;
    this.lastPipelineAssets = assets;
    this.lastMaptextRevision = maptextRevision();
    if (v.pipeline) {
      if (timing) stageAt = performance.now();
      const inGpu = this.gpuMode === 'canvas' ? this.setFallback() : this.drawGPUPipeline(now, timing);
      if (timing && this.gpuMode !== 'canvas') timing.gpuPipelineMs = performance.now() - stageAt;
      if (!inGpu) {
        if (timing) stageAt = performance.now();
        this.cameraPhase = [0, 0];
        if (this.gpu && this.gpu.canvas.style.display !== 'none') this.gpu.canvas.style.display = 'none';
        if (this.canvas.dataset.renderer !== 'canvas') this.canvas.dataset.renderer = 'canvas';
        const { ctx } = this;
        ctx.fillStyle = '#000';
        ctx.fillRect(0, 0, this.canvas.width, this.canvas.height);
        this.drawPipeline(now);
        if (timing) timing.canvasMs = performance.now() - stageAt;
      } else this.hideCanvasPresentation();
      if (timing) stageAt = performance.now();
      this.drawMaptext();
      if (timing) timing.maptextMs = performance.now() - stageAt;
      if (ordinaryEye(v) && !this.surfaceFov) {
        this.presentedSurfaces = { view: v, now, offset: [
          Math.round(this.cameraOffset[0]) + this.cameraPhase[0],
          Math.round(this.cameraOffset[1]) + this.cameraPhase[1],
        ], lighting: this.surfaceLighting, webgpu: inGpu && this.gpu?.kind === 'webgpu' };
      } else this.presentedSurfaces = undefined;
      const usedBackend = inGpu ? (this.gpu?.kind ?? 'webgl') : 'canvas';
      const done = performance.now();
      if (timing && cameraAt !== undefined) movement?.slowFrame(done, usedBackend, done - drawStart, done - cameraAt, timing);
      this.recordFrame(now, usedBackend, done - drawStart);
      return;
    }
    if (timing) stageAt = performance.now();
    this.hideCanvasPresentation();
    this.setFallback(this.gpuMode === 'canvas' ? undefined : 'legacy_view');
    if (this.gpu && this.gpu.canvas.style.display !== 'none') this.gpu.canvas.style.display = 'none';
    if (this.canvas.dataset.renderer !== 'canvas') this.canvas.dataset.renderer = 'canvas';
    const { ctx } = this;
    ctx.fillStyle = '#000';
    ctx.fillRect(0, 0, this.canvas.width, this.canvas.height);
    const maptextAt = timing ? performance.now() : 0;
    this.drawMaptext();
    if (timing) timing.maptextMs = performance.now() - maptextAt;
    const planeCanvas = this.planeCanvas;
    if (planeCanvas.width !== this.canvas.width || planeCanvas.height !== this.canvas.height) {
      planeCanvas.width = this.canvas.width;
      planeCanvas.height = this.canvas.height;
    }
    const planeCtx = planeCanvas.getContext('2d', { willReadFrequently: true })!;
    const planes = [...new Set([...this.ops.map(op => op.plane), ...this.masters.keys()])].sort((a, b) => a - b);
    let index = 0;
    for (const plane of planes) {
      const master = this.masters.get(plane);
      const target = master ? planeCtx : ctx;
      if (master) target.clearRect(0, 0, planeCanvas.width, planeCanvas.height);
      while (index < this.ops.length && this.ops[index].plane === plane) {
      const op = this.ops[index++];
      const ic = icon(op.icon);
      if (!ic) continue;
      // A missing state draws the icon's default ("") state, as in BYOND.
      const st = ic.meta.states[op.state] ?? ic.meta.states[''];
      if (!st) continue;
      const idx = opFrameIndex(st, op, now, true, !op.screen && this.isAtomMoving(op.id, now));
      const { w, h, cols } = ic.meta;
      const sx = (idx % cols) * w;
      const sy = Math.floor(idx / cols) * h;
      const [left, bottom] = this.spriteBox(op);
      const dx = left;
      const dy = this.canvas.height - bottom - h;
      if (!op.transform && (dx < -w || dy < -h || dx > this.canvas.width || dy > this.canvas.height)) continue;
      const paint = (canvas: CanvasRenderingContext2D) => {
        this.withParticleClip(canvas, op, () => {
          canvas.globalAlpha = op.alpha;
          withTransform(canvas, op.transform, dx, dy, w, h, (x, y) => {
            if (op.colors.length) canvas.drawImage(tint(ic.img, sx, sy, w, h, op.colors), x, y);
            else canvas.drawImage(ic.img, sx, sy, w, h, x, y, w, h);
          });
          canvas.globalAlpha = 1;
        });
      };
      if (op.blend === 4 && master) drawMultiply(target, paint, op.transform ? undefined : [dx, dy, w, h]);
      else {
        target.globalCompositeOperation = blendMode(op.blend);
        paint(target);
        target.globalCompositeOperation = 'source-over';
      }
      }
      if (master) {
        if (master.c) {
          const matrix = colorMatrix(master.c);
          if (matrix) {
            const pixels = planeCtx.getImageData(0, 0, planeCanvas.width, planeCanvas.height);
            applyColorMatrix(pixels.data, matrix);
            planeCtx.putImageData(pixels, 0, 0);
          }
        }
        ctx.globalAlpha = (master.a ?? 255) / 255;
        ctx.globalCompositeOperation = blendMode(master.b ?? 0);
        withTransform(ctx, master.tr, 0, 0, planeCanvas.width, planeCanvas.height, (x, y) => ctx.drawImage(planeCanvas, x, y));
        ctx.globalAlpha = 1;
        ctx.globalCompositeOperation = 'source-over';
      }
    }
    const done = performance.now();
    if (timing && cameraAt !== undefined) {
      timing.canvasMs = done - stageAt - timing.maptextMs;
      movement?.slowFrame(done, 'canvas', done - drawStart, done - cameraAt, timing);
    }
    this.recordFrame(now, 'canvas', done - drawStart);
  };

  private whenWingetReady(controls: string[], props: string[], reply: () => void): void {
    if (!this.webgpuStartup || this.webgpuGrace === undefined || this.gpu || !controls.includes('') || !props.includes('hwmode')) {
      reply();
      return;
    }
    let completed = false;
    const ready = () => {
      if (completed) return;
      completed = true;
      clearTimeout(timer);
      // A map already on screen gets a frame with the selected backend first.
      if (this.view?.pipeline && document.visibilityState === 'visible') requestAnimationFrame(reply);
      else reply();
    };
    const timer = setTimeout(ready, WEBGPU_STARTUP_GRACE_MS);
    void this.webgpuStartup.then(ready);
  }

  private mapHardwareMode(): boolean {
    if (this.canvas.dataset.renderer === 'canvas' || (this.view && !this.view.pipeline)) return false;
    // Login can ask before the first map arrives. Initialize the compositor
    // the map will use, retaining its context for the first draw.
    return this.ensureGpu()?.hardware ?? false;
  }

  private cancelWebGPURequest() {
    this.attemptedWebGPU = false;
    this.webgpuStartup = undefined;
    clearTimeout(this.webgpuGrace);
    this.webgpuGrace = undefined;
    this.pendingWebGPU?.dispose();
    this.pendingWebGPU = undefined;
  }

  private disposeGpu() {
    this.cancelWebGPURequest();
    if (this.fogGridSurface) {
      this.gpu?.destroy(this.fogGridSurface);
      this.fogGridSurface = undefined;
      this.fogGridKey = '';
    }
    this.gpuGraph?.dispose();
    this.gpuTextures?.dispose();
    this.gpu?.dispose();
    this.gpu?.canvas.remove();
    this.gpu = null;
    this.gpuGraph = null;
    this.gpuTextures = null;
    this.gpuSize = '';
    this.lastPipelineOps = null;
    delete this.canvas.dataset.renderer;
    if (this.activeGpuInfo?.backend !== 'canvas') this.reportGpuInfo();
  }

  private reportWebGPU(state?: WebGPUStatus['state'], error?: unknown) {
    // Driver stack traces may contain paths. Display only the first line, locally.
    const detail = (error instanceof Error ? error.message : typeof error === 'string' ? error : '').split('\n', 1)[0].trim().slice(0, 160);
    this.webgpuStatus = state ? { state, detail: detail || undefined } : undefined;
    setPlayerMetrics({ webgpuStatus: this.webgpuStatus });
  }

  private startWebGPU() {
    if ((this.gpuMode !== 'webgpu' && this.gpuMode !== 'auto') || this.attemptedWebGPU) return;
    this.attemptedWebGPU = true;
    if (globalThis.isSecureContext === false) { this.reportWebGPU('insecure'); return; }
    if (!navigator.gpu) { this.reportWebGPU('noApi'); return; }
    this.reportWebGPU('pending');
    const allowSoftware = this.gpuMode === 'webgpu' && this.search.get('webgpu-software') === '1';
    // Give the preferred device a head start. A slow adapter request must not
    // block the map or hwmode indefinitely; WebGL may present in the meantime.
    this.webgpuGrace = setTimeout(() => { this.webgpuGrace = undefined; }, WEBGPU_STARTUP_GRACE_MS);
    const isCurrent = () => this.webgpuStartup === startup;
    const startup: Promise<void> = WebGPUCompositor.create(allowSoftware, isCurrent).then(gpu => {
      if (!isCurrent()) gpu.dispose();
      else if (gpu.deviceLost || (!allowSoftware && gpu.gpuInfo.tier === 'software')) {
        this.reportWebGPU(gpu.deviceLost ? 'firstFrameFailed' : 'software', gpu.lossReason);
        gpu.dispose();
      }
      else if (this.gpu) this.pendingWebGPU = gpu;
      else {
        this.gpuDisabled = false;
        this.attachGpu(gpu);
      }
    }).catch(err => {
      if (isCurrent()) {
        this.reportWebGPU(err instanceof WebGPUUnavailable ? err.state : 'setupFailed', err instanceof WebGPUUnavailable ? undefined : err);
        console.warn('WebGPU unavailable; falling back to WebGL2', err);
      }
    }).finally(() => {
      if (isCurrent()) {
        this.webgpuStartup = undefined;
        clearTimeout(this.webgpuGrace);
        this.webgpuGrace = undefined;
        this.lastPipelineOps = null;
      }
    });
    this.webgpuStartup = startup;
  }

  private ensureGpu(): GPUBackend | null {
    if (this.gpuDisabled || this.gpuMode === 'canvas') return null;
    if (this.gpu) return this.gpu;
    this.startWebGPU();
    if (this.webgpuGrace !== undefined) return null;
    try {
      const gl = new GLCompositor({
        preserveDrawingBuffer: this.search.get('preserveBuffer') === '1',
        skipSoftware: this.gpuMode === 'auto',
      });
      this.attachGpu(gl);
    }
    catch (error) {
      this.gpuDisabled = error instanceof SoftwareWebGL ? 'software_webgl' : 'gpu_unavailable';
      if (this.gpuDisabled === 'gpu_unavailable') console.warn('GPU renderer unavailable; using Canvas', error);
    }
    return this.gpu;
  }

  private promoteWebGPU(draw: () => boolean): boolean {
    const backend = this.pendingWebGPU;
    if (!backend) return false;
    this.pendingWebGPU = undefined;
    const previous = this.gpu;
    if (backend.deviceLost || previous?.kind !== 'webgl' || previous.deviceLost) {
      backend.dispose();
      return false;
    }
    const { gpuGraph: graph, gpuTextures: textures, gpuSize: size, fogGridSurface: oldFogSurface, fogGridKey: oldFogKey } = this;
    this.gpuGraph = null;
    this.gpuTextures = null;
    this.fogGridSurface = undefined;
    this.fogGridKey = '';
    let presented = false;
    try {
      this.attachGpu(backend);
      presented = draw();
    } catch (error) {
      this.reportWebGPU('firstFrameFailed', error);
      console.warn('WebGPU could not draw the map; keeping WebGL2', error);
    }
    if (presented) {
      if (oldFogSurface) previous.destroy(oldFogSurface);
      graph?.dispose();
      textures?.dispose();
      previous.dispose();
      previous.canvas.remove();
      return true;
    }
    if (this.webgpuStatus?.state === 'pending') this.reportWebGPU('firstFrameFailed', this.gpuFallback?.code);
    this.disposeGpu();
    this.attemptedWebGPU = true;
    this.gpu = previous;
    this.gpuGraph = graph;
    this.gpuTextures = textures;
    this.gpuSize = size;
    this.fogGridSurface = oldFogSurface;
    this.fogGridKey = oldFogKey;
    return false;
  }

  private attachGpu(backend: GPUBackend): void {
    if (this.localLighting) backend.enableLocalLighting?.();
    backend.efficientPostFX = this.search.get('postFX') === 'batched';
    if (backend.surfaceWrite) {
      const mode = this.search.get('regionLighting');
      backend.worldShadowReuse = !!backend.supportsWorldShadow && (mode === null || mode === 'world-shadow');
      backend.focusedLighting = backend.worldShadowReuse || mode === 'focused' ||
        mode === null && backend.kind === 'webgpu' && backend.hardware;
      backend.regionLighting = backend.focusedLighting || mode === '1';
    }
    this.gpu = backend;
    this.gpuTextures = new GLTextures(backend);
    this.gpuSize = '';
    const canvas = backend.canvas;
    Object.assign(canvas.style, {
      position: 'absolute', left: '0', top: '0', pointerEvents: 'none',
      display: 'none', width: this.canvas.style.width, height: this.canvas.style.height,
    });
    this.canvas.after(canvas);
  }

  private transformedBoundsYUp(transform: Transform | undefined, x: number, y: number, w: number, h: number, pad: number, originX?: number, originY?: number): [number, number, number, number] {
    const [a, b, c, d, e, f] = transform ?? [1, 0, 0, 0, 1, 0];
    const ox = originX ?? x + w / 2, oy = originY ?? y + h / 2;
    let left = Infinity, bottom = Infinity, right = -Infinity, top = -Infinity;
    for (const [u, v] of [[x, y], [x + w, y], [x, y + h], [x + w, y + h]]) {
      const lx = u - ox, ly = v - oy;
      const px = ox + a * lx + b * ly + c, py = oy + d * lx + e * ly + f;
      if (px < left) left = px;
      if (px > right) right = px;
      if (py < bottom) bottom = py;
      if (py > top) top = py;
    }
    const x0 = Math.floor(left - pad), y0 = Math.floor(bottom - pad);
    return [x0, y0, Math.max(1, Math.ceil(right + pad) - x0), Math.max(1, Math.ceil(top + pad) - y0)];
  }

  private renderNodes(
    scene: ReturnType<Game['indexScene']>, sourceId: (name: string) => string,
    spriteFrame: (op: DrawOp) => number | null,
    overscanPlanes?: ReadonlySet<number>,
  ): { nodes: Map<string, RenderNode>; textSurfaces: Set<string> } {
    const { planeOps, spriteTargets, groupAnchors } = scene;
    const textNodes = new Set<string>();
    // A label on the map must preserve the native world and lighting grid
    // even when a display option such as the frame limit makes it Custom.
    const nativeWorld = hasNativeWorldSurfaces(this.settings.quality);
    const wantsTextSurface = (text: MaptextOp) => !nativeWorld || text.screen;
    for (const [plane, texts] of scene.planeTexts) {
      if (texts.some(wantsTextSurface)) textNodes.add(`plane:${plane}`);
    }
    const nodes = new Map<string, RenderNode>();
    // During a glide the camera changes on every frame, while the flattened
    // appearances (including inline resources) last until the next layout.
    // Compare them once per layout and use their small revision in frame keys.
    const previous = this.gpuLayout;
    if (previous?.scene !== scene) {
      const planes: NonNullable<Game['gpuLayout']>['planes'] = new Map();
      for (const [id, ops] of planeOps) {
        const texts = scene.planeTexts.get(id) ?? [];
        const master = this.masters.get(id);
        const old = previous?.planes.get(id);
        if (!texts.length && previous && old && master === previous.scene.masters.get(id) && sameItems(ops, previous.scene.planeOps.get(id))
            && sameItems(texts, previous.scene.planeTexts.get(id))) {
          planes.set(id, old);
          continue;
        }
        const metadata = cacheKey([master, texts, texts.length ? ops.map(this.drawSequence) : null]);
        const keys = ops.map(drawOpKey);
        planes.set(id, old && metadata === old.metadata && sameItems(keys, old.keys) ? old
          : { metadata, keys, revision: ++this.nextLayoutRevision });
      }
      this.gpuLayout = { scene, planes };
    }
    const addSources = (sources: string[], op: DrawOp, icons: Map<string, RenderNode>) => {
      if (op.source) sources.push(sourceId(op.source));
      if (op.filters?.length) sources.push(...filterSources(op.filters, icons, sourceId, assetRevision));
    };
    const assets = assetRevision();
    for (const [name, op] of spriteTargets) {
      if (op.groupAnchor && op.group !== undefined) {
        let input = this.spriteTargetInputs.get(op);
        if (input?.scene !== scene || input.assets !== assets) {
          const index = scene.indices.get(op) ?? -1;
          const run = index >= 0 ? this.groupRun(this.ops, index, groupAnchors) : { members: [] };
          const members = op.target ? run.members.filter(member => member.source !== op.target) : run.members;
          const groups = new Set([op.group, ...members.map(member => member.group)]);
          const texts = scene.texts.filter(text => text.group !== undefined && groups.has(text.group));
          const planes = new Set([op.plane, ...members.map(member => member.plane), ...texts.map(text => text.plane)]);
          const icons = new Map<string, RenderNode>(), sources: string[] = [];
          addSources(sources, op, icons);
          for (const member of members) addSources(sources, member, icons);
          const selfId = sourceId(name);
          const filteredSources = sources.filter(src => src !== selfId);
          const animated = members.filter(member => spriteFrame(member) !== null);
          input = { scene, assets, members, texts, planes, sources: filteredSources, icons, animation: -1, key: '', animated };
          this.spriteTargetInputs.set(op, input);
        }
        const { members, texts, sources, icons } = input;
        let animation = 0;
        for (const plane of input.planes) animation = Math.max(animation, this.animationRevisions.get(plane) ?? 0);
        if (animation !== input.animation) {
          input.animation = animation;
          input.key = cacheKey([assetRevision(op.icon), this.spriteRevision(members), op, members, texts]);
        }
        for (const [key, node] of icons) nodes.set(key, node);
        if (texts.some(wantsTextSurface)) textNodes.add(`sprite:${name}`);
        nodes.set(`sprite:${name}`, {
          local: `${input.key}|${this.positionKey(members, texts)}|${texts.length ? maptextRevision() : 0}|${input.animated.map(spriteFrame)}`,
          sources,
        });
      } else {
        const sources: string[] = [];
        addSources(sources, op, nodes);
        nodes.set(`sprite:${name}`, {
          local: `${assetRevision(op.icon)}|${drawOpKey(op)}|${spriteFrame(op)}`,
          sources,
        });
      }
    }
    for (const [id, ops] of planeOps) {
      const master = this.masters.get(id);
      let input = this.planeInputs.get(ops);
      if (!input || input.assets !== assets || input.glideIdsVersion !== this.glideIdsVersion) {
        const positioned: DrawOp[] = [], animated: number[] = [], sources: string[] = [];
        const iconNodes = new Map<string, RenderNode>();
        let hasWorld = false;
        for (let i = 0; i < ops.length; i++) {
          const op = ops[i];
          if (spriteFrame(op) !== null) animated.push(i);
          if (!op.abs && (!hasWorld || this.glides.has(op.id))) positioned.push(op);
          hasWorld ||= !op.abs;
          if (op.source) sources.push(sourceId(op.source));
          if (op.filters) sources.push(...filterSources(op.filters, iconNodes, sourceId, assetRevision));
        }
        sources.push(...filterSources(master?.filters, iconNodes, sourceId, assetRevision));
        input = { assets, glideIdsVersion: this.glideIdsVersion, spriteRevision: this.spriteRevision(ops), texts: scene.planeTexts.get(id) ?? [],
          sources, icons: iconNodes, positioned, animated };
        this.planeInputs.set(ops, input);
      }
      const { sources, texts: mts } = input;
      for (const [key, node] of input.icons) nodes.set(key, node);
      const frames = input.animated.map(i => spriteFrame(ops[i]));
      nodes.set(`plane:${id}`, {
        local: `${this.gpuLayout!.planes.get(id)!.revision}|${this.animationRevisions.get(id) ?? 0}|${this.canvas.width}x${this.canvas.height}`
          + `|${overscanPlanes?.has(id) ? 'os' : 'sc'}:${this.positionKey(input.positioned, mts, !!overscanPlanes?.has(id))}|${input.spriteRevision}|${mts.length ? maptextRevision() : 0}|${frames}`,
        sources,
      });
    }
    const textSurfaces = maptextSurfaceNodes(nodes, textNodes);
    const { width, height } = this.presentationSize;
    for (const key of textSurfaces) {
      const node = nodes.get(key);
      if (node) node.local += `|text:${this.settings.quality.hidpiMaptext}:${width}x${height}`;
    }
    return { nodes, textSurfaces };
  }

  /** Find the sprite slots for standalone maptext on a sorted plane. */
  private maptextSlots(ops: readonly DrawOp[], planeTexts: readonly MaptextOp[] = []) {
    const before = new Map<DrawOp, MaptextOp[]>(), after = new Map<DrawOp, MaptextOp[]>();
    const tail: MaptextOp[] = [];
    const texts = planeTexts.filter(m => m.group === undefined);
    const depth = (a: MaptextOp | DrawOp, b: MaptextOp | DrawOp) => compareDepth(a, b);
    texts.sort((a, b) => depth(a, b) || (a.beforeSeq ?? 0) - (b.beforeSeq ?? 0));
    for (const text of texts) {
      const owner = text.afterSeq === undefined ? undefined : ops.find(op => this.drawSequence(op) === text.afterSeq);
      const next = owner ?? ops.find(op => {
        // Only root operations have independent layer ordering.
        if (op.group !== undefined && (!op.groupAnchor || op.parentGroup !== undefined)) return false;
        const order = depth(op, text);
        return order > 0 || order === 0 && this.drawSequence(op) >= (text.beforeSeq ?? Infinity);
      });
      if (!next) {
        tail.push(text);
      } else {
        const slots = owner ? after : before;
        const list = slots.get(next) ?? [];
        list.push(text);
        slots.set(next, list);
      }
    }
    return { before, after, tail };
  }

  /** Maptext slots inside a depth-ordered KEEP_TOGETHER/filtered group. */
  private groupMaptextSlots(anchor: DrawOp, members: readonly DrawOp[], maptexts: readonly MaptextOp[]): [number, MaptextOp[]][] {
    const depth = (a: MaptextOp | DrawOp, b: MaptextOp | DrawOp) => compareDepth(a, b, true);
    const groupMaptexts = maptexts.filter(m => m.group === anchor.group);
    groupMaptexts.sort((a, b) => depth(a, b) || (a.beforeSeq ?? 0) - (b.beforeSeq ?? 0));
    const bySlot = new Map<number, MaptextOp[]>();
    for (const m of groupMaptexts) {
      let slot = members.length;
      if (m.afterSeq !== undefined) {
        const at = members.findIndex(op => this.drawSequence(op) === m.afterSeq);
        if (at >= 0) slot = at + 1;
      } else if (m.beforeSeq !== undefined) {
        const at = members.findIndex(op => {
          if (op.group !== anchor.group && (!op.groupAnchor || op.parentGroup !== anchor.group)) return false;
          const order = depth(op, m);
          return order > 0 || (order === 0 && this.drawSequence(op) >= m.beforeSeq!);
        });
        if (at >= 0) slot = at;
      }
      const list = bySlot.get(slot);
      if (list) list.push(m);
      else bySlot.set(slot, [m]);
    }
    return [...bySlot].sort((a, b) => a[0] - b[0]);
  }

  private setFallback(reason?: CanvasFallbackReason, detail?: GPUFallback): false {
    this.gpuFallback = detail;
    if (this.canvasFallback !== reason) {
      if (reason) console.warn('GPU fallback:', reason, detail);
      this.canvasFallback = reason;
      this.devtools.setCanvasFallback(reason);
    }
    return false;
  }

  private failedGPUFrame(reason: GPUFallback): false {
    if (reason.code === 'device_lost') {
      const wasWebGPU = this.gpu?.kind === 'webgpu';
      if (wasWebGPU) this.reportWebGPU('deviceLost', this.gpu?.lossReason);
      this.disposeGpu();
      if (wasWebGPU) this.attemptedWebGPU = true;
      return this.setFallback('render_error', reason);
    }
    return this.setFallback('unsupported_scene', reason);
  }

  private indexScene() {
    const targets = new Map<string, number>(), spriteTargets = new Map<string, DrawOp>();
    const groupAnchors = new Map<number, DrawOp>(), planeOps = new Map<number, DrawOp[]>();
    const bloomPlanes = new Set<number>(), lightFields = new Set<number>();
    const localContents = new Map<string, number>();
    const filterInputs = new Set<string>();
    const checks: DrawOp[] = [];
    const collectInputs = (filters?: AppearanceFilter[]) => {
      for (const filter of filters ?? []) if (filter.render_source) filterInputs.add(filter.render_source);
    };
    for (const [id, master] of this.masters) {
      planeOps.set(id, []);
      if (master.rt) targets.set(master.rt, id);
      if (/light|光照/i.test(master.rt ?? '') || master.filters?.some(f => f.render_source?.includes('RENDER_PLANE_EMISSIVE'))) lightFields.add(id);
      collectInputs(master.filters);
      if (hasAuthoredBloom(master.filters, master.rt)) bloomPlanes.add(id);
    }
    const indices = new Map<DrawOp, number>();
    const planeTexts = new Map<number, MaptextOp[]>();
    for (let index = 0; index < this.ops.length; index++) {
      const op = this.ops[index];
      if (op.groupAnchor || op.target) indices.set(op, index);
      const list = planeOps.get(op.plane);
      if (list) list.push(op);
      else planeOps.set(op.plane, [op]);
      if (op.target) spriteTargets.set(op.target, op);
      if (op.groupAnchor && op.group !== undefined) groupAnchors.set(op.group, op);
      // Only filters, named sources and unsupported blend modes require frame-local validation.
      if (op.filters?.length || op.source || gpuBlendFallback(op.blend)) checks.push(op);
      collectInputs(op.filters);
      if (op.source && op.blend === 4) filterInputs.add(op.source);
      if (!op.target?.startsWith('*') && !(op.source && targets.has(op.source))) {
        const backdrop = lightFields.has(op.plane) && (op.layer >= 20000 || op.icon === 'icons/effects/ambient.dmi');
        const key = `plane:${op.plane}`;
        localContents.set(key, (localContents.get(key) ?? 0) | (op.screen && !backdrop ? 2 : 1));
      }
      if (hasAuthoredBloom(op.filters)) bloomPlanes.add(op.plane);
    }
    for (const m of this.maptexts) {
      const texts = planeTexts.get(m.plane);
      if (texts) texts.push(m); else planeTexts.set(m.plane, [m]);
      if (!planeOps.has(m.plane)) planeOps.set(m.plane, []);
      const key = `plane:${m.plane}`;
      localContents.set(key, (localContents.get(key) ?? 0) | 2);
    }
    for (const [name, op] of spriteTargets) localContents.set(`sprite:${name}`, op.screen ? 2 : 1);
    return { indices, planeTexts, ops: this.ops, texts: this.maptexts, masters: new Map(this.masters), targets, spriteTargets, groupAnchors, planeOps, bloomPlanes, localContents, checks, filterInputs };
  }

  private sceneIndex() {
    const cached = this.indexedScene;
    if (cached?.ops === this.ops && cached.texts === this.maptexts && cached.masters.size === this.masters.size) {
      for (const [id, master] of this.masters) {
        if (cached.masters.get(id) !== master) return this.indexedScene = this.indexScene();
      }
      return cached;
    }
    return this.indexedScene = this.indexScene();
  }

  /** Shared plane graph for the WebGL2 and WebGPU backends. */
  private physicalCameraRelay(): DrawOp | undefined {
    const q = this.settings.quality;
    if (q.resolutionScale !== 'auto-integer' || worldEffects(q) || protectPresentation(q) || q.smoothLighting ||
        this.presentationSize.width <= this.canvas.width || this.presentationSize.height <= this.canvas.height) return;
    const { targets, checks, planeOps } = this.sceneIndex();
    const activePlate = selectActiveGameColorPlate(targets, checks, this.masters);
    for (const op of checks) {
      if (!isGameColorPlate(op.source, targets) || (activePlate !== undefined && targets.get(op.source!) !== activePlate) ||
          !op.abs || op.abs[0] || op.abs[1] || op.px || op.py ||
          op.transform || op.filters?.length || op.clip || op.grid || op.target || op.colors.length ||
          op.group !== undefined || op.blend > 1 || op.alpha !== 1) continue;
      const master = this.masters.get(op.plane);
      if (master?.rt || master?.tr || master?.filters?.length || master?.c || (master?.b ?? 0) > 1) continue;
      const hud = op.source!.replace('*Game ', '*Non-Game ');
      if (planeOps.get(op.plane)?.some(peer => peer.source === hud)) return op;
    }
  }

  private sampleCameraPhase(): [number, number] {
    const [x, y] = this.cameraOffset;
    const sx = this.presentationSize.width / this.canvas.width;
    const sy = this.presentationSize.height / this.canvas.height;
    return [Math.round((x - Math.round(x)) * sx) / sx, Math.round((y - Math.round(y)) * sy) / sy];
  }

  private rememberDepartingSurfaces(next: ViewMsg) {
    if (this.view && (next.mobId !== this.view.mobId || next.cz !== this.view.cz)) this.surfaceMemory.clear();
    if (next.sightOpaque && this.gpuMode !== 'canvas' && this.canvas.dataset.renderer !== 'canvas') {
      this.surfaceMemory.clear();
      this.presentedSurfaces = undefined;
      return;
    }
    const presented = this.presentedSurfaces;
    if (!ordinaryEye(next)) {
      this.presentedSurfaces = undefined;
      return;
    }
    const view = presented?.view;
    if (!presented || !view || view.mobId !== next.mobId || view.cz !== next.cz) return;
    if (view.cx === next.cx && view.cy === next.cy && view.rx === next.rx && view.ry === next.ry &&
        view.sightShade === next.sightShade) return;
    this.surfaceMemory.scopeTo(view);
    const departed = new Map<string, Atom[]>();
    const width = (2 * view.rx + 1) * TILE, height = (2 * view.ry + 1) * TILE;
    const [ox, oy] = presented.offset;
    const guard = new Set(view.edgeGuard);
    for (const row of view.atoms) {
      const [id, x, y, rank, , app] = row;
      if (guard.has(id) || this.flicks.has(id) || row[7] !== undefined || (rank !== 0 && !app.surface)) continue;
      const px = (x - view.cx + view.rx) * TILE, py = (y - view.cy + view.ry) * TILE;
      if (px + ox < 0 || py + oy < 0 || px + ox + TILE > width || py + oy + TILE > height ||
          sightShadeBlocks(view, px, py)) continue;
      const nx = x - next.cx + next.rx, ny = y - next.cy + next.ry;
      if (nx >= 0 && nx <= 2 * next.rx && ny >= 0 && ny <= 2 * next.ry &&
          !sightShadeBlocks(next, nx * TILE, ny * TILE)) continue;
      const key = `${x}:${y}`;
      const rows = departed.get(key);
      if (rows) rows.push(row);
      else departed.set(key, [row]);
    }
    try {
      for (const rows of departed.values()) {
        const ground = rows.find(row => row[3] === 0);
        if (ground) this.surfaceMemory.save(ground[1], ground[2], freezeSurface(ground, rows, presented.lighting, op => this.iconFrame(op, presented.now, false), presented.webgpu));
      }
    } catch (err) {
      this.presentedSurfaces = undefined;
      console.warn('[dmrun] surface memory capture skipped:', err);
    }
  }

  private sightShadePlane(targets: ReadonlyMap<string, number>, checks: readonly DrawOp[], nodes: Map<string, RenderNode>, overscanPlanes?: ReadonlySet<number>, gpuFog = false) {
    const view = this.view;
    const flags = view?.sightFlags ?? 0;
    if (!this.settings.display.sightShade || !view?.sightShade || isFullXray(flags)) {
      this.shadeGeometry = undefined;
      this.shadeLights = undefined;
      return;
    }
    const useGpuFog = gpuFog && !!view.sightOpaque && this.gpuMode !== 'canvas';
    if (useGpuFog) {
      this.shadeGeometry = undefined;
      this.shadeLights = undefined;
      return;
    }
    const id = selectActiveGameColorPlate(targets, checks, this.masters);
    if (id === undefined) return;
    const node = nodes.get(`plane:${id}`);
    if (!node) return;
    if (!this.surfaceFov && this.surfaceLighting && ordinaryEye(view) && /[1-9a-f]/.test(view.sightShade)) {
      if (this.shadeLights?.view !== view) {
        const tones = sightShadeLights(view);
        this.shadeLights = { view, tones, key: tones.join('') };
      }
    } else this.shadeLights = undefined;
    const key = `${view.mobId}:${view.cz}:${view.cx}:${view.cy}:${view.rx}:${view.ry}:${this.surfaceMemory.revision}:${this.surfaceFov}:${view.sightShade}:${this.shadeLights?.key ?? ''}:${useGpuFog ? 1 : 0}`;
    if (this.shadeGeometry?.key !== key) {
      const cols = 2 * view.rx + 1, rows = 2 * view.ry + 1;
      const cells = sightShadeCells(view.sightShade, cols, rows, this.shadeLights?.tones).map(cell => ({
        ...cell, memory: this.surfaceMemory.get(view.cx - view.rx + cell.x / TILE, view.cy - view.ry + cell.y / TILE),
      }));
      // Hidden cells do not overlap. Bucket by source to batch the atlas page draws.
      cells.sort((a, b) => (a.memory?.pageIndex ?? -1) - (b.memory?.pageIndex ?? -1));
      if (useGpuFog) {
        this.shadeGeometry = { key, cells: cells.filter(cell => !!cell.memory) };
      } else {
        const remembered = new Set(cells.filter(cell => cell.memory).map(cell => (cell.y / TILE) * cols + cell.x / TILE));
        const fades = this.surfaceFov ? [] : sightShadeFades(view.sightShade, cols, rows, remembered);
        this.shadeGeometry = { key, cells: [...cells, ...fades] };
      }
    }
    const { cells } = this.shadeGeometry;
    if (!cells.length) return;
    const os = !!overscanPlanes?.has(id);
    const x = os ? OVERSCAN : Math.round(this.cameraOffset[0]), y = os ? OVERSCAN : Math.round(this.cameraOffset[1]);
    node.local += os ? `|sightShade=${key}|os` : `|sightShade=${key}/${x}/${y}`;
    return { id, cells, x, y };
  }

  private drawGPUPipeline(now: number, timing?: SlowFrameStages): boolean {
    if (this.gpuDisabled) return this.setFallback(this.gpuDisabled);
    if (this.gpu?.deviceLost) return this.failedGPUFrame({ code: 'device_lost', detail: this.gpu.kind });
    const w = this.canvas.width, h = this.canvas.height;
    const scene = this.sceneIndex();
    const { targets, spriteTargets, groupAnchors, planeOps, bloomPlanes, localContents, checks, filterInputs } = scene;
    const planes = new Map<number, GPUPlane>();
    const planeFor = (id: number): GPUPlane => {
      let plane = planes.get(id);
      if (!plane) { plane = { id, operations: [] }; planes.set(id, plane); }
      return plane;
    };

    const reduceFilters = this.settings.quality.reducePlaneFilters;
    for (const [id, ops] of planeOps) {
      const master = this.masters.get(id);
      const hasKeptFilters = reduceFilters
        ? !!master?.filters?.some(f => !isCosmeticPlaneFilter(f.type))
        : !!master?.filters?.length;
      planeFor(id).authoredBloom = !reduceFilters && bloomPlanes.has(id);
      planeFor(id).empty = ops.length === 0 && !master?.c && !hasKeptFilters
        && !scene.planeTexts.has(id);
    }
    const synthIds = new Map<string, number>();
    const iconMasks = new Map<string, number>();
    let nextSynth = -1000000;
    const synthFor = (name: string): number | undefined => {
      const planeId = targets.get(name);
      if (planeId !== undefined) return planeId;
      if (!spriteTargets.has(name)) return undefined;
      let id = synthIds.get(name);
      if (id === undefined) {
        while (planes.has(nextSynth) || this.masters.has(nextSynth)) nextSynth--;
        id = nextSynth--;
        synthIds.set(name, id);
      }
      return id;
    };
    const iconMaskFor = (iconPath: string): number | undefined => {
      let id = iconMasks.get(iconPath);
      if (id === undefined) {
        while (planes.has(nextSynth) || this.masters.has(nextSynth)) nextSynth--;
        id = nextSynth--;
        iconMasks.set(iconPath, id);
      }
      return id;
    };

    // Validate full render graph before initializing GPU or uploading resources.
    const compiled = new Map<readonly AppearanceFilter[], GPUPlaneFilter[]>();
    const sanitizedFilters = new Map<readonly AppearanceFilter[], readonly AppearanceFilter[]>();
    const clampNum = (v: unknown, min: number, max: number, fallback: number) =>
      typeof v === 'number' && Number.isFinite(v) ? Math.min(max, Math.max(min, v)) : fallback;
    const sanitizeOpFilters = (filters: readonly AppearanceFilter[]): AppearanceFilter[] => {
      const safe: AppearanceFilter[] = [];
      for (const f of filters) {
        if ((f.type === 'displace' || f.type === 'alpha' || f.type === 'layer') && f.render_source && synthFor(f.render_source) === undefined) {
          continue;
        }
        const clone: AppearanceFilter = { ...f };
        for (const k of ['x', 'y', 'size', 'offset', 'radius', 'falloff', 'repeat', 'density', 'threshold', 'factor'] as const) {
          const val = (clone as Record<string, unknown>)[k];
          if (typeof val === 'number' && !Number.isFinite(val)) delete (clone as Record<string, unknown>)[k];
        }
        if (clone.type === 'outline') {
          clone.size = Math.min(16, Math.max(0, Math.ceil(clampNum(clone.size, 1, 16, 1))));
          if (clone.size <= 0) continue;
        } else if (clone.type === 'drop_shadow') {
          clone.size = clampNum(clone.size, 0, 32, 0);
          clone.x = clampNum(clone.x, -16, 16, 1);
          clone.y = clampNum(clone.y, -16, 16, -1);
          clone.offset = clampNum(clone.offset, 0, 16, 0);
        } else if (clone.type === 'bloom') {
          clone.size = clampNum(clone.size, 0, 64, 0);
          clone.offset = clampNum(clone.offset, 0, 32, 0);
        } else if (clone.type === 'blur') {
          clone.size = clampNum(clone.size, 0, 64, 1);
        }
        const single = compileGPUFilters([clone], synthFor, path => icon(path) ? iconMaskFor(path) : null);
        if (!single.ok) {
          const key = `${clone.type}:${single.reason.detail ?? single.reason.code}`;
          if (!this.loggedUnsupportedOpFilters.has(key)) {
            this.loggedUnsupportedOpFilters.add(key);
            console.warn('Dropped unsupported op filter:', clone.type, single.reason);
          }
          continue;
        }
        safe.push(clone);
      }
      return safe;
    };
    const validate = (blend: number | undefined, filters?: readonly AppearanceFilter[], allowResilient = false) => {
      const reason = gpuBlendFallback(blend);
      if (reason || !filters?.length || compiled.has(filters)) return reason;
      if (allowResilient) {
        const safe = sanitizeOpFilters(filters);
        sanitizedFilters.set(filters, safe);
        const result = compileGPUFilters(safe, synthFor, path => icon(path) ? iconMaskFor(path) : null);
        compiled.set(filters, result.ok ? result.value : []);
        return null;
      }
      const result = compileGPUFilters(filters, synthFor, path => icon(path) ? iconMaskFor(path) : null);
      if (!result.ok) return result.reason;
      compiled.set(filters, result.value);
      return null;
    };
    for (const [id, master] of this.masters) {
      const masterFilters = reduceFilters && master.filters?.length
        ? master.filters.filter(f => !isCosmeticPlaneFilter(f.type))
        : master.filters;
      const reason = validate(master.b, masterFilters);
      if (reason) return this.failedGPUFrame({ ...reason, plane: id });
      const plane = planeFor(id);
      plane.color = master.c ? colorMatrix(master.c) ?? undefined : undefined;
      plane.filters = masterFilters?.length ? compiled.get(masterFilters) : undefined;
      plane.alpha = (master.a ?? 255) / 255;
      plane.blend = master.b ?? 0;
      plane.target = master.rt;
      plane.transform = master.tr;
    }
    for (const op of checks) {
      const reason = validate(op.blend, op.filters, true);
      if (reason) return this.failedGPUFrame({ ...reason, plane: op.plane });
      // A render_source can enter view before its producer. The draw path
      // omits that relay until its source exists, just like the Canvas path.
    }

    const sourceId = (name: string) => targets.has(name) ? `plane:${targets.get(name)}` : spriteTargets.has(name) ? `sprite:${name}` : `missing:${name}`;
    const spriteFrame = (op: DrawOp) => {
      const state = this.leafIcon(op, false)?.state;
      return state && state.f > 1 ? opFrameIndex(state, op, now, true, !op.screen && this.isAtomMoving(op.id, now)) : null;
    };
    const activeGamePlateId = selectActiveGameColorPlate(targets, checks, this.masters);
    let overscanPlanes = new Set<number>();
    const phaseX = this.phaseRelay ? this.cameraPhase[0] : 0;
    const phaseY = this.phaseRelay ? this.cameraPhase[1] : 0;
    if (this.settings.display.cameraSmoothing &&
        Math.abs(Math.round(this.cameraOffset[0]) + phaseX) <= OVERSCAN &&
        Math.abs(Math.round(this.cameraOffset[1]) + phaseY) <= OVERSCAN) {
      const nativeWorld = hasNativeWorldSurfaces(this.settings.quality);
      const textPlane = (id: number) => !!scene.planeTexts.get(id)?.some(t => !nativeWorld || t.screen);
      // Screen-anchored art (such as space/planet parallax) must remain locked
      // to viewport coordinates unless it is a uniform full-screen tile grid
      // backdrop (such as lighting_backdrop) whose margins stretch cleanly.
      const hasScreenAnchoredArt = (id: number) => (planeOps.get(id) ?? []).some(op => {
        if (!op.abs || op.source || op.target?.startsWith('*')) return false;
        const isFullGrid = !!op.grid && !op.abs[0] && !op.abs[1] && !op.px && !op.py &&
          op.grid[0] * TILE >= w - 4 && op.grid[1] * TILE >= h - 4 && !op.clip;
        return !isFullGrid;
      });
      overscanPlanes = computeOverscanPlanes(targets, planeOps, checks, this.masters, activeGamePlateId, textPlane, hasScreenAnchoredArt);
      for (const id of overscanPlanes) {
        const p = planeFor(id);
        p.width = w + 2 * OVERSCAN;
        p.height = h + 2 * OVERSCAN;
      }
    }
    const { nodes, textSurfaces } = this.renderNodes(scene, sourceId, spriteFrame, overscanPlanes);
    if (reduceFilters) {
      for (const [id, master] of this.masters) {
        if (!master.filters?.some(f => isCosmeticPlaneFilter(f.type))) continue;
        const node = nodes.get(`plane:${id}`);
        if (node) node.local += '|rf=1';
      }
    }
    const quality = this.settings.quality;
    const dataInputs = new Set<string>();
    const gameColorInputs = new Set<string>();
    const mastersWithGameRelay = new Set<number>();
    let visibleGameRelay = false;
    if (worldEffects(quality) || quality.smoothLighting || protectPresentation(quality) || quality.resolutionScale !== 'auto-integer') {
      // A full-plane relay inherits its source. Other screen objects, including
      // screen sprites using a named icon target, protect their destination.
      // A mask, distortion map or multiply input may itself contain relays.
      // Keep the entire input subtree in its original color space.
      const protectInput = (key: string, protectedNodes = dataInputs) => {
        if (protectedNodes.has(key)) return;
        protectedNodes.add(key);
        for (const dep of nodes.get(key)?.sources ?? []) protectInput(dep, protectedNodes);
      };
      for (const name of filterInputs) protectInput(sourceId(name));
      for (const [id, master] of this.masters) if (master.b === 4) protectInput(`plane:${id}`);
      const contents = planeContents(nodes, localContents);
      for (const [id, plane] of planes) {
        const key = `plane:${id}`;
        const flags = contents.get(key) ?? 0;
        // tg's emissive mask and click catcher have screen inputs inside its
        // lit game target. HUD and chat are relayed through its sibling.
        const gameColor = !!(flags & 1) && !textSurfaces.has(key) && isGameColorPlate(plane.target, targets) && !((localContents.get(key) ?? 0) & 2);
        if (gameColor) protectInput(key, gameColorInputs);
        plane.world = !textSurfaces.has(key) && (gameColor || flags === 1);
        plane.overlay = textSurfaces.has(key) || (!gameColor && !!(flags & 2));
        // Goon's ambient light is a screen object, and tg cuts emissives out
        // of its lighting plate with a screen-derived mask. Both are light
        // fields when multiplied over the game, irrespective of their inputs.
        const emissiveMask = this.masters.get(id)?.filters?.some(f =>
          f.type === 'alpha' && f.render_source?.includes('RENDER_PLANE_EMISSIVE'));
        const dedicated = plane.target === 'lighting_plane' || emissiveMask;
        plane.lighting = !!dedicated || (plane.world && plane.blend === 4 && !/mask/i.test(plane.target ?? ''));
      }
      // A mixed master may also relay ancillary world targets. When it
      // explicitly consumes a completed game plate, grade that plate once.
      for (const op of checks) {
        if (!op.source || op.blend > 1 || !op.alpha || !planes.get(op.plane)?.overlay
            || !isGameColorPlate(op.source, targets) || !planes.get(targets.get(op.source)!)?.world) continue;
        const master = planes.get(op.plane)!;
        const src = planes.get(targets.get(op.source)!)!;
        if (master.alpha === 0 || src.empty || src.alpha === 0 ||
            dataInputs.has(`plane:${op.plane}`) || gameColorInputs.has(`plane:${op.plane}`)) continue;
        mastersWithGameRelay.add(op.plane);
        if (!master.target?.startsWith('*')) {
          master.gameRelay = true;
          visibleGameRelay = true;
        }
      }
      // A new consumer can turn an unchanged plane into a raw mask input.
      // Invalidate its cached output and every consumer when its role changes.
      for (const [id, plane] of planes) {
        const key = `plane:${id}`;
        const node = nodes.get(key);
        if (node) node.local += `|post=${[plane.world, plane.overlay, plane.lighting, !!plane.overlay && bloomPlanes.size > 0, dataInputs.has(key), gameColorInputs.has(key), mastersWithGameRelay.has(id), visibleGameRelay].join()}`;
      }
    }
    const shade = this.sightShadePlane(targets, checks, nodes, overscanPlanes, true);
    const curView = this.view;
    const sightFlags = curView?.sightFlags ?? 0;
    const fogEnabled = this.settings.display.sightShade;
    const gpuFogActive = fogEnabled && !!(curView?.sightShade && curView?.sightOpaque) && !isFullXray(sightFlags);
    const fogPlateId = activeGamePlateId;
    let fogEyeX = 0, fogEyeY = 0;
    const fogMode = (sightFlags & SEE_TURFS) ? 1 : 0;
    const xrayRootOps: DrawOp[] = [];
    if (curView && fogEnabled && (gpuFogActive || (curView.sightShade && !isFullXray(sightFlags) && (sightFlags & (SEE_MOBS | SEE_OBJS | SEE_TURFS))))) {
      const eyeId = curView.eyeId ?? curView.mobId;
      const eyeGlide = eyeId === undefined ? undefined : this.glides.get(eyeId);
      const [egx, egy] = glideAt(eyeGlide, now);
      const [esx, esy] = curView.eyeStep ?? [0, 0];
      fogEyeX = curView.rx + 0.5 + (esx + egx) / TILE;
      fogEyeY = curView.ry + 0.5 + (esy + egy) / TILE;
      const xrayFogMode = gpuFogActive ? fogMode : 0;
      if (fogPlateId !== undefined && (sightFlags & (SEE_MOBS | SEE_OBJS | SEE_TURFS)) !== 0 &&
          (xrayFogMode === 0 || (sightFlags & SEE_MOBS) !== 0)) {
        const xrayIds = new Set<number>();
        for (const row of curView.atoms) {
          const [aid, ax, ay, rank, , , , loc] = row;
          if (xrayRevealsOp(rank, loc, sightFlags, xrayFogMode) &&
              sightShadeBlocks(curView, (ax - curView.cx + curView.rx) * TILE, (ay - curView.cy + curView.ry) * TILE)) {
            xrayIds.add(aid);
          }
        }
        if (xrayIds.size) {
          const entityPlanes = new Set<number>();
          const q = [fogPlateId];
          while (q.length) {
            const pid = q.shift()!;
            for (const op of planeOps.get(pid) ?? []) {
              const sid = op.source ? targets.get(op.source) : undefined;
              if (sid === undefined || op.blend > 1 || entityPlanes.has(sid)) continue;
              const pl = planes.get(sid);
              if (pl?.lighting || /mask|light|emissive|bloom|specular/i.test(pl?.target ?? '')) continue;
              entityPlanes.add(sid);
              q.push(sid);
            }
          }
          for (const op of this.ops) {
            if (op.abs || op.target?.startsWith('*') || !entityPlanes.has(op.plane) || !xrayIds.has(op.id)) continue;
            if (op.group !== undefined && (!op.groupAnchor || op.parentGroup !== undefined)) continue;
            xrayRootOps.push(op);
          }
        }
      }
    }
    if (overscanPlanes.size || (fogPlateId !== undefined && (gpuFogActive || xrayRootOps.length > 0))) {
      const cx = Math.round(this.cameraOffset[0]), cy = Math.round(this.cameraOffset[1]);
      for (const op of checks) {
        if (!op.source) continue;
        const srcId = targets.get(op.source);
        if (srcId === undefined) continue;
        const node = nodes.get(`plane:${op.plane}`);
        if (!node) continue;
        if (overscanPlanes.has(srcId) && !overscanPlanes.has(op.plane)) {
          const px = op === this.phaseRelay ? this.cameraPhase[0] : 0;
          const py = op === this.phaseRelay ? this.cameraPhase[1] : 0;
          node.local += `|pan=${cx + px},${cy + py}`;
        } else if (!overscanPlanes.has(srcId) && overscanPlanes.has(op.plane)) {
          node.local += `|unpan=${cx + phaseX},${cy + phaseY}`;
        }
        if (curView && srcId === fogPlateId && !overscanPlanes.has(op.plane)) {
          if (gpuFogActive) {
            const padKey = overscanPlanes.has(srcId) ? 'os' : `${cx},${cy}`;
            node.local += `|fog=${fogMode}:${fogEyeX.toFixed(3)},${fogEyeY.toFixed(3)}:${curView.sightShade}:${curView.sightOpaque}:${curView.sightTurfOpaque ?? ''}:${padKey}`;
          }
          if (xrayRootOps.length) {
            const xrPhase = op === this.phaseRelay ? this.cameraPhase : undefined;
            node.local += `|xray=${sightFlags}:${curView.sightShade}:${xrPhase?.join(',') ?? ''}:${this.positionKey(xrayRootOps, [], false)}`;
          }
        }
      }
    }
    if (this.phaseRelay) {
      const id = this.phaseRelay.plane, node = nodes.get(`plane:${id}`);
      const srcId = this.phaseRelay.source ? targets.get(this.phaseRelay.source) : undefined;
      if (node && (srcId === undefined || !overscanPlanes.has(srcId))) node.local += `|cameraPhase=${this.cameraPhase.join(',')}`;
      planeFor(id).displayBacking = true;
    }
    const { revisions, cycleNode } = this.gpuRevisions.update(nodes);
    if (cycleNode !== undefined) return this.failedGPUFrame({ code: 'cycle_detected', detail: cycleNode });
    if (!this.ensureGpu()) return this.setFallback(this.gpuDisabled || 'gpu_unavailable');
    for (const [id, plane] of planes) {
      plane.revision = revisions.get(`plane:${id}`);
    }

    const executeRender = (): boolean => {
      const gpu = this.gpu!;
      if (this.gpuSize !== `${w}:${h}`) {
        this.gpuGraph?.dispose(); this.gpuGraph = new GLPlaneGraph(gpu, w, h, undefined, undefined, quality); this.gpuSize = `${w}:${h}`;
      }
      const textures = this.gpuTextures!;
      textures.beginFrame(this.atlasPrefetch.burstUploads(now, this.walking(now)));
      const spriteImages = new Map<string, GPUSurface | null>();
      const synthOffsets = new Map<string, [number, number]>();
      const alphaMatrix = (alpha: number) => [1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,alpha, 0,0,0,0];

      const checkedBatches = new Set<GPUPlaneOperation>();
      const pushSpritesOp = (dest: GPUPlaneOperation[], list: GPUSprite[]) => {
        if (!list.length) return;
        const prev = dest[dest.length - 1];
        if (prev?.type === 'sprites') {
          (prev.sprites as GPUSprite[]).push(...list);
          checkedBatches.delete(prev);
        } else dest.push({ type: 'sprites', sprites: list });
      };

      const stableFrame = ++this.stableSpriteFrame;
      const appendStableWorldSprite = (dest: GPUPlaneOperation[], op: DrawOp, x: number, y: number, os: boolean): boolean => {
        if (op.abs || op.screen || op.source || op.filters?.length || op.grid ||
            op.transform || op.group !== undefined || op.clip || op.pCorners || op.colors.length ||
            !Number.isInteger(x) || !Number.isInteger(y)) return false;

        const asset = assetRevision(op.icon);
        const old = this.stableWorldSprites.get(op);
        let sprite: GPUSprite;
        if (old && old.asset === asset && old.raw === !!rawPixels.get(old.image) && textures.pin(old.sprite.image)) {
          if (old.os === os && old.frame !== stableFrame) {
            sprite = old.sprite;
            sprite.x = x;
            sprite.y = y;
            old.frame = stableFrame;
          } else if (old.frame !== stableFrame) {
            sprite = { ...old.sprite, x, y };
            this.stableWorldSprites.set(op, { asset, raw: old.raw, image: old.image, os, frame: stableFrame, sprite });
          } else {
            // Never mutate a GPUSprite already queued on another plane in this frame.
            sprite = { ...old.sprite, x, y };
          }
        } else {
          const leaf = this.leafIcon(op, true);
          if (!leaf || leaf.state.f !== 1) return false;
          const { img, meta } = leaf.icon;
          const frame = opFrameIndex(leaf.state, op, now, true, !op.screen && this.isAtomMoving(op.id, now));
          const raw = rawPixels.get(img);
          const region = textures.frame(img, raw, (frame % meta.cols) * meta.w, Math.floor(frame / meta.cols) * meta.h,
            meta.w, meta.h, op.colors, op.icon);
          if (!region) return false;
          sprite = { ...region, x, y, width: meta.w, height: meta.h, alpha: op.alpha, blend: op.blend };
          this.stableWorldSprites.set(op, { asset, raw: !!raw, image: img, os, frame: stableFrame, sprite });
        }
        let batch = dest.at(-1);
        if (batch?.type !== 'sprites') {
          batch = { type: 'sprites', sprites: [] };
          dest.push(batch);
          checkedBatches.add(batch);
        }
        if (!Number.isFinite(sprite.alpha)) checkedBatches.delete(batch);
        (batch.sprites as GPUSprite[]).push(sprite);
        return true;
      };

      const opBox = (op: Pick<DrawOp, 'id' | 'tx' | 'ty' | 'px' | 'py' | 'abs'>, os: boolean): [number, number] =>
        os ? this.worldBox(op, OVERSCAN) : this.spriteBox(op);

      const appendLeafSprites = (dest: GPUPlaneOperation[], op: DrawOp, ox: number, oy: number, os = false, allowStable = true): void => {
        let [rx, ry] = opBox(op, os);
        if (allowStable && !ox && !oy && this.stableSpriteCommands && appendStableWorldSprite(dest, op, rx, ry, os)) return;
        if (op.source && targets.has(op.source)) return; // handled by relay caller
        let region: { image: GPUSurface; uv: [number, number, number, number] }, sw: number, sh: number;
        let offX = 0, offY = 0, pivotW = 0, pivotH = 0;
        let spriteMatrix: Matrix | undefined;
        if (op.source) {
          const synthId = synthIds.get(op.source);
          if (synthId !== undefined && !planes.has(synthId)) spriteSource(op.source);
          if (synthId !== undefined && planes.has(synthId)) {
            // Resolved below in relay caller; caller emits GPU relay op.
            return;
          }
          const source = spriteSource(op.source);
          if (!source) return;
          const off = synthOffsets.get(op.source);
          offX = off?.[0] ?? 0; offY = off?.[1] ?? 0;
          sw = source.width; sh = source.height;
          const ic = icon(op.icon);
          pivotW = ic?.meta.w ?? sw; pivotH = ic?.meta.h ?? sh;
          const matrices = op.colors.map(colorMatrix).filter((m): m is Matrix => m !== null);
          region = { image: textures.tintSurface(source, matrices), uv: [0, 0, 1, 1] };
        } else {
          const leaf = this.leafIcon(op, true);
          if (!leaf) return;
          const ic = leaf.icon;
          const { w: iw, h: ih, cols } = ic.meta, frame = opFrameIndex(leaf.state, op, now, true, !op.screen && this.isAtomMoving(op.id, now));
          sw = iw; sh = ih; pivotW = iw; pivotH = ih;
          if (op.colors.length) {
            let color = this.leafColors.get(op.colors);
            if (!color) {
              const matrices = op.colors.map(colorMatrix).filter((m): m is Matrix => m !== null);
              color = { matrix: matrices.length === 1 ? matrices[0] : undefined, needsRaw: op.colors.some(Array.isArray) };
              this.leafColors.set(op.colors, color);
            }
            if (color.needsRaw) requestRawPixels(ic.img);
            spriteMatrix = color.matrix;
          }
          const frameRegion = textures.frame(ic.img, rawPixels.get(ic.img), (frame % cols) * sw, Math.floor(frame / cols) * sh, sw, sh, spriteMatrix ? NO_COLORS : op.colors, op.icon);
          if (!frameRegion) return;
          region = frameRegion;
        }

        let corners: number[] | undefined;
        if (op.pCorners && op.pOrigin) {
          const [emX, emY] = opBox({ ...op, px: op.pOrigin[0], py: op.pOrigin[1] }, os);
          const dx = emX - ox, dy = emY - oy;
          corners = new Array(12);
          for (let i = 0; i < 4; i++) {
            const cw = op.pCorners[i * 3 + 2];
            corners[i * 3] = op.pCorners[i * 3] + dx * cw;
            corners[i * 3 + 1] = op.pCorners[i * 3 + 1] + dy * cw;
            corners[i * 3 + 2] = cw;
          }
        }

        const x = rx - ox + offX, y = ry - oy + offY;
        const clip = shiftSurfaceClip(this.clipRect(op, os ? OVERSCAN : undefined), ox, oy);
        const pivot: [number, number] | undefined = offX !== 0 || offY !== 0 ? [rx - ox + pivotW / 2, ry - oy + pivotH / 2] : undefined;
        const previous = dest[dest.length - 1];
        let batch = previous;
        if (batch?.type !== 'sprites') {
          batch = { type: 'sprites', sprites: [] };
          dest.push(batch);
          checkedBatches.add(batch);
        }
        const out = batch.sprites as GPUSprite[];
        let cols = op.grid?.[0] ?? 1, rows = op.grid?.[1] ?? 1;
        let outX = x, outY = y, outW = sw, outH = sh, outPivot = pivot;
        if (os && op.abs && !op.target?.startsWith('*') && !op.clip && !corners) {
          if (op.grid && !op.abs[0] && !op.abs[1] && !op.px && !op.py && cols * TILE >= w - 4 && rows * TILE >= h - 4) {
            outX = -ox; outY = -oy; cols += 2 * OVERSCAN_TILES; rows += 2 * OVERSCAN_TILES;
          } else if (!op.grid && !op.transform && !op.abs[0] && !op.abs[1] && !op.px && !op.py && sw >= w - 4 && sh >= h - 4) {
            outX = -ox; outY = -oy; outW = w + 2 * OVERSCAN; outH = h + 2 * OVERSCAN;
          } else if (!op.grid && op.transform && !op.source && offX === 0 && offY === 0) {
            const [sx0, sy0] = this.spriteBox(op);
            const b = this.transformedBoundsYUp(op.transform, sx0, sy0, sw, sh, 0);
            if (b[0] <= 2 && b[1] <= 2 && b[0] + b[2] >= w - 2 && b[1] + b[3] >= h - 2) {
              const kx = (b[2] + 2 * OVERSCAN + 8) / b[2], ky = (b[3] + 2 * OVERSCAN + 8) / b[3];
              outW = sw * kx; outH = sh * ky;
              outX = x - (outW - sw) / 2; outY = y - (outH - sh) / 2;
              outPivot = undefined;
            }
          }
        }
        // indexScene checks authored blends. A grid shares all attributes except
        // position, whose endpoints bound every generated vertex origin.
        if (!Number.isFinite(outX) || !Number.isFinite(outY) || !Number.isFinite(outW) || !Number.isFinite(outH)
            || !Number.isFinite(op.alpha) || !finiteVector(op.transform) || !finiteVector(spriteMatrix)
            || !finiteVector(clip) || !finiteVector(outPivot) || !finiteVector(corners) || !finiteVector(region.uv)
            || (op.grid && (!Number.isFinite(outX + cols * TILE) || !Number.isFinite(outY + rows * TILE)))) {
          checkedBatches.delete(batch);
        }
        for (let row = 0; row < rows; row++) for (let col = 0; col < cols; col++) {
          out.push({
            image: region.image,
            uv: region.uv,
            x: outX + col * TILE,
            y: outY + row * TILE,
            width: outW,
            height: outH,
            alpha: op.alpha,
            blend: op.blend,
            transform: op.transform,
            pivot: outPivot,
            corners: col === 0 && row === 0 ? corners : undefined,
            matrix: spriteMatrix,
            clip,
          });
        }
      };

      const makeMaptextSprite = (m: MaptextOp, ox: number, oy: number, applyTransform: boolean, os = false): GPUSprite | null => {
        const colors = applyTransform ? (m.colors ?? []) : [];
        const singleMatrix = colors.length === 1 ? colorMatrix(colors[0]) ?? undefined : undefined;
        const r = this.maptextLayer.raster({
          html: m.html,
          w: m.w,
          h: m.h,
          colors: !singleMatrix && colors.length > 1 ? colors : undefined,
        });
        if (!r) return null;
        const region = textures.maptext(r.canvas, r.pixelated);
        const [bx, by] = opBox(m as unknown as DrawOp, os);
        const [x, y] = maptextRasterPosition(bx - ox, by - oy, m, r);
        let pivot: [number, number] | undefined;
        if (applyTransform && m.transform) {
          const meta = m.icon ? icon(m.icon) : null;
          const iw = meta?.meta.w ?? m.w, ih = meta?.meta.h ?? m.h;
          pivot = [bx - ox + iw / 2, by - oy + ih / 2];
        }
        return {
          image: region.image,
          uv: region.uv,
          x,
          y,
          width: r.width,
          height: r.height,
          alpha: m.alpha,
          blend: 0,
          transform: applyTransform ? m.transform : undefined,
          pivot,
          corners: undefined,
          matrix: singleMatrix,
          clip: undefined,
        };
      };

      const safeFiltersFor = (filters?: readonly AppearanceFilter[]) =>
        filters ? (sanitizedFilters.get(filters) ?? filters) : undefined;
      const measureOpBounds = (op: DrawOp, os = false): [number, number, number, number] | null => {
        if (op.groupAnchor && op.group !== undefined) {
          const idx = scene.indices.get(op) ?? -1;
          const run = idx >= 0 ? this.groupRun(this.ops, idx, groupAnchors) : { members: [] };
          return measureGroupBounds(op, run.members, os);
        }
        if (op.source && targets.has(op.source)) {
          const sid = targets.get(op.source)!;
          return overscanPlanes.has(sid) ? [0, 0, w + 2 * OVERSCAN, h + 2 * OVERSCAN] : [0, 0, w, h];
        }
        const [rx, ry] = opBox(op, os);
        let sw = TILE, sh = TILE, offX = 0, offY = 0;
        if (op.source) {
          const synthId = synthIds.get(op.source);
          if (synthId !== undefined && planes.has(synthId)) {
            const sp = planes.get(synthId)!;
            sw = sp.width ?? TILE; sh = sp.height ?? TILE;
            const off = synthOffsets.get(op.source);
            offX = off?.[0] ?? 0; offY = off?.[1] ?? 0;
          } else {
            const s = spriteSource(op.source);
            if (!s) return null;
            sw = s.width; sh = s.height;
            const off = synthOffsets.get(op.source);
            offX = off?.[0] ?? 0; offY = off?.[1] ?? 0;
          }
        } else {
          const ic = icon(op.icon), state = ic && (ic.meta.states[op.state] ?? ic.meta.states['']);
          if (!ic || !state) return null;
          sw = ic.meta.w; sh = ic.meta.h;
        }
        if (op.pCorners && op.pOrigin) {
          const [emX, emY] = opBox({ ...op, px: op.pOrigin[0], py: op.pOrigin[1] }, os);
          let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
          for (let i = 0; i < 4; i++) {
            const cw = op.pCorners[i * 3 + 2];
            const px = op.pCorners[i * 3] / cw + emX, py = op.pCorners[i * 3 + 1] / cw + emY;
            if (px < minX) minX = px; if (px > maxX) maxX = px;
            if (py < minY) minY = py; if (py > maxY) maxY = py;
          }
          const pad = this.filterPadding(safeFiltersFor(op.filters) ?? []);
          const x0 = Math.floor(minX - pad), y0 = Math.floor(minY - pad);
          return [x0, y0, Math.max(1, Math.ceil(maxX + pad) - x0), Math.max(1, Math.ceil(maxY + pad) - y0)];
        }
        const ew = sw + ((op.grid?.[0] ?? 1) - 1) * TILE, eh = sh + ((op.grid?.[1] ?? 1) - 1) * TILE;
        const pad = this.filterPadding(safeFiltersFor(op.filters) ?? []);
        const ic = icon(op.icon);
        const pivotW = ic?.meta.w ?? sw, pivotH = ic?.meta.h ?? sh;
        const pivot = offX !== 0 || offY !== 0 ? [rx + pivotW / 2, ry + pivotH / 2] as const : undefined;
        return this.transformedBoundsYUp(op.transform, rx + offX, ry + offY, ew, eh, pad, pivot?.[0], pivot?.[1]);
      };

      const measureGroupBounds = (anchor: DrawOp, members: readonly DrawOp[], os = false, excludeSource?: string): [number, number, number, number] | null => {
        let left = Infinity, bottom = Infinity, right = -Infinity, top = -Infinity;
        const expand = (b: [number, number, number, number] | null) => {
          if (!b) return;
          left = Math.min(left, b[0]); bottom = Math.min(bottom, b[1]);
          right = Math.max(right, b[0] + b[2]); top = Math.max(top, b[1] + b[3]);
        };
        for (const m of this.maptexts) {
          if (m.group !== anchor.group) continue;
          const r = this.maptextLayer.raster({ html: m.html, w: m.w, h: m.h });
          if (!r) continue;
          const [bx, by] = opBox(m as unknown as DrawOp, os);
          const [x, y] = maptextRasterPosition(bx, by, m, r);
          let pivot: [number, number] | undefined;
          if (m.transform) {
            const meta = m.icon ? icon(m.icon) : null;
            pivot = [bx + (meta?.meta.w ?? m.w) / 2, by + (meta?.meta.h ?? m.h) / 2];
          }
          expand(this.transformedBoundsYUp(m.transform, x, y, r.width, r.height, 0, pivot?.[0], pivot?.[1]));
        }
        for (let i = 0; i < members.length;) {
          const op = members[i];
          if (op.groupAnchor && op.group !== undefined) {
            const run = this.groupRun(members, i, groupAnchors);
            if (!op.target?.startsWith('*') && !(excludeSource && op.source === excludeSource)) {
              expand(measureGroupBounds(op, run.members, os, excludeSource));
            }
            i = run.end;
            continue;
          }
          i++;
          if (op.target?.startsWith('*') || (excludeSource && op.source === excludeSource)) continue;
          expand(measureOpBounds(op, os));
        }
        if (!Number.isFinite(left)) return null;
        const cw = Math.max(1, Math.ceil(right - left)), ch = Math.max(1, Math.ceil(top - bottom));
        let originX = left + cw / 2, originY = bottom + ch / 2;
        const meta = icon(anchor.icon);
        if (meta) {
          const [ax, ay] = opBox(anchor, os);
          originX = ax + meta.meta.w / 2;
          originY = ay + meta.meta.h / 2;
        }
        const pad = this.filterPadding(safeFiltersFor(anchor.filters) ?? []);
        return this.transformedBoundsYUp(anchor.transform, left, bottom, cw, ch, pad, originX, originY);
      };

      const buildRelayOrLeafOps = (op: DrawOp, ox: number, oy: number, out: GPUPlaneOperation[], os = false, allowStable = true) => {
        if (op.filters?.length) {
          const [rx, ry] = opBox(op, os);
          let sw = TILE, sh = TILE, offX = 0, offY = 0;
          if (op.source && targets.has(op.source)) {
            const sid = targets.get(op.source)!;
            sw = overscanPlanes.has(sid) ? w + 2 * OVERSCAN : w;
            sh = overscanPlanes.has(sid) ? h + 2 * OVERSCAN : h;
          } else if (op.source) {
            const synthId = synthIds.get(op.source);
            if (synthId !== undefined && !planes.has(synthId)) spriteSource(op.source);
            if (synthId !== undefined && planes.has(synthId)) {
              const sp = planes.get(synthId)!;
              sw = sp.width ?? TILE; sh = sp.height ?? TILE;
              const off = synthOffsets.get(op.source);
              offX = off?.[0] ?? 0; offY = off?.[1] ?? 0;
            } else {
              const s = spriteSource(op.source);
              if (!s) return;
              sw = s.width; sh = s.height;
              const off = synthOffsets.get(op.source);
              offX = off?.[0] ?? 0; offY = off?.[1] ?? 0;
            }
          } else {
            const ic = icon(op.icon), state = ic && (ic.meta.states[op.state] ?? ic.meta.states['']);
            if (!ic || !state) return;
            sw = ic.meta.w; sh = ic.meta.h;
          }
          const ew = sw + ((op.grid?.[0] ?? 1) - 1) * TILE, eh = sh + ((op.grid?.[1] ?? 1) - 1) * TILE;
          const ic = icon(op.icon);
          const pivotW = ic?.meta.w ?? sw, pivotH = ic?.meta.h ?? sh;
          const pivotWorld: [number, number] | undefined = offX !== 0 || offY !== 0 ? [rx + pivotW / 2, ry + pivotH / 2] : undefined;
          const pad = this.filterPadding(safeFiltersFor(op.filters) ?? []);
          const b = op.pCorners ? measureOpBounds(op, os) : this.transformedBoundsYUp(op.transform, rx + offX, ry + offY, ew, eh, pad, pivotWorld?.[0], pivotWorld?.[1]);
          if (!b) return;
          const [fx, fy, fw, fh] = b;
          const gpuFilters = compiled.get(op.filters);
          const innerOps: GPUPlaneOperation[] = [];
          if (op.source && (targets.has(op.source) || (synthIds.has(op.source) && planes.has(synthIds.get(op.source)!)))) {
            const srcId = targets.get(op.source) ?? synthIds.get(op.source)!;
            const colors = op.colors.map(colorMatrix).filter((m): m is Matrix => m !== null);
            const unpanX = !overscanPlanes.has(srcId) && os ? OVERSCAN - Math.round(this.cameraOffset[0]) - phaseX : 0;
            const unpanY = !overscanPlanes.has(srcId) && os ? OVERSCAN - Math.round(this.cameraOffset[1]) - phaseY : 0;
            innerOps.push({
              type: 'relay',
              source: srcId,
              blend: 0,
              colors,
              alpha: op.alpha,
              x: rx - fx + offX + unpanX,
              y: ry - fy + offY + unpanY,
              transform: op.transform,
              pivot: pivotWorld ? [pivotWorld[0] - fx, pivotWorld[1] - fy] : [rx - fx + ew / 2, ry - fy + eh / 2],
              grid: op.grid,
              clip: shiftSurfaceClip(this.clipRect(op, os ? OVERSCAN : undefined), fx, fy),
            });
          } else {
            appendLeafSprites(innerOps, op, fx, fy, os, allowStable);
          }
          out.push({
            type: 'group',
            x: fx - ox,
            y: fy - oy,
            width: fw,
            height: fh,
            operations: innerOps,
            filters: gpuFilters,
            clip: shiftSurfaceClip(this.clipRect(op, os ? OVERSCAN : undefined), ox, oy),
            alpha: 1,
            blend: op.blend,
          });
          return;
        }
        if (op.source) {
          let srcId = targets.get(op.source);
          if (srcId === undefined && spriteTargets.has(op.source)) {
            spriteSource(op.source);
            srcId = synthIds.get(op.source);
          }
          if (srcId !== undefined && planes.has(srcId)) {
            const [rx, ry] = opBox(op, os);
            const off = targets.has(op.source) ? undefined : synthOffsets.get(op.source);
            const offX = off?.[0] ?? 0, offY = off?.[1] ?? 0;
            const ic = icon(op.icon);
            const srcPlane = planes.get(srcId)!;
            const srcOs = overscanPlanes.has(srcId);
            const centerW = ic?.meta.w ?? srcPlane.width ?? w, centerH = ic?.meta.h ?? srcPlane.height ?? h;
            const enhance = (worldEffects(quality) || protectPresentation(quality)) && !!planeFor(op.plane).overlay
              && !!srcPlane.world && !srcPlane.empty && srcPlane.alpha !== 0 && op.alpha !== 0
              && ((!visibleGameRelay && !mastersWithGameRelay.has(op.plane)) || isGameColorPlate(op.source, targets))
              && op.blend <= 1 && !dataInputs.has(`plane:${op.plane}`) && !gameColorInputs.has(`plane:${op.plane}`);
            const light = enhance && (quality.gi2d || quality.reliefSpecular || quality.volumetric)
              ? planeOps.get(srcId)?.find(input => input.blend === 4 && input.source && planes.get(targets.get(input.source)!)?.lighting)
              : undefined;
            const phase = op === this.phaseRelay ? this.cameraPhase : undefined;
            let relayX = rx - ox + offX, relayY = ry - oy + offY;
            let relayW: number | undefined, relayH: number | undefined;
            let uv: [number, number, number, number] | undefined;
            if (srcOs && os) {
              relayX = -ox; relayY = -oy;
              relayW = w + 2 * OVERSCAN; relayH = h + 2 * OVERSCAN;
            } else if (srcOs && !os) {
              const panX = Math.round(this.cameraOffset[0]) + (phase?.[0] ?? 0);
              const panY = Math.round(this.cameraOffset[1]) + (phase?.[1] ?? 0);
              const osW = w + 2 * OVERSCAN, osH = h + 2 * OVERSCAN;
              relayX = -ox; relayY = -oy;
              relayW = w; relayH = h;
              uv = [(OVERSCAN - panX) / osW, (OVERSCAN - panY) / osH, (OVERSCAN - panX + w) / osW, (OVERSCAN - panY + h) / osH];
            } else if (!srcOs && os) {
              const panX = Math.round(this.cameraOffset[0]) + phaseX;
              const panY = Math.round(this.cameraOffset[1]) + phaseY;
              relayX = (op.abs ? op.abs[0] + op.px : 0) + OVERSCAN - panX - ox + offX;
              relayY = (op.abs ? op.abs[1] + op.py : 0) + OVERSCAN - panY - oy + offY;
              relayW = srcPlane.width ?? w;
              relayH = srcPlane.height ?? h;
            } else if (phase) {
              const u = -phase[0] / w, v = -phase[1] / h;
              uv = [u, v, 1 + u, 1 + v];
            }
            let fog: GPUFogSpec | undefined;
            if (gpuFogActive && curView && srcId === fogPlateId && !os && this.fogGridSurface) {
              fog = {
                grid: this.fogGridSurface,
                eyeX: fogEyeX,
                eyeY: fogEyeY,
                padPx: srcOs ? OVERSCAN : Math.round(this.cameraOffset[0]),
                padY: srcOs ? OVERSCAN : Math.round(this.cameraOffset[1]),
                cols: 2 * curView.rx + 1,
                rows: 2 * curView.ry + 1,
                mode: fogMode,
              };
            }
            out.push({
              type: 'relay',
              source: srcId,
              uv,
              width: relayW,
              height: relayH,
              fog,
              enhance,
              lightSource: light?.source ? targets.get(light.source) : undefined,
              smoothLight: quality.smoothLighting && op.blend === 4 && !dataInputs.has(`plane:${op.plane}`)
                && (srcPlane.lighting || (srcPlane.world && /lighting/i.test(op.source) && !/mask/i.test(op.source))),
              blend: op.blend,
              colors: op.colors.map(colorMatrix).filter((matrix): matrix is Matrix => matrix !== null),
              alpha: op.alpha,
              x: relayX,
              y: relayY,
              transform: op.transform,
              pivot: [relayX + (relayW ?? centerW) / 2, relayY + (relayH ?? centerH) / 2],
              grid: op.grid,
              clip: shiftSurfaceClip(this.clipRect(op, os ? OVERSCAN : undefined), ox, oy),
            });
            return;
          }
        }
        appendLeafSprites(out, op, ox, oy, os, allowStable);
      };

      const buildGroupOperation = (anchor: DrawOp, members: readonly DrawOp[], ox: number, oy: number, os = false, excludeSource?: string, allowStable = true): GPUPlaneOperation | null => {
        // Compute tight unpadded content bounds first.
        let left = Infinity, bottom = Infinity, right = -Infinity, top = -Infinity;
        const expand = (b: [number, number, number, number] | null) => {
          if (!b) return;
          left = Math.min(left, b[0]); bottom = Math.min(bottom, b[1]);
          right = Math.max(right, b[0] + b[2]); top = Math.max(top, b[1] + b[3]);
        };
        for (const m of this.maptexts) {
          if (m.group !== anchor.group) continue;
          const r = this.maptextLayer.raster({ html: m.html, w: m.w, h: m.h });
          if (!r) continue;
          const [bx, by] = opBox(m as unknown as DrawOp, os);
          const [x, y] = maptextRasterPosition(bx, by, m, r);
          let pivot: [number, number] | undefined;
          if (m.transform) {
            const meta = m.icon ? icon(m.icon) : null;
            pivot = [bx + (meta?.meta.w ?? m.w) / 2, by + (meta?.meta.h ?? m.h) / 2];
          }
          expand(this.transformedBoundsYUp(m.transform, x, y, r.width, r.height, 0, pivot?.[0], pivot?.[1]));
        }
        for (let i = 0; i < members.length;) {
          const op = members[i];
          if (op.groupAnchor && op.group !== undefined) {
            const run = this.groupRun(members, i, groupAnchors);
            if (!op.target?.startsWith('*')) expand(measureGroupBounds(op, run.members, os));
            i = run.end;
            continue;
          }
          i++;
          if (op.target?.startsWith('*')) continue;
          expand(measureOpBounds(op, os));
        }
        if (!Number.isFinite(left)) return null;
        const cx = Math.floor(left), cy = Math.floor(bottom);
        const cw = Math.max(1, Math.ceil(right) - cx), ch = Math.max(1, Math.ceil(top) - cy);

        // Build inner content operations relative to [cx, cy].
        const innerOps: GPUPlaneOperation[] = [];
        const pending = this.groupMaptextSlots(anchor, members, this.maptexts);
        const emitMaptexts = (list: readonly MaptextOp[]) => {
          const sprites: GPUSprite[] = [];
          for (const m of list) {
            const sp = makeMaptextSprite(m, cx, cy, true, os);
            if (sp) sprites.push(sp);
          }
          pushSpritesOp(innerOps, sprites);
        };
        const emitUpTo = (index: number) => {
          while (pending.length && pending[0][0] <= index) emitMaptexts(pending.shift()![1]);
        };
        for (let i = 0; i < members.length;) {
          emitUpTo(i);
          const op = members[i];
          if (op.groupAnchor && op.group !== undefined) {
            const run = this.groupRun(members, i, groupAnchors);
            if (!op.target?.startsWith('*') && !(excludeSource && op.source === excludeSource)) {
              const nested = buildGroupOperation(op, run.members, cx, cy, os, excludeSource, allowStable);
              if (nested) innerOps.push(nested);
            }
            i = run.end;
            continue;
          }
          i++;
          if (op.target?.startsWith('*') || (excludeSource && op.source === excludeSource)) continue;
          buildRelayOrLeafOps(op, cx, cy, innerOps, os, allowStable);
        }
        emitUpTo(members.length);

        const contentFilters: GPUPlaneFilter[] = anchor.colors
          .map(colorMatrix)
          .filter((m): m is Matrix => m !== null)
          .map((matrix) => ({ type: 'color', matrix }));
        if (anchor.alpha < 1) contentFilters.push({ type: 'color', matrix: alphaMatrix(anchor.alpha) });

        const anchorFilters = (anchor.filters && compiled.get(anchor.filters)) ?? [];
        const pad = this.filterPadding(safeFiltersFor(anchor.filters) ?? []);
        let originX = cx + cw / 2, originY = cy + ch / 2;
        const meta = icon(anchor.icon);
        if (meta) {
          const [ax, ay] = opBox(anchor, os);
          originX = ax + meta.meta.w / 2;
          originY = ay + meta.meta.h / 2;
        }
        const [fx, fy, fw, fh] = this.transformedBoundsYUp(anchor.transform, cx, cy, cw, ch, pad, originX, originY);

        // A filtered icon can keep its local pixels as it glides across a
        // plane. Apply its filters inside the padded surface in one draw,
        // then position the cached result at the current frame's origin.
        const leaf = members.length === 1 ? members[0] : undefined;
        const batch = innerOps.length === 1 ? innerOps[0] : undefined;
        const sprite = batch?.type === 'sprites' && batch.sprites.length === 1 ? batch.sprites[0] : undefined;
        if (anchorFilters.length && !anchor.transform && !contentFilters.length &&
            leaf && sprite && !leaf.groupAnchor && !leaf.target && !leaf.source && !leaf.clip &&
            !leaf.filters?.length && !sprite.corners && !sprite.pivot && !sprite.clip &&
            !this.maptexts.some(text => text.group === anchor.group) &&
            anchorFilters.every(filter => !('source' in filter) && !('icon' in filter))) {
          const x = sprite.x + cx - fx, y = sprite.y + cy - fy;
          const frame = this.leafIcon(leaf, false);
          const key = cacheKey([leaf.icon, assetRevision(leaf.icon),
            frame && opFrameIndex(frame.state, leaf, now, true, !leaf.screen && this.isAtomMoving(leaf.id, now)), fw, fh, x, y, sprite.width, sprite.height,
            sprite.alpha, sprite.blend, sprite.transform, leaf.colors, anchorFilters]);
          return {
            type: 'group', x: fx - ox, y: fy - oy, width: fw, height: fh,
            operations: [{ type: 'sprites', sprites: [{ ...sprite, x, y }] }],
            filters: anchorFilters, cacheKey: key,
            clip: shiftSurfaceClip(this.clipRect(anchor, os ? OVERSCAN : undefined), ox, oy),
            alpha: 1, blend: anchor.blend,
          };
        }

        if (!anchorFilters.length) {
          return {
            type: 'group',
            x: cx - ox,
            y: cy - oy,
            width: cw,
            height: ch,
            operations: innerOps,
            filters: contentFilters,
            clip: shiftSurfaceClip(this.clipRect(anchor, os ? OVERSCAN : undefined), ox, oy),
            alpha: 1,
            blend: anchor.blend,
            transform: anchor.transform,
            pivot: anchor.transform ? [originX - ox, originY - oy] : undefined,
          };
        }
        // Transform occurs after color/alpha and before padded anchor.filters (matching BYOND/Canvas).
        const transformedInner: GPUPlaneOperation = {
          type: 'group',
          x: cx - fx,
          y: cy - fy,
          width: cw,
          height: ch,
          operations: innerOps,
          filters: contentFilters,
          alpha: 1,
          blend: 0,
          transform: anchor.transform,
          pivot: anchor.transform ? [originX - fx, originY - fy] : undefined,
        };
        return {
          type: 'group',
          x: fx - ox,
          y: fy - oy,
          width: fw,
          height: fh,
          operations: [transformedInner],
          filters: anchorFilters,
          clip: shiftSurfaceClip(this.clipRect(anchor, os ? OVERSCAN : undefined), ox, oy),
          alpha: 1,
          blend: anchor.blend,
        };
      };

      const spriteSource = (name: string): GPUSurface | null => {
        if (spriteImages.has(name)) return spriteImages.get(name)!;
        const op = spriteTargets.get(name);
        if (!op) return null;
        const synthId = synthIds.get(name);
        if (synthId !== undefined || op.groupAnchor || op.filters?.length || op.source) {
          const ensuredId = synthId ?? synthFor(name)!;
          if (!planes.has(ensuredId)) {
            if (op.groupAnchor && op.group !== undefined) {
              const index = scene.indices.get(op) ?? -1;
              const run = index >= 0 ? this.groupRun(this.ops, index, groupAnchors) : { members: [] };
              const b = measureGroupBounds(op, run.members, false, op.target);
              if (!b) { spriteImages.set(name, null); return null; }
              const [gx, gy, gw, gh] = b;
              const [ax, ay] = this.spriteBox(op);
              synthOffsets.set(name, [gx - ax, gy - ay]);
              const built = buildGroupOperation(op, run.members, gx, gy, false, op.target);
              const ops: GPUPlaneOperation[] = built ? [built.type === 'group' ? { ...built, blend: 0 } : built] : [];
              planes.set(ensuredId, {
                id: ensuredId,
                width: gw,
                height: gh,
                target: `*${name}`,
                operations: ops,
                revision: revisions.get(`sprite:${name}`),
              });
            } else {
              const b = measureOpBounds({ ...op, filters: op.filters, target: undefined });
              const [rx, ry] = this.spriteBox(op);
              const gx = b ? b[0] : rx, gy = b ? b[1] : ry;
              const gw = b ? b[2] : TILE, gh = b ? b[3] : TILE;
              synthOffsets.set(name, [gx - rx, gy - ry]);
              const synthOps: GPUPlaneOperation[] = [];
              buildRelayOrLeafOps({ ...op, filters: undefined, blend: 0, target: undefined }, gx, gy, synthOps);
              const filters = op.filters && compiled.get(op.filters);
              planes.set(ensuredId, {
                id: ensuredId,
                width: gw,
                height: gh,
                target: `*${name}`,
                operations: synthOps,
                filters,
                revision: revisions.get(`sprite:${name}`),
              });
            }
          }
          return null;
        }
        const ic = icon(op.icon), state = ic && (ic.meta.states[op.state] ?? ic.meta.states['']);
        if (!ic || !state) { spriteImages.set(name, null); return null; }
        if (op.colors.some(Array.isArray)) requestRawPixels(ic.img);
        const { w: sw, h: sh, cols } = ic.meta, frame = opFrameIndex(state, op, now, true, !op.screen && this.isAtomMoving(op.id, now));
        const region = textures.frame(ic.img, rawPixels.get(ic.img), (frame % cols) * sw, Math.floor(frame / cols) * sh, sw, sh, op.colors, op.icon);
        if (!region) return null;
        const result = textures.slate(region, sw, sh, op.alpha, op.transform);
        spriteImages.set(name, result); return result;
      };

      gpu.beginFrame?.(this.devtools?.isTelemetryOpen);
      if (gpuFogActive && curView) {
        const cols = 2 * curView.rx + 1, rows = 2 * curView.ry + 1;
        const nextFogKey = `${cols}x${rows}:${curView.sightShade}:${curView.sightOpaque}:${curView.sightTurfOpaque ?? ''}`;
        if (!this.fogGridSurface || this.fogGridSurface.width !== cols || this.fogGridSurface.height !== rows) {
          if (this.fogGridSurface) gpu.destroy(this.fogGridSurface);
          this.fogGridSurface = gpu.create(cols, rows);
          this.fogGridKey = '';
        }
        if (this.fogGridKey !== nextFogKey) {
          const gridPixels = buildFogGrid(curView);
          if (gridPixels) {
            gpu.upload(this.fogGridSurface, gridPixels);
            this.fogGridKey = nextFogKey;
          }
        }
      }
      try {
        // Upload filter inputs before ordinary sprites. While a cold mask is
        // deferred, draw its plane without that filter instead of blanking it.
        const deferredMasks = new Set<number>();
        for (const [iconPath, maskId] of iconMasks) {
          const ic = icon(iconPath);
          const sw = ic?.meta.w ?? TILE, sh = ic?.meta.h ?? TILE;
          const ops: GPUPlaneOperation[] = [];
          const st = ic && (ic.meta.states[''] ?? Object.values(ic.meta.states)[0]);
          if (ic && st) {
            const cols = ic.meta.cols || 1;
            const sx = (st.o % cols) * sw, sy = Math.floor(st.o / cols) * sh;
            const region = textures.frame(ic.img, rawPixels.get(ic.img), sx, sy, sw, sh, [], iconPath);
            if (region) ops.push({ type: 'sprites', sprites: [{ ...region, x: 0, y: 0, width: sw, height: sh, alpha: 1, blend: 0 }] });
            else deferredMasks.add(maskId);
          }
          planes.set(maskId, {
            id: maskId, width: sw, height: sh, operations: ops, target: '*' + iconPath,
            revision: revisions.get(`icon:${iconPath}`),
          });
        }
        for (const filters of compiled.values()) {
          for (let i = filters.length - 1; i >= 0; i--) {
            const filter = filters[i];
            if (filter.type === 'displace' && filter.icon && icons.get(filter.icon)) {
              if (!textures.filterIcon(filter.icon)) filters.splice(i, 1);
            } else if ('source' in filter && filter.source !== undefined && deferredMasks.has(filter.source)) {
              filters.splice(i, 1);
            }
          }
        }
        for (const name of synthIds.keys()) spriteSource(name);
        for (const [id, ops] of planeOps) {
          const plane = planeFor(id);
          const os = overscanPlanes.has(id);
          if (this.gpuGraph!.hasCached(id, plane.revision) &&
              !(protectPresentation(quality) && plane.overlay && !plane.target?.startsWith('*'))) continue;
          const outOps = plane.operations as GPUPlaneOperation[];
          const { before, after, tail } = this.maptextSlots(ops, scene.planeTexts.get(id));
          const emitMts = (list: readonly MaptextOp[] | undefined) => {
            if (!list?.length) return;
            const sprites: GPUSprite[] = [];
            for (const m of list) {
              const sp = makeMaptextSprite(m, 0, 0, true, os);
              if (sp) sprites.push(sp);
            }
            pushSpritesOp(outOps, sprites);
          };

          for (let opIndex = 0; opIndex < ops.length;) {
            const op = ops[opIndex];
            emitMts(before.get(op));
            if (op.groupAnchor && op.group !== undefined) {
              const run = this.groupRun(ops, opIndex, groupAnchors);
              if (!op.target?.startsWith('*')) {
                const groupOp = buildGroupOperation(op, run.members, 0, 0, os);
                if (groupOp) outOps.push(groupOp);
              }
              opIndex = run.end;
              continue;
            }
            opIndex++;
            if (op.target?.startsWith('*')) {
              emitMts(after.get(op));
              continue;
            }
            buildRelayOrLeafOps(op, 0, 0, outOps, os);
            if (xrayRootOps.length && !os && op.source && targets.get(op.source) === fogPlateId) {
              const xrPhase = op === this.phaseRelay ? this.cameraPhase : undefined;
              const xrOx = -(xrPhase?.[0] ?? 0), xrOy = -(xrPhase?.[1] ?? 0);
              for (const xr of xrayRootOps) {
                if (xr.groupAnchor && xr.group !== undefined) {
                  const idx = scene.indices.get(xr) ?? -1;
                  const run = idx >= 0 ? this.groupRun(this.ops, idx, groupAnchors) : { members: [] };
                  const groupOp = buildGroupOperation(xr, run.members, xrOx, xrOy, false, undefined, false);
                  if (groupOp) outOps.push(groupOp);
                } else {
                  buildRelayOrLeafOps(xr, xrOx, xrOy, outOps, false, false);
                }
              }
            }
            emitMts(after.get(op));
          }
          emitMts(tail);
          if (shade?.id === id) {
            const atlas = sightShadeAtlas();
            const { image } = textures.maptext(atlas, true);
            pushSpritesOp(outOps, shade.cells.map(({ x, y, sx, sy, memory }) => {
              const sprite = { x: x + shade.x, y: y + shade.y, width: TILE, height: TILE, alpha: 1, blend: 0 };
              if (memory) return { ...sprite, ...textures.surfaceTile(memory.page, memory.slot, SURFACE_PAGE_TILES, memory) };
              const uv: [number, number, number, number] =
                [sx / atlas.width, 1 - (sy + TILE) / atlas.height, (sx + TILE) / atlas.width, 1 - sy / atlas.height];
              return { ...sprite, image, uv };
            }));
          }
        }

        for (const [id, plane] of planes) plane.hiDpi = quality.hidpiMaptext && textSurfaces.has(`plane:${id}`);
        for (const [name, id] of synthIds) {
          const plane = planes.get(id);
          if (plane) plane.hiDpi = quality.hidpiMaptext && textSurfaces.has(`sprite:${name}`);
        }
        if (gpu.focusedLighting) this.gpuGraph!.worldOrigin = this.rasterViewOrigin();
        // Graph and present timings are subdivisions of the whole GPU pipeline.
        const graphAt = timing ? performance.now() : 0;
        const frame = this.gpuGraph!.tryRender([...planes.values()], p => textures.filterIcon(p), this.presentationSize, checkedBatches);
        const presentAt = timing ? performance.now() : 0;
        if (timing) timing.gpuGraphMs += presentAt - graphAt;
        if (!frame.ok) return this.failedGPUFrame(frame.reason);
        this.gpuGraph!.present(frame.value, this.presentationSize);
        if (timing) timing.gpuPresentMs += performance.now() - presentAt;
        this.setFallback();
        if (gpu.canvas.style.display !== 'block') gpu.canvas.style.display = 'block';
        if (this.canvas.dataset.renderer !== gpu.kind) this.canvas.dataset.renderer = gpu.kind;
        if (gpu.kind === 'webgpu' && !this.webgpuPresented) {
          this.webgpuPresented = true;
          this.reportWebGPU('ready');
        }
        return true;
      } finally {
        gpu.endFrame?.();
        textures.endFrame();
      }
    };

    try {
      return this.promoteWebGPU(executeRender) || executeRender();
    } catch (error) {
      if (this.gpu?.deviceLost) return this.failedGPUFrame({ code: 'device_lost', detail: this.gpu.kind });
      const retryWebGL = this.gpu?.kind === 'webgpu';
      if (retryWebGL) this.reportWebGPU(this.webgpuPresented ? 'renderFailed' : 'firstFrameFailed', error);
      console.warn('GPU renderer failed', error);
      this.disposeGpu();
      this.attemptedWebGPU = true;
      this.gpuDisabled = retryWebGL ? false : 'render_error';
      return this.setFallback('render_error');
    }
  }

  /** Server color vars may be BYOND 0xRRGGBB numbers; normalize for Canvas. */
  private colorValue(value: Color | number | undefined): Color | undefined {
    if (typeof value !== 'number') return value;
    if (!Number.isFinite(value)) return undefined;
    return `#${(Math.round(value) & 0xffffff).toString(16).padStart(6, '0')}`;
  }

  /** Extra pixels a filter chain needs around a sprite image. */
  private filterPadding(filters: readonly AppearanceFilter[]): number {
    let pad = 0;
    for (const filter of filters) {
      const size = Number(filter.size ?? 0), offset = Number(filter.offset ?? 0);
      if (filter.type === 'bloom') {
        if (Number.isFinite(size) && Number.isFinite(offset)) {
          pad = Math.max(pad, Math.max(0, Math.ceil(offset)) + (size > 0 ? Math.ceil(size * 1.5) : 0));
        }
      } else if (filter.type === 'displace') {
        if (Number.isFinite(size)) pad = Math.max(pad, Math.ceil(Math.abs(filter.size ?? 32)));
      } else if (filter.type === 'blur') {
        if (Number.isFinite(size)) pad = Math.max(pad, Math.ceil(Math.max(0, size) * 1.5));
      } else if (filter.type === 'outline') {
        pad = Math.max(pad, Number.isFinite(size) ? Math.min(16, Math.max(0, Math.ceil(size || 1))) : 1);
      } else if (filter.type === 'drop_shadow') {
        if (Number.isFinite(size) && Number.isFinite(offset)) {
          pad = Math.max(pad, Math.ceil(Math.abs(size) + Math.abs(offset)) +
            Math.abs(Number(filter.x ?? 1)) + Math.abs(Number(filter.y ?? -1)));
        }
      } else if (filter.type === 'wave' || filter.type === 'ripple' || filter.type === 'rays') {
        if (Number.isFinite(size)) pad = Math.max(pad, Math.ceil(Math.abs(size)));
      } else if (filter.type === 'angular_blur' || filter.type === 'radial_blur' || filter.type === 'motion_blur') {
        pad = Math.max(pad, Math.ceil(Math.abs(size) + Math.abs(Number(filter.x ?? 0)) + Math.abs(Number(filter.y ?? 0))));
      }
    }
    return pad;
  }

  /** Canvas-space bounds of an optionally transformed sprite (y grows down).
   * `originX`/`originY` default to the sprite center. */
  private transformedBounds(transform: Transform | undefined, x: number, yTop: number, w: number, h: number, pad: number, originX?: number, originY?: number): [number, number, number, number] {
    const [a, b, c, d, e, f] = transform ?? [1, 0, 0, 0, 1, 0];
    const ox = originX ?? x + w / 2, oy = originY ?? yTop + h / 2;
    let left = Infinity, top = Infinity, right = -Infinity, bottom = -Infinity;
    for (const [u, v] of [[x, yTop], [x + w, yTop], [x, yTop + h], [x + w, yTop + h]]) {
      const lx = u - ox, ly = v - oy;
      const px = ox + a * lx - b * ly + c, py = oy - d * lx + e * ly - f;
      if (px < left) left = px;
      if (px > right) right = px;
      if (py < top) top = py;
      if (py > bottom) bottom = py;
    }
    const x0 = Math.floor(left - pad), y0 = Math.floor(top - pad);
    return [x0, y0, Math.max(1, Math.ceil(right + pad) - x0), Math.max(1, Math.ceil(bottom + pad) - y0)];
  }

  /** A sprite clip rect (view coordinates) converted to surface-local pixels. */
  private localClip(op: DrawOp, originX: number, originY: number): SurfaceClip | undefined {
    return canvasSurfaceClip(this.clipRect(op), this.canvas.height, originX, originY);
  }

  /** Apply a BYOND transform around an explicit pivot, drawing the image from
   * its own top-left. `withTransform` centers on the image; a padded render
   * source must rotate around the icon it replaces instead. */
  private withPivot(ctx: CanvasRenderingContext2D, transform: Transform | undefined, imageX: number, imageY: number, pivotX: number, pivotY: number, draw: (x: number, y: number) => void): void {
    if (!transform) { draw(imageX, imageY); return; }
    const [a, b, c, d, e, f] = transform;
    ctx.save();
    ctx.translate(pivotX, pivotY);
    ctx.transform(a, -d, -b, e, c, -f);
    draw(imageX - pivotX, imageY - pivotY);
    ctx.restore();
  }

  /** Draw one op into a surface using surface-local canvas coordinates.
   * `applyBlend` is false when the final composite will blend the surface. */
  private paintOpAt(target: CanvasRenderingContext2D, op: DrawOp, image: CanvasImageSource, sw: number, sh: number, x: number, yTop: number, clip: SurfaceClip | undefined, applyBlend = true, pivot?: [number, number], scale?: SurfaceScale): void {
    const paint = (canvas: CanvasRenderingContext2D) => withSurfaceClip(canvas, clip, () => {
      canvas.globalAlpha = op.alpha;
      const draw = (dx: number, dy: number) => {
        if (op.grid) drawTileGrid(canvas, image, dx, dy, sw, sh, op.grid, TILE);
        else canvas.drawImage(image, dx, dy, sw, sh);
      };
      if (pivot) this.withPivot(canvas, op.transform, x, yTop, pivot[0], pivot[1], draw);
      else withTransform(canvas, op.transform, x, yTop, sw, sh, draw);
      canvas.globalAlpha = 1;
    });
    const bounds: [number, number, number, number] = [x, yTop, sw, sh];
    if (!applyBlend) { paint(target); return; }
    if (op.blend === 4) drawMultiply(target, paint, bounds, scale);
    else {
      target.globalCompositeOperation = blendMode(op.blend);
      paint(target);
      target.globalCompositeOperation = 'source-over';
    }
  }

  /** Composite an already-rendered surface at a view-space position. */
  private compositeSurface(ctx: CanvasRenderingContext2D, surface: HTMLCanvasElement, x: number, y: number, alpha: number, blend: number, scale?: SurfaceScale): void {
    const { width, height } = this.canvasLogicalSize(surface);
    const bounds: [number, number, number, number] = [x, y, width, height];
    const paint = (canvas: CanvasRenderingContext2D) => {
      canvas.globalAlpha = alpha;
      canvas.drawImage(surface, x, y, width, height);
      canvas.globalAlpha = 1;
    };
    if (blend === 4) drawMultiply(ctx, paint, bounds, scale);
    else {
      ctx.globalCompositeOperation = blendMode(blend);
      paint(ctx);
      ctx.globalCompositeOperation = 'source-over';
    }
  }

  private maptextSurfaceScale(): SurfaceScale {
    if (!this.settings.quality.hidpiMaptext) return UNIT_SCALE;
    return [Math.max(1, this.presentationSize.width / this.canvas.width),
      Math.max(1, this.presentationSize.height / this.canvas.height)];
  }

  private canvasLogicalSize(canvas: HTMLCanvasElement): MapSize {
    return this.canvasLogicalSizes.get(canvas) ?? canvas;
  }

  private sizeTextSurface(canvas: HTMLCanvasElement, width: number, height: number, scale: SurfaceScale): SurfaceScale {
    const w = Math.max(1, Math.round(width * scale[0])), h = Math.max(1, Math.round(height * scale[1]));
    if (canvas.width !== w || canvas.height !== h) { canvas.width = w; canvas.height = h; }
    if (w === width && h === height) {
      this.canvasLogicalSizes.delete(canvas);
      return UNIT_SCALE;
    }
    this.canvasLogicalSizes.set(canvas, { width, height });
    return [w / width, h / height];
  }

  /** Filters consume physical pixels; align their input to the same density. */
  private canvasFilterSource(canvas: HTMLCanvasElement, scale: SurfaceScale): HTMLCanvasElement {
    const { width, height } = this.canvasLogicalSize(canvas);
    const w = Math.max(1, Math.round(width * scale[0])), h = Math.max(1, Math.round(height * scale[1]));
    if (canvas.width === w && canvas.height === h) return canvas;
    const output = document.createElement('canvas');
    output.width = w; output.height = h;
    const ctx = output.getContext('2d')!;
    ctx.imageSmoothingEnabled = false;
    ctx.drawImage(canvas, 0, 0, w, h);
    return output;
  }

  private hideCanvasPresentation() {
    const layer = this.canvasPresentation;
    if (layer && layer.style.display !== 'none') layer.style.display = 'none';
  }

  private maptextPresentation(): CanvasRenderingContext2D {
    let canvas = this.canvasPresentation;
    if (!canvas) {
      this.canvasPresentation = canvas = document.createElement('canvas');
      Object.assign(canvas.style, {
        position: 'absolute', left: '0', top: '0', pointerEvents: 'none',
        width: this.canvas.style.width, height: this.canvas.style.height,
      });
      canvas.setAttribute('aria-hidden', 'true');
      this.canvas.after(canvas);
    }
    const { width, height } = this.presentationSize;
    if (canvas.width !== width || canvas.height !== height) { canvas.width = width; canvas.height = height; }
    if (canvas.style.display !== 'block') canvas.style.display = 'block';
    const ctx = canvas.getContext('2d')!;
    ctx.imageSmoothingEnabled = false;
    return ctx;
  }

  private iconMaskCanvas(iconPath: string): HTMLCanvasElement | null {
    const ic = icon(iconPath);
    const state = ic && (ic.meta.states[''] ?? Object.values(ic.meta.states)[0]);
    if (!ic || !state) return null;
    const key = cacheKey(['iconMaskCanvas', iconPath, assetRevision(iconPath)]);
    const cached = this.pipelineTinted.get(key);
    if (cached) return cached;
    const sw = ic.meta.w, sh = ic.meta.h, cols = ic.meta.cols || 1;
    const sx = (state.o % cols) * sw, sy = Math.floor(state.o / cols) * sh;
    const canvas = document.createElement('canvas');
    canvas.width = sw; canvas.height = sh;
    canvas.getContext('2d', { willReadFrequently: true })!.drawImage(ic.img, sx, sy, sw, sh, 0, 0, sw, sh);
    this.pipelineTinted.set(key, canvas, sw * sh * 4);
    return canvas;
  }

  private displace(ctx: CanvasRenderingContext2D, filter: AppearanceFilter, resolve?: (name: string) => HTMLCanvasElement | null, scale: SurfaceScale = UNIT_SCALE) {
    const map = filter.render_source ? resolve?.(filter.render_source) : filter.icon && this.iconMaskCanvas(filter.icon);
    if (map) {
      try {
        displaceCanvas(ctx, this.canvasFilterSource(map, scale), (filter.x ?? 0) * scale[0],
          (filter.y ?? 0) * scale[1], (filter.size ?? 32) * Math.max(...scale), filter.flags);
      }
      catch (error) { this.warnTaintedGroup(error); }
    }
  }

  /** Apply an appearance's sprite filters in order on a local surface. */
  private applySpriteFilters(ctx: CanvasRenderingContext2D, width: number, height: number, filters: readonly AppearanceFilter[], resolveMask?: (name: string) => HTMLCanvasElement | null, scale: SurfaceScale = UNIT_SCALE): void {
    const density = Math.max(...scale);
    for (const filter of filters) {
      if (filter.type === 'color' && filter.color) {
        const value = this.colorValue(filter.color);
        const matrix = value ? colorMatrix(value) : null;
        if (!matrix) continue;
        try {
          const data = ctx.getImageData(0, 0, width, height);
          applyColorMatrix(data.data, matrix, filter.space ?? 0);
          ctx.putImageData(data, 0, 0);
        } catch (error) {
          this.warnTaintedGroup(error);
        }
      } else if (filter.type === 'bloom') {
        const options = bloomOptions(filter);
        if (options) {
          try {
            applyBloom(ctx, width, height, { ...options, size: options.size * density, offset: Math.ceil(options.offset * density) });
          } catch (error) {
            this.warnTaintedGroup(error);
          }
        }
      } else if (filter.type === 'outline') {
        const radius = Math.min(16, Math.ceil(Math.min(8, Math.max(0, Math.ceil(filter.size ?? 1))) * density));
        if (!radius) continue;
        const original = document.createElement('canvas');
        original.width = width; original.height = height;
        original.getContext('2d')!.drawImage(ctx.canvas, 0, 0);
        const silhouette = document.createElement('canvas');
        silhouette.width = width; silhouette.height = height;
        const s = silhouette.getContext('2d')!;
        const square = ((filter.flags ?? 0) & 2) !== 0;
        for (let y = -radius; y <= radius; y++) for (let x = -radius; x <= radius; x++) {
          if (square || x * x + y * y <= radius * radius) s.drawImage(original, x, y);
        }
        // Tint the silhouette after assembling coverage so overlap cannot
        // darken a deliberately translucent outline.
        s.globalCompositeOperation = 'source-in';
        const fill = this.colorValue(filter.color);
        s.fillStyle = typeof fill === 'string' ? fill : '#000000';
        s.fillRect(0, 0, width, height);
        ctx.clearRect(0, 0, width, height);
        ctx.drawImage(silhouette, 0, 0);
        ctx.drawImage(original, 0, 0);
      } else if (filter.type === 'drop_shadow' && (filter.size ?? 0) >= 0) {
        const original = document.createElement('canvas');
        original.width = width; original.height = height;
        original.getContext('2d')!.drawImage(ctx.canvas, 0, 0);
        ctx.clearRect(0, 0, width, height);
        ctx.save();
        const fill = this.colorValue(filter.color);
        ctx.shadowColor = typeof fill === 'string' ? fill : '#00000080';
        ctx.shadowBlur = (filter.size ?? 0) * density;
        ctx.shadowOffsetX = (filter.x ?? 1) * scale[0];
        ctx.shadowOffsetY = -(filter.y ?? -1) * scale[1];
        ctx.drawImage(original, 0, 0);
        ctx.restore();
      } else if (filter.type === 'displace') {
        this.displace(ctx, filter, resolveMask, scale);
      } else if (filter.type === 'alpha' && (filter.render_source || filter.icon)) {
        const input = filter.render_source ? (resolveMask?.(filter.render_source) ?? null) : this.iconMaskCanvas(filter.icon!);
        if (!input) continue;
        const mask = this.canvasFilterSource(input, scale);
        const [mx, my] = alphaMaskOffset(width, height, mask.width, mask.height, (filter.x ?? 0) * scale[0], (filter.y ?? 0) * scale[1]);
        const flags = filter.flags ?? 0;
        const inverse = (flags & 1) !== 0;
        const swap = (flags & 2) !== 0;
        let shifted = mask;
        if (mx !== 0 || my !== 0 || mask.width !== width || mask.height !== height) {
          shifted = document.createElement('canvas');
          shifted.width = width; shifted.height = height;
          shifted.getContext('2d')!.drawImage(mask, mx, my);
        }
        if (swap) {
          const dstData = ctx.getImageData(0, 0, width, height);
          const mData = shifted.getContext('2d')!.getImageData(0, 0, width, height);
          const dd = dstData.data, md = mData.data;
          for (let i = 0; i < dd.length; i += 4) {
            const a = inverse ? 255 - md[i + 3] : md[i + 3];
            dd[i] = md[i]; dd[i + 1] = md[i + 1]; dd[i + 2] = md[i + 2];
            dd[i + 3] = Math.round((dd[i + 3] * a) / 255);
          }
          ctx.putImageData(dstData, 0, 0);
        } else {
          ctx.globalCompositeOperation = inverse ? 'destination-out' : 'destination-in';
          ctx.drawImage(shifted, 0, 0);
          ctx.globalCompositeOperation = 'source-over';
        }
      } else if (filter.type && !this.warnedSpriteFilters.has(filter.type)) {
        this.warnedSpriteFilters.add(filter.type);
        console.warn(`Sprite filter "${filter.type}" is not implemented; drawing the object without it`);
      }
    }
  }

  private paintMaptext(ctx: CanvasRenderingContext2D, m: MaptextOp, raster: NonNullable<ReturnType<MaptextLayer['raster']>>, x: number, y: number, pivot?: [number, number]): void {
    ctx.save();
    ctx.globalAlpha = m.alpha;
    ctx.imageSmoothingEnabled = !raster.pixelated;
    const draw = (dx: number, dy: number) => ctx.drawImage(raster.canvas, dx, dy, raster.width, raster.height);
    if (pivot) this.withPivot(ctx, m.transform, x, y, pivot[0], pivot[1], draw);
    else draw(x, y);
    ctx.restore();
  }

  /** Render a filtered sprite at surface-local coordinates. `clipFor` returns
   * the clip rectangle in surface-local pixels; `pivot` is the transform origin
   * in the same coordinate space as (x, yTop). */
  private renderFilteredAt(op: DrawOp, image: CanvasImageSource, sw: number, sh: number, x: number, yTop: number, clipFor?: (op: DrawOp, originX: number, originY: number) => SurfaceClip | undefined, pivot?: [number, number], resolveMask?: (name: string) => HTMLCanvasElement | null, scale: SurfaceScale = UNIT_SCALE): { canvas: HTMLCanvasElement; x: number; y: number } | null {
    if (!op.filters?.length) return null;
    const ew = sw + ((op.grid?.[0] ?? 1) - 1) * TILE, eh = sh + ((op.grid?.[1] ?? 1) - 1) * TILE;
    const [left, top, width, height] = this.transformedBounds(op.transform, x, yTop, ew, eh, this.filterPadding(op.filters), pivot?.[0], pivot?.[1]);
    const canvas = document.createElement('canvas');
    const density = this.sizeTextSurface(canvas, width, height, scale);
    const ctx = canvas.getContext('2d', { willReadFrequently: true })!;
    if (density !== UNIT_SCALE) { ctx.scale(...density); ctx.imageSmoothingEnabled = false; }
    const clip = clipFor?.(op, left, top);
    this.paintOpAt(ctx, op, image, sw, sh, x - left, yTop - top, clip, false,
      pivot ? [pivot[0] - left, pivot[1] - top] : undefined);
    if (density !== UNIT_SCALE) ctx.resetTransform();
    this.applySpriteFilters(ctx, canvas.width, canvas.height, op.filters, resolveMask, density);
    if (density !== UNIT_SCALE) ctx.scale(...density);
    clipFilteredSurface(ctx, clip);
    return { canvas, x: left, y: top };
  }

  /** Collect the contiguous ops of a group anchored at `list[index]`, including
   * nested group subtrees. */
  private groupRun(list: readonly DrawOp[], index: number, anchors: ReadonlyMap<number, DrawOp>): { members: DrawOp[]; end: number } {
    const root = list[index].group;
    if (root === undefined) return { members: [], end: index + 1 };
    let end = index + 1;
    while (end < list.length) {
      let group = list[end].group;
      let inside = false;
      while (group !== undefined) {
        if (group === root) { inside = true; break; }
        group = anchors.get(group)?.parentGroup;
      }
      if (!inside) break;
      end++;
    }
    return { members: list.slice(index + 1, end), end };
  }

  /** Render a filtered surface: members first (nested groups recursively), then
   * the anchor's color, alpha, transform and filters. Maptext belonging to the
   * group (the appearance's own, or KEEP_TOGETHER members') is rasterized and
   * drawn in the same surface, so the filters cover it like BYOND. */
  private renderGroupSurface(
    anchor: DrawOp,
    members: readonly DrawOp[],
    imageFor: (op: DrawOp) => { image: CanvasImageSource; sw: number; sh: number } | null,
    place: (op: DrawOp, sw: number, sh: number) => [number, number],
    clipFor: ((op: DrawOp, originX: number, originY: number) => SurfaceClip | undefined) | undefined,
    anchors: ReadonlyMap<number, DrawOp>,
    maptexts: readonly MaptextOp[],
    resolveMask?: (name: string) => HTMLCanvasElement | null,
    scale: SurfaceScale = UNIT_SCALE,
  ): { canvas: HTMLCanvasElement; x: number; y: number; alpha: number; blend: number } | null {
    type Part = {
      op?: DrawOp; image?: CanvasImageSource; sw: number; sh: number; x: number; yTop: number;
      filtered?: { canvas: HTMLCanvasElement; x: number; y: number };
      nested?: { canvas: HTMLCanvasElement; x: number; y: number; alpha: number; blend: number };
      maptext?: { m: MaptextOp; raster: NonNullable<ReturnType<MaptextLayer['raster']>>; x: number; y: number; pivot?: [number, number]; bounds: [number, number, number, number] };
    };
    const parts: Part[] = [];
    // Maptext is drawn above its appearance's icon but below its particles and
    // overlays. Slots are member indexes: insert before that member.
    const pending = this.groupMaptextSlots(anchor, members, maptexts);
    const addMaptext = (list: readonly MaptextOp[]) => {
      for (const m of list) {
        const raster = this.maptextLayer.raster(m);
        if (!raster) continue;
        const [boxX, boxY] = this.maptextPlace(place, m);
        const x = boxX + raster.x, y = boxY + raster.y;
        const pivot = this.maptextPivot(place, m);
        const bounds = this.transformedBounds(m.transform, x, y, raster.width, raster.height, 0, pivot?.[0], pivot?.[1]);
        parts.push({ sw: raster.width, sh: raster.height, x, yTop: y, maptext: { m, raster, x, y, pivot, bounds } });
      }
    };
    const addUpTo = (index: number) => {
      while (pending.length && pending[0][0] <= index) addMaptext(pending.shift()![1]);
    };
    for (let index = 0; index < members.length;) {
      addUpTo(index);
      const op = members[index];
      if (op.groupAnchor && op.group !== undefined) {
        const run = this.groupRun(members, index, anchors);
        if (!op.target?.startsWith('*')) {
          const nested = this.renderGroupSurface(op, run.members, imageFor, place, clipFor, anchors, maptexts, resolveMask, scale);
          if (nested) parts.push({ sw: 0, sh: 0, x: 0, yTop: 0, nested });
        }
        index = run.end;
        continue;
      }
      index++;
      if (op.target?.startsWith('*')) continue;
      const source = imageFor(op);
      if (!source) continue;
      const [x, yTop] = place(op, source.sw, source.sh);
      const part: Part = { op, image: source.image, sw: source.sw, sh: source.sh, x, yTop };
      if (op.filters?.length) {
        const filtered = this.renderFilteredAt(op, source.image, source.sw, source.sh, x, yTop, clipFor, undefined, resolveMask, scale);
        if (filtered) part.filtered = filtered;
      }
      parts.push(part);
    }
    addUpTo(members.length);
    if (!parts.length) return null;
    let left = Infinity, top = Infinity, right = -Infinity, bottom = -Infinity;
    for (const part of parts) {
      const composite = part.nested ?? part.filtered;
      const size = composite && this.canvasLogicalSize(composite.canvas);
      const bounds = composite && size ? [composite.x, composite.y, size.width, size.height]
        : part.maptext ? part.maptext.bounds
        : part.op ? this.transformedBounds(part.op.transform, part.x, part.yTop, part.sw, part.sh, 0) : [0, 0, 0, 0];
      left = Math.min(left, bounds[0]);
      top = Math.min(top, bounds[1]);
      right = Math.max(right, bounds[0] + bounds[2]);
      bottom = Math.max(bottom, bounds[1] + bounds[3]);
    }
    const cw = Math.max(1, Math.ceil(right - left)), ch = Math.max(1, Math.ceil(bottom - top));
    const content = document.createElement('canvas');
    const density = this.sizeTextSurface(content, cw, ch, scale);
    const contentCtx = content.getContext('2d', { willReadFrequently: true })!;
    if (density !== UNIT_SCALE) { contentCtx.scale(...density); contentCtx.imageSmoothingEnabled = false; }
    for (const part of parts) {
      if (part.nested) {
        this.compositeSurface(contentCtx, part.nested.canvas, part.nested.x - left, part.nested.y - top, part.nested.alpha, part.nested.blend, density);
      } else if (part.filtered) {
        this.compositeSurface(contentCtx, part.filtered.canvas, part.filtered.x - left, part.filtered.y - top, 1, part.op!.blend, density);
      } else if (part.maptext) {
        const { m, raster, x, y, pivot } = part.maptext;
        this.paintMaptext(contentCtx, m, raster, x - left, y - top, pivot && [pivot[0] - left, pivot[1] - top]);
      } else if (part.op && part.image) {
        this.paintOpAt(contentCtx, part.op, part.image, part.sw, part.sh, part.x - left, part.yTop - top, clipFor?.(part.op, left, top), true, undefined, density);
      }
    }
    // The appearance's own color and alpha apply to the composite before the
    // transform and filters, as in the documented color/transform/filters order.
    const colors = anchor.colors.map(colorMatrix).filter((matrix): matrix is Matrix => matrix !== null);
    if (colors.length) {
      try {
        const data = contentCtx.getImageData(0, 0, content.width, content.height);
        applyColorMatrices(data.data, colors);
        contentCtx.putImageData(data, 0, 0);
      } catch (error) {
        this.warnTaintedGroup(error);
      }
    }
    if (anchor.alpha < 1) {
      contentCtx.globalCompositeOperation = 'destination-in';
      contentCtx.fillStyle = `rgba(0,0,0,${anchor.alpha})`;
      contentCtx.fillRect(0, 0, cw, ch);
      contentCtx.globalCompositeOperation = 'source-over';
    }
    const pad = this.filterPadding(anchor.filters ?? []);
    // The parent icon's center is the transform origin, as in BYOND.
    let originX = left + cw / 2, originY = top + ch / 2;
    const iconMeta = icon(anchor.icon);
    if (iconMeta) {
      const [ax, ayTop] = place(anchor, iconMeta.meta.w, iconMeta.meta.h);
      originX = ax + iconMeta.meta.w / 2;
      originY = ayTop + iconMeta.meta.h / 2;
    }
    const [fx, fy, fw, fh] = this.transformedBounds(anchor.transform, left, top, cw, ch, pad, originX, originY);
    const surface = document.createElement('canvas');
    const finalDensity = this.sizeTextSurface(surface, fw, fh, scale);
    const sctx = surface.getContext('2d', { willReadFrequently: true })!;
    if (finalDensity !== UNIT_SCALE) sctx.scale(...finalDensity);
    if (anchor.transform) {
      const [a, b, c, d, e, f] = anchor.transform;
      sctx.save();
      sctx.translate(originX - fx, originY - fy);
      sctx.transform(a, -d, -b, e, c, -f);
      sctx.drawImage(content, left - originX, top - originY, cw, ch);
      sctx.restore();
    } else {
      sctx.drawImage(content, left - fx, top - fy, cw, ch);
    }
    if (finalDensity !== UNIT_SCALE) sctx.resetTransform();
    this.applySpriteFilters(sctx, surface.width, surface.height, anchor.filters ?? [], resolveMask, finalDensity);
    if (finalDensity !== UNIT_SCALE) sctx.scale(...finalDensity);
    clipFilteredSurface(sctx, clipFor?.(anchor, fx, fy));
    // Alpha is already part of the filtered pixels; composite opaque so the
    // light contribution is not dimmed a second time.
    return { canvas: surface, x: fx, y: fy, alpha: 1, blend: anchor.blend };
  }

  /** Where a maptext box lands in surface-local coordinates: its own box
   * (maptext_width x maptext_height) at maptext_x/maptext_y from the icon. */
  private maptextPlace(place: (op: DrawOp, sw: number, sh: number) => [number, number], m: MaptextOp): [number, number] {
    const [x, y] = place(m as unknown as DrawOp, m.w, m.h);
    return [x + m.mx, y - m.my];
  }

  /** A maptext transform turns around its appearance's icon center, like the
   * icon's own sprite transform. */
  private maptextPivot(place: (op: DrawOp, sw: number, sh: number) => [number, number], m: MaptextOp): [number, number] | undefined {
    if (!m.transform) return undefined;
    const meta = m.icon ? icon(m.icon) : null;
    const w = meta?.meta.w ?? m.w, h = meta?.meta.h ?? m.h;
    const [x, y] = place(m as unknown as DrawOp, w, h);
    return [x + w / 2, y + h / 2];
  }

  private warnTaintedGroup(error: unknown) {
    if (this.warnedMaptextTaint) return;
    this.warnedMaptextTaint = true;
    console.warn('Maptext made this drawing surface unreadable (browser canvas security); appearance color/filters on it were skipped', error);
  }

  /** Draw a KEEP_TOGETHER composite at its anchor's slot. */
  private drawFilteredGroup(ctx: CanvasRenderingContext2D, anchor: DrawOp, members: readonly DrawOp[], imageFor: (op: DrawOp) => { image: CanvasImageSource; sw: number; sh: number } | null, anchors: ReadonlyMap<number, DrawOp>, resolveMask: (name: string) => HTMLCanvasElement | null, scale: SurfaceScale): void {
    const rendered = this.renderGroupSurface(anchor, members, imageFor,
      (op, _sw, sh) => {
        const [x, bottom] = this.spriteBox(op);
        return [x, this.canvas.height - bottom - sh];
      }, (op, originX, originY) => this.localClip(op, originX, originY), anchors, this.maptexts, resolveMask, scale);
    if (rendered) this.compositeSurface(ctx, rendered.canvas, rendered.x, rendered.y, rendered.alpha, rendered.blend, scale);
  }

  /** Render plane-master targets on demand so relays can chain across planes.
   * A target beginning with '*' is available to relays but not drawn itself. */
  drawPipeline(now: number) {
    const w = this.canvas.width, h = this.canvas.height;
    const scene = this.sceneIndex();
    const { planeOps: planes, targets, spriteTargets, groupAnchors } = scene;
    for (const plane of this.pipelineCanvases.keys()) {
      if (!planes.has(plane)) { this.pipelineCanvases.delete(plane); this.pipelineRendered.delete(plane); }
    }
    const sourceId = (name: string) => targets.has(name) ? `plane:${targets.get(name)}` : spriteTargets.has(name) ? `sprite:${name}` : `missing:${name}`;
    const serialize = cacheKey;
    const spriteFrame = (op: DrawOp) => {
      const ic = icons.get(op.icon);
      const state = ic && (ic.meta.states[op.state] ?? ic.meta.states['']);
      return state && state.f > 1 ? opFrameIndex(state, op, now, true, !op.screen && this.isAtomMoving(op.id, now)) : null;
    };
    const { nodes, textSurfaces } = this.renderNodes(scene, sourceId, spriteFrame);
    const displayScale = this.maptextSurfaceScale();
    const worldSize = worldBackingSize(this.canvas, this.presentationSize, this.settings.quality.resolutionScale);
    const worldScale: SurfaceScale = worldSize.width === w && worldSize.height === h ? UNIT_SCALE : [worldSize.width/w, worldSize.height/h];
    const scaleFor = (node: string) => textSurfaces.has(node) ? displayScale : worldScale;
    const place = (op: DrawOp, _sw: number, sh: number): [number, number] => {
      const [x, bottom] = this.spriteBox(op);
      return [x, h - bottom - sh];
    };
    for (const [key, node] of nodes) node.local += `|density:${scaleFor(key).join(',')}`;
    const shade = this.sightShadePlane(targets, scene.checks, nodes);
    const { revisions, cyclic } = this.pipelineRevisions.update(nodes);
    if (cyclic) this.pipelineRendered.clear();
    const done = new Set<number>(), active = new Set<number>();
    const spriteSlates = new Map<string, HTMLCanvasElement>();
    /** Padded sprite targets draw offset from the relay's icon's top-left. */
    const spriteOffsets = new Map<string, [number, number]>();
    const activeSlates = new Set<string>();
    let opImage: (op: DrawOp) => { image: CanvasImageSource; sw: number; sh: number } | null = () => null;
    const source = (name: string): HTMLCanvasElement | null => {
      const plane = targets.get(name);
      if (plane !== undefined) return render(plane);
      const cached = spriteSlates.get(name);
      if (cached) return cached;
      const op = spriteTargets.get(name);
      if (!op || activeSlates.has(name)) return null;
      activeSlates.add(name);
      const scale = scaleFor(`sprite:${name}`);
      if (op.groupAnchor && op.group !== undefined) {
        // A KEEP_TOGETHER render target exposes the filtered composite. The
        // offset anchors its padded surface at the target's parent icon.
        const index = scene.indices.get(op) ?? -1;
        const run = index >= 0 ? this.groupRun(this.ops, index, groupAnchors) : { members: [], end: 0 };
        const rendered = this.renderGroupSurface(op, run.members, opImage,
          (member, _sw, sh) => {
            const [x, bottom] = this.spriteBox(member);
            return [x, this.canvas.height - bottom - sh];
          }, (member, originX, originY) => this.localClip(member, originX, originY), groupAnchors, this.maptexts, source, scale);
        activeSlates.delete(name);
        if (!rendered) return null;
        const meta = icon(op.icon);
        if (meta) {
          const [x, bottom] = this.spriteBox(op);
          const iconTop = this.canvas.height - bottom - meta.meta.h;
          spriteOffsets.set(name, [rendered.x - x, rendered.y + this.canvasLogicalSize(rendered.canvas).height - (iconTop + meta.meta.h)]);
        }
        spriteSlates.set(name, rendered.canvas);
        return rendered.canvas;
      }
      let image: CanvasImageSource;
      let width: number, height: number;
      let colorsApplied = false;
      if (op.source) {
        const sourceImage = source(op.source);
        if (!sourceImage) { activeSlates.delete(name); return null; }
        image = sourceImage;
        ({ width, height } = this.canvasLogicalSize(sourceImage));
      } else {
        const ic = icon(op.icon);
        const state = ic && (ic.meta.states[op.state] ?? ic.meta.states['']);
        if (!ic || !state) { activeSlates.delete(name); return null; }
        const frame = opFrameIndex(state, op, now, true, !op.screen && this.isAtomMoving(op.id, now));
        width = ic.meta.w; height = ic.meta.h;
        image = tint(ic.img, (frame % ic.meta.cols) * width, Math.floor(frame / ic.meta.cols) * height, width, height, op.colors);
        colorsApplied = true;
      }
      const canvas = document.createElement('canvas');
      const density = this.sizeTextSurface(canvas, width, height, scale);
      const context = canvas.getContext('2d', { willReadFrequently: true })!;
      if (density !== UNIT_SCALE) context.scale(...density);
      context.globalAlpha = op.alpha;
      withTransform(context, op.transform, 0, 0, width, height, (x, y) => context.drawImage(image, x, y, width, height));
      context.globalAlpha = 1;
      if (op.colors.length && !colorsApplied) {
        const data = context.getImageData(0, 0, canvas.width, canvas.height);
        for (const color of op.colors) {
          const matrix = colorMatrix(color);
          if (matrix) applyColorMatrix(data.data, matrix);
        }
        context.putImageData(data, 0, 0);
      }
      // A sprite render target exposes its filtered pixels to relays. Padding
      // keeps glow that spills past the icon; the relay compensates the offset.
      let slate = canvas;
      if (op.filters?.length) {
        const pad = this.filterPadding(op.filters);
        const padded = document.createElement('canvas');
        const paddedScale = this.sizeTextSurface(padded, width + pad * 2, height + pad * 2, scale);
        const paddedCtx = padded.getContext('2d', { willReadFrequently: true })!;
        paddedCtx.drawImage(canvas, pad * paddedScale[0], pad * paddedScale[1], width * paddedScale[0], height * paddedScale[1]);
        this.applySpriteFilters(paddedCtx, padded.width, padded.height, op.filters, source, paddedScale);
        // BYOND anchors the slate's bottom-left to the relay icon; the padded
        // content sits pad pixels in, so shift down by pad as well.
        spriteOffsets.set(name, [-pad, pad]);
        slate = padded;
      }
      activeSlates.delete(name);
      spriteSlates.set(name, slate);
      return slate;
    };
    opImage = (op: DrawOp): { image: CanvasImageSource; sw: number; sh: number } | null => {
      if (op.source) {
        const sourceImage = source(op.source);
        if (!sourceImage) return null;
        const { width: sw, height: sh } = this.canvasLogicalSize(sourceImage);
        if (!op.colors.length) return { image: sourceImage, sw, sh };
        const revision = revisions.get(sourceId(op.source));
        const key = !cyclic && revision !== undefined ? serialize([revision, op.colors]) : null;
        let tinted = key === null ? undefined : this.pipelineTinted.get(key);
        if (!tinted) {
          tinted = document.createElement('canvas');
          tinted.width = sourceImage.width; tinted.height = sourceImage.height;
          const size = this.canvasLogicalSizes.get(sourceImage);
          if (size) this.canvasLogicalSizes.set(tinted, size);
          const t = tinted.getContext('2d', { willReadFrequently: true })!;
          t.drawImage(sourceImage, 0, 0);
          const data = t.getImageData(0, 0, tinted.width, tinted.height);
          for (const color of op.colors) {
            const matrix = colorMatrix(color);
            if (matrix) applyColorMatrix(data.data, matrix);
          }
          t.putImageData(data, 0, 0);
          if (key !== null) this.pipelineTinted.set(key, tinted, tinted.width * tinted.height * 4);
        }
        return { image: tinted, sw, sh };
      }
      return this.iconFrame(op, now);
    };
    const render = (plane: number): HTMLCanvasElement | null => {
      if (active.has(plane)) return null; // A cyclic render source has no image.
      let canvas = this.pipelineCanvases.get(plane);
      if (!canvas) {
        canvas = document.createElement('canvas');
        this.pipelineCanvases.set(plane, canvas);
      }
      if (done.has(plane)) return canvas;
      const revision = revisions.get(`plane:${plane}`);
      if (!cyclic && revision !== undefined && this.pipelineRendered.get(plane) === revision) {
        done.add(plane);
        return canvas;
      }
      const density = this.sizeTextSurface(canvas, w, h, scaleFor(`plane:${plane}`));
      const { width: pw, height: ph } = canvas;
      const ctx = canvas.getContext('2d', { willReadFrequently: true })!;
      ctx.clearRect(0, 0, pw, ph);
      if (density !== UNIT_SCALE) {
        ctx.scale(...density);
        ctx.imageSmoothingEnabled = false;
      }
      active.add(plane);
      const planeOps = planes.get(plane) ?? [];
      const batchable = (op: DrawOp) => (!op.blend || op.blend === 1) && !op.source && !op.target && !op.transform && !op.grid && !op.clip && !op.filters?.length && op.group === undefined;
      const panX = Math.round(this.cameraOffset[0]), panY = Math.round(this.cameraOffset[1]);
      const drawBatch = (ops: DrawOp[]): void => {
        // A camera pixel should translate a cached world batch, not allocate
        // and repaint a canvas. Keep offscreen edges for the full pan range.
        const pad = !ops[0].abs && Math.max(Math.abs(panX), Math.abs(panY)) <= OVERSCAN ? OVERSCAN : 0;
        const key = spriteBatchKey([w, h, pad, ...this.positionKey(ops, [], !!pad)], this.spriteRevision(ops), ops, ops.map(spriteFrame));
        let batch = this.pipelineSprites.get(key);
        if (!batch) {
          const sprites: { op: DrawOp; ic: LoadedIcon; frame: number; x: number; y: number }[] = [];
          let left = w + pad, top = h + pad, right = -pad, bottom = -pad;
          for (const op of ops) {
            const ic = icon(op.icon);
            const state = ic && (ic.meta.states[op.state] ?? ic.meta.states['']);
            if (!ic || !state) continue;
            const [x, base] = pad ? this.worldBox(op, 0) : this.spriteBox(op);
            const y = h - base - ic.meta.h;
            if (x >= w + pad || y >= h + pad || x + ic.meta.w <= -pad || y + ic.meta.h <= -pad) continue;
            left = Math.min(left, Math.floor(x));
            top = Math.min(top, Math.floor(y));
            right = Math.max(right, Math.ceil(x + ic.meta.w));
            bottom = Math.max(bottom, Math.ceil(y + ic.meta.h));
            sprites.push({ op, ic, frame: opFrameIndex(state, op, now, true, !op.screen && this.isAtomMoving(op.id, now)), x, y });
          }
          if (!sprites.length) return;
          left = Math.max(-pad, left); top = Math.max(-pad, top);
          right = Math.min(w + pad, right); bottom = Math.min(h + pad, bottom);
          const image = document.createElement('canvas');
          image.width = right - left; image.height = bottom - top;
          const target = image.getContext('2d')!;
          for (const { op, ic, frame, x, y } of sprites) {
            const { w: sw, h: sh, cols } = ic.meta;
            const sprite = tint(ic.img, (frame % cols) * sw, Math.floor(frame / cols) * sh, sw, sh, op.colors);
            target.globalAlpha = op.alpha;
            target.drawImage(sprite, x - left, y - top);
          }
          batch = { canvas: image, x: left, y: top };
          this.pipelineSprites.set(key, batch, image.width * image.height * 4);
        }
        ctx.drawImage(batch.canvas, batch.x + (pad ? panX : 0), batch.y - (pad ? panY : 0));
      };
      const { before, after, tail } = this.maptextSlots(planeOps, scene.planeTexts.get(plane));
      const emitMaptexts = (list: readonly MaptextOp[] | undefined) => {
        for (const m of list ?? []) {
          const raster = this.maptextLayer.raster(m);
          if (!raster) continue;
          const [x, y] = this.maptextPlace(place, m);
          this.paintMaptext(ctx, m, raster, x + raster.x, y + raster.y, this.maptextPivot(place, m));
        }
      };
      for (let opIndex = 0; opIndex < planeOps.length;) {
        const op = planeOps[opIndex];
        emitMaptexts(before.get(op));
        if (op.groupAnchor && op.group !== undefined) {
          const run = this.groupRun(planeOps, opIndex, groupAnchors);
          if (!op.target?.startsWith('*')) this.drawFilteredGroup(ctx, op, run.members, opImage, groupAnchors, source, density);
          emitMaptexts(after.get(op));
          opIndex = run.end;
          continue;
        }
        if (batchable(op) && !after.has(op) && !this.glides.has(op.id)) {
          let end = opIndex + 1;
          while (end < planeOps.length && end - opIndex < 64 && batchable(planeOps[end])
            && !!planeOps[end].abs === !!op.abs && !this.glides.has(planeOps[end].id)
            && !before.has(planeOps[end]) && !after.has(planeOps[end])) end++;
          if (end - opIndex > 1) {
            drawBatch(planeOps.slice(opIndex, end));
            opIndex = end;
            continue;
          }
        }
        opIndex++;
        if (op.target?.startsWith('*')) continue;
        const prepared = opImage(op);
        if (!prepared) {
          emitMaptexts(after.get(op));
          continue;
        }
        const { image, sw, sh } = prepared;
        const [x, bottom] = this.spriteBox(op);
        const offset = op.source ? spriteOffsets.get(op.source) : undefined;
        const drawX = x + (offset?.[0] ?? 0), drawTop = h - bottom - sh + (offset?.[1] ?? 0);
        // A render_source replaces the relay's icon; transform around that icon's
        // center rather than a padded slate's center.
        const relayMeta = icon(op.icon);
        const centerW = relayMeta?.meta.w ?? sw, centerH = relayMeta?.meta.h ?? sh;
        const pivot: [number, number] = [x + centerW / 2, h - bottom - centerH / 2];
        const clipFor = (target: DrawOp, originX: number, originY: number) => this.localClip(target, originX, originY);
        if (op.filters?.length) {
          const filtered = this.renderFilteredAt(op, image, sw, sh, drawX, drawTop, clipFor, pivot, source, density);
          if (filtered) this.compositeSurface(ctx, filtered.canvas, filtered.x, filtered.y, 1, op.blend, density);
          emitMaptexts(after.get(op));
          continue;
        }
        const paint = (canvas: CanvasRenderingContext2D) => {
          this.withParticleClip(canvas, op, () => {
            canvas.globalAlpha = op.alpha;
            this.withPivot(canvas, op.transform, drawX, drawTop, pivot[0], pivot[1], (dx, dy) => {
              if (op.grid) drawTileGrid(canvas, image, dx, dy, sw, sh, op.grid, TILE);
              else canvas.drawImage(image, dx, dy, sw, sh);
            });
            canvas.globalAlpha = 1;
          });
        };
        if (op.blend === 4) drawMultiply(ctx, paint, op.transform ? undefined : [drawX, drawTop, sw, sh], density);
        else {
          ctx.globalCompositeOperation = blendMode(op.blend);
          paint(ctx);
          ctx.globalCompositeOperation = 'source-over';
        }
        emitMaptexts(after.get(op));
      }
      emitMaptexts(tail);
      if (shade?.id === plane) {
        const atlas = sightShadeAtlas();
        for (const { x, y, sx, sy, memory } of shade.cells) {
          const left = shade.x + x, top = h - shade.y - y - TILE;
          if (memory) ctx.drawImage(memory.image, left, top);
          else ctx.drawImage(atlas, sx, sy, TILE, TILE, left, top, TILE, TILE);
        }
      }
      if (density !== UNIT_SCALE) ctx.resetTransform();
      const master = this.masters.get(plane);
      const colors: Matrix[] = [];
      const queueColor = (color: Color) => {
        const matrix = colorMatrix(color);
        if (matrix) colors.push(matrix);
      };
      const flushColors = () => {
        if (!colors.length) return;
        try {
          const data = ctx.getImageData(0, 0, pw, ph);
          applyColorMatrices(data.data, colors);
          ctx.putImageData(data, 0, 0);
        } catch (error) {
          this.warnTaintedGroup(error);
        }
        colors.length = 0;
      };
      if (master?.c) queueColor(master.c);
      const reduceFilters = this.settings.quality.reducePlaneFilters;
      for (const filter of master?.filters ?? []) {
        if (reduceFilters && isCosmeticPlaneFilter(filter.type)) continue;
        if (filter.type === 'color' && filter.color) {
          const value = this.colorValue(filter.color);
          if (value) {
            if (filter.space) {
              flushColors();
              const matrix = colorMatrix(value);
              if (matrix) {
                try {
                  const data = ctx.getImageData(0, 0, pw, ph);
                  applyColorMatrix(data.data, matrix, filter.space);
                  ctx.putImageData(data, 0, 0);
                } catch (error) {
                  this.warnTaintedGroup(error);
                }
              }
            } else {
              queueColor(value);
            }
          }
          continue;
        }
        flushColors();
        if (filter.type === 'displace' || filter.type === 'alpha' || filter.type === 'drop_shadow'
          || filter.type === 'outline' || filter.type === 'bloom') {
          const effect = filter.type === 'alpha' ? { ...filter, flags: (filter.flags ?? 0) & 1 } : filter;
          this.applySpriteFilters(ctx, pw, ph, [effect], source, density);
        }
      }
      flushColors();
      if (master?.a !== undefined && master.a < 255) {
        ctx.globalCompositeOperation = 'destination-in';
        ctx.fillStyle = `rgba(0,0,0,${master.a / 255})`;
        ctx.fillRect(0, 0, pw, ph);
        ctx.globalCompositeOperation = 'source-over';
      }
      if (master?.tr) {
        const transformed = document.createElement('canvas');
        transformed.width = pw; transformed.height = ph;
        const t = transformed.getContext('2d')!;
        if (density !== UNIT_SCALE) t.scale(...density);
        withTransform(t, master.tr, 0, 0, w, h, (x, y) => t.drawImage(canvas!, x, y, w, h));
        ctx.clearRect(0, 0, pw, ph);
        ctx.drawImage(transformed, 0, 0);
      }
      active.delete(plane);
      done.add(plane);
      if (!cyclic && revision !== undefined) this.pipelineRendered.set(plane, revision);
      return canvas;
    };
    let output = this.ctx;
    for (const plane of [...planes.keys()].sort((a, b) => a - b)) {
      const master = this.masters.get(plane);
      if (master?.rt?.startsWith('*')) continue;
      const canvas = render(plane);
      if (!canvas) continue;
      if (output === this.ctx && (canvas.width !== w || canvas.height !== h)) {
        output = this.maptextPresentation();
        output.globalCompositeOperation = 'copy';
        output.drawImage(this.canvas, 0, 0, output.canvas.width, output.canvas.height);
      }
      output.globalCompositeOperation = blendMode(master?.b ?? 0);
      output.drawImage(canvas, 0, 0, output.canvas.width, output.canvas.height);
      output.globalCompositeOperation = 'source-over';
    }
    if (output === this.ctx) this.hideCanvasPresentation();
  }
}

// Debug/automation: ?autologin=Name&locale=zh-Hans&autotopic=observe&autoyes=1
const qs = new URLSearchParams(location.search);
const autoTopic = qs.get('autotopic');
const autoYes = qs.get('autoyes') === '1';
const autoCmd = qs.get('autocmd');
let autoCmdSent = false;

installCustomSelectObserver(document);

await startAuth(() => {
  const rejoin = pendingRejoin();
  if (rejoin) {
    // Back after a server restart or a dropped connection.
    whenWorldOpens(() => {
      autologin(rejoin.locale);
      new Game(rejoin.name, rejoin.locale);
    });
  } else if (qs.get('autologin')) {
    const locale: Locale = qs.get('locale') === 'zh-Hans' ? 'zh-Hans' : 'en';
    whenWorldOpens(() => {
      autologin(locale);
      new Game(qs.get('autologin')!, locale);
    });
  } else {
    const loopbackAuto = resolveLoopbackAutoconnect(location);
    if (loopbackAuto) {
      const keyInput = document.getElementById('key') as HTMLInputElement | null;
      if (keyInput) keyInput.value = loopbackAuto.player;
      whenWorldOpens(() => {
        autologin(loopbackAuto.locale);
        new Game(loopbackAuto.player, loopbackAuto.locale);
      });
    } else {
      login((key, locale) => new Game(key, locale));
    }
  }
}, (key, locale, session) => {
  whenWorldOpens(() => {
    autologin(locale);
    new Game(key, locale, session);
  });
});
