import { hasBeams } from './ultra-pipeline.js';
import { ClipAssets, restoreClip } from './replay-assets.js';
import { decodeReplay, streamReplay, FLAG_POV_SINGLE_VIEW } from './replay-format.js';
import { ReplayPlayer } from './replay-player.js';
import { replayHUD } from './replay-ui.js';
import {
  detectVideoFormats,
  exportReplayClipDmrec,
  exportReplayClipVideo,
  formatClipFilename,
  triggerBlobDownload,
} from './replay-export.js';
import { PovRecorder } from './replay-recorder.js';
import { detectDocumentLocale, replayText } from './replay-i18n.js';
import { normalizeLocale } from './i18n-locales.js';
import type { MovementFrameDecision } from './movement-telemetry.js';
import { reloadGamePage } from './exit-confirmation.js';
import { installCustomSelectObserver } from './custom-select.js';
import { ByondAdOverlay } from './byond-ad-overlay.js';
import { startAuth } from './auth.js';
import {
  backingSize, resolutionFactor, worldBackingSize, worldEffects, protectPresentation, hasNativeWorldSurfaces, reconstructsWorldPixels,
  type MapSize,
} from './graphics-quality.js';
import { serverPath, setServerBase } from './server-path.js';
import { binaryFallback, inflateFrame, rawInflater, socketUrl, SocketDecoder } from './socket.js';
import { ViewRescue, type RescueWire } from './view-rescue.js';
import { ViewQuicSocket, viewQuicOffer } from './view-quic.js';
// dmrun browser client: renders the server's view of the map from DMI sprite
// sheets and relays input. Protocol is JSON over WebSocket (see server/src/net.rs).

import { applyAppearanceColors, applyColorMatrices, applyColorMatrix, colorMatrix, type Color, type Matrix } from './color.js';
import { compose, inversePoint, withTransform, type Transform } from './transform.js';
import {
  RenderRevisions, RenderSurfaceCache, cacheKey, colorListKey, computeOverscanPlanes, drawOpKey, gpuFilterListKey,
  invalidateOpKey, maptextsHash, opSeqsHash, sameDrawOp, sameItems, selectActiveGameColorPlate, filterSources,
  isGameColorPlate, pairedHudTarget, planeContents, spriteBatchKey, transformKey, type RenderNode,
} from './render-cache.js';
import { drawMultiply } from './blend.js';
import {
  BACKGROUND_LAYER, compareDepth, compareDrawOps, orderGroupedDrawOps, SIDE_MAP, sideMapGlideRowDelta, sortDrawOps,
  TOPDOWN_LAYER,
} from './layer.js';
import { drawTileGrid, tileGrid } from './tile-grid.js';
import { alphaMaskOffset } from './mask.js';
import {
  buildFogGrid, freezeSurface, isFullXray, ordinaryEye, SEE_MOBS, SEE_OBJS, SEE_TURFS, sightShadeAtlas,
  sightShadeBlocks, sightShadeCells, sightShadeFades, sightShadeLights, SurfaceMemory, SURFACE_PAGE_TILES,
  xrayRevealsOp, type RememberedSurface,
} from './sight-shade.js';
import { applyBloom, bloomOptions, hasAuthoredBloom } from './filter-bloom.js';
import { applyPoses, applyRows, atomRowMap, ViewAppearances } from './view-delta.js';
import { displaceCanvas, GLCompositor, SoftwareWebGL } from './gl-compositor.js';
import { WebGPUCompositor } from './wgpu-compositor.js';
import { canvasGpuInfo, WebGPUUnavailable, type GpuInfo, type WebGPUStatus } from './gpu-info.js';
import type {
  GPUBackend, GPUFallback, GPUFogSpec, GPUPlane, GPUPlaneFilter, GPUPlaneOperation, GPUSprite, GPUSurface, SurfaceClip,
} from './gpu-types.js';
import { colorMatrixHasOffset, compileGPUFilters, composeColorMatricesIfSafe, filterCanMaterialize, finiteVector, GLPlaneGraph, gpuBlendFallback, isDataPlaneTarget } from './gl-graph.js';
import { GLTextures, type CpuBakedFilter, type GLTextureRegion, type TexturePinToken } from './gl-textures.js';
import { SoundPlayer } from './sound.js';
import { CameraFollow, FrameClock, FramePacer, MapFeedback, PerformanceMeter, reducedMotion, wireBytes } from './game-feel.js';
import {
  loadFonts, maptextDomPosition, maptextRasterPosition, maptextRevision, maptextSurfaceNodes, MaptextLayer,
  type MaptextItem,
} from './maptext.js';
import { appAlphaAnimationEnd, appEffectiveAlpha, appearanceEnd, sample, sampleFilter } from './animate.js';
import { bindAnimation, sameFilters, sameValue, type AnimationBinding } from './scene-animation.js';
import { DevTools } from './devtools.js';
import {
  ParticleEmitter, particleColor, projectParticle, projectParticleCorners, type InterpolatedParticle, type Particle,
  type ParticleSpec,
} from './particles.js';
import { parseParticleCommand } from './particle-command.js';
import {
  autologin, computerId, connection, enterReplay, focusGameControl, login, mapDisplaySize, nameRefused, nameToken,
  onLocaleChange, onPlayerSettingsChange, pendingRejoin, playerSettings, reconnectGame, rendererPreference, reloadClient,
  replacedElsewhere, resolveLoopbackAutoconnect, revealDockedPanel, saveNameToken, serverRebooting, setGameInputMode,
  renderControls, setLocale, showInitialStatusPanel, gameSettingsOpen, setPerformanceSample, setPlayerMetrics, setControlsReader, setSummaryReader, setSkinSidebarWidth, text, trackWorldEntry,
  whenWorldOpens, type CanvasFallbackReason, type Locale, type PlayerSettings, type RendererPreference,
} from './shell.js';
import { $ } from './dom.js';
import {
  DmrbDecoder, isDmrbFrame, type App, type AppearanceFilter, type Atom, type ScreenObj, type ServerMsg, type ViewDelta,
  type ViewMsg,
} from './protocol.js';
import {
  alphaAt, assetRevision, deferredUploadRevision, invalidateSprites, recentDeferredPaths, resourceQuery, blendMode, failedIcon, flatten, flattenState,
  flickDuration, icon, icons, opFrameIndex, PARTICLE_DOT, rawPixels, rawPixelsRevision, requestRawPixels, SceneAtlasPrefetch,
  SpriteTimelines, tint, TILE, type ClipAnchor, type DrawOp, type LoadedIcon, type MaptextOp, type SpritePlayback,
} from './sprites.js';
import {
  computePlaneHitModes, departingViewEdge, glideAt, isSecondaryMapScreenLoc, screenLocUsesEdgeAlignment,
  screenPositions, subMapOps, type PlaneHitMode,
} from './view.js';
import { cacheResourceUrl } from './sanitize.js';
import { parseWinsetParams, skinCommandLines, skinFlag, type Skin } from './skin.js';
import {
  floatingPosition, isDockedBrowserReadyMessage, isDragZonePayload, isIframeDragMovePayload, isIframeDragStartPayload,
  isIframeHotkeyPayload, isIframeWalkMessage, isSubMapSyncPayload,
} from './browse.js';
import {
  canvasSurfaceClip, clipFilteredSurface, drawSubmapFrame, particleSurfaceClip, placeParticleClip, shiftSurfaceClip,
  submapClip, withSurfaceClip,
} from './submap-renderer.js';
import {
  MAX_STEP_INTERVAL_MS, MAX_THROW_GLIDE_TILES, stepGlide, throwGlide, trajectoryGlide, type StepGlide,
} from './movement-glide.js';
import type { SlowFrameStages, SocketReceipt } from './movement-telemetry.js';
import { MapFrameMotion, snapTexel, relativeTexel, viewStepMap } from './map-frame-motion.js';
import { bindChatHistory, bindCommandBar } from './command-panel.js';
import { GameInput, isCompositionKey, macroCommand, mouseButton, screenLoc } from './input.js';
import { normalizeCursorSpec } from './map-cursor.js';

export { mapOverlayControls, controlBox } from './skin.js';

const NO_COLORS: readonly Color[] = [];
const EMPTY_MATRICES: Matrix[] = [];
const EMPTY_MAPTEXTS: readonly MaptextOp[] = [];
const STABLE_SPRITE_SYM = Symbol('stableWorldSprite');
const LEAF_ICON_SYM = Symbol('leafIcon');
const FRAME_CACHE_SYM = Symbol('opFrameCache');
type DmiStateMeta = LoadedIcon['meta']['states'][string];
const dmiStateTimings = new WeakMap<DmiStateMeta, { ends: number[]; duration: number }>();

function dmiStateTiming(st: DmiStateMeta) {
  let timing = dmiStateTimings.get(st);
  if (!timing) {
    const frames = Array.from({ length: st.f }, (_, i) => i);
    if (st.rewind) for (let i = st.f - 2; i > 0; i--) frames.push(i);
    let duration = 0;
    const ends = frames.map(i => duration += (st.delays[i] ?? 1) * 100);
    timing = { ends, duration };
    dmiStateTimings.set(st, timing);
  }
  return timing;
}

/** Earliest `animNow` (ms) at which an animated DMI op can advance to its next frame. */
function nextOpFrameAt(st: DmiStateMeta, op: DrawOp, animNow: number, moving: boolean): number {
  if (st.f <= 1) return Infinity;
  if (st.movement && !op.screen) return moving ? 0 : Infinity;
  const { ends, duration } = dmiStateTiming(st);
  if (duration <= 0) return Infinity;
  const playback = op.playback;
  const start = playback && st.loop ? (playback.start ?? animNow) : (playback?.start ?? 0);
  const elapsed = animNow - start;
  const loops = op.oneShot ? 1 : (st.loop ?? 0);
  if (loops > 0 && elapsed >= duration * loops) return Infinity;
  if (elapsed < 0) return start + ends[0];
  const cycleIndex = Math.floor(elapsed / duration);
  const t = elapsed - cycleIndex * duration;
  let low = 0, high = ends.length - 1;
  while (low < high) {
    const mid = (low + high) >>> 1;
    if (t < ends[mid]) high = mid;
    else low = mid + 1;
  }
  const nextAt = start + cycleIndex * duration + ends[low];
  return nextAt > animNow ? nextAt : animNow;
}
type CachedStableSprite = {
  asset: number; globalAssets: number; deferredRev: number; rawRev: number;
  raw: boolean; image: HTMLImageElement; os: boolean; frame: number;
  state: LoadedIcon['meta']['states'][string]; cols: number; spriteFrame: number;
  colors: readonly Color[]; sprite: GPUSprite;
  pinToken: TexturePinToken | null;
  matrixFinite: boolean;
  transformFinite: boolean;
  cachePlane?: number;
};
interface PlaneDynamicSpriteSlot {
  opIndex: number;
  batchIdx: number;
  op: DrawOp;
  sprite: GPUSprite;
  animated: boolean;
  gliding: boolean;
  boundAnim: boolean;
  image: HTMLImageElement;
  state: DmiStateMeta;
  cols: number;
  width: number;
  height: number;
  spriteFrame: number;
  colors: readonly Color[];
  matrixFinite: boolean;
  transformFinite: boolean;
  pinToken: TexturePinToken | null;
}
type PlaneCacheSegment =
  | {
      kind: 'static-batch';
      batch: Extract<GPUPlaneOperation, { type: 'sprites' }>;
      isAbs: boolean;
      baseXY: Float64Array | null;
      staticChecked: boolean;
      dynamicSlots: PlaneDynamicSpriteSlot[];
    }
  | {
      kind: 'dynamic-range';
      startOpIndex: number;
      endOpIndex: number;
    };
interface CachedPlaneSprites {
  scene: ReturnType<Game['indexScene']>;
  view: ViewMsg | null;
  layoutRev: number;
  ops: readonly DrawOp[];
  cameraDependent: boolean;
  canvasW: number;
  canvasH: number;
  textures: GLTextures;
  opsLen: number;
  os: boolean;
  camX: number;
  camY: number;
  snapCamX: number;
  snapCamY: number;
  originTileX: number;
  originTileY: number;
  eyeId: number | undefined;
  eyeMount: number | undefined;
  hasSteps: boolean;
  hasMaptexts: boolean;
  boundAnimCount: number;
  staticWorldIds: Set<number> | null;
  scaleX: number;
  scaleY: number;
  assets: number;
  deferredRev: number;
  rawRev: number;
  glideIdsVersion: number;
  animationRev: number;
  segments: PlaneCacheSegment[];
  pinTokens: TexturePinToken[];
  pendingRawImages: HTMLImageElement[] | null;
  maptextSlots: ReturnType<Game['maptextSlots']>;
}
const EMPTY_GPU_FILTERS: readonly GPUPlaneFilter[] = [];
const ALPHA_MATRIX_GPU = (alpha: number) => [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, alpha, 0, 0, 0, 0];
const CLAMP_NUM = (v: unknown, min: number, max: number, fallback: number) =>
  typeof v === 'number' && Number.isFinite(v) ? Math.min(max, Math.max(min, v)) : fallback;
const RESOLVE_COLOR_MATRICES = (colors: readonly Color[]): Matrix[] =>
  colors.length ? colors.map(colorMatrix).filter((m): m is Matrix => m !== null) : EMPTY_MATRICES;
type CachedLeafIcon = { revision: number; icon: LoadedIcon; state: LoadedIcon['meta']['states'][string] };
type CachedOpFrame = { stamp: number; frame: number };
type CachedDrawOp = DrawOp & {
  [STABLE_SPRITE_SYM]?: CachedStableSprite;
  [LEAF_ICON_SYM]?: CachedLeafIcon;
  [FRAME_CACHE_SYM]?: CachedOpFrame;
};
const OVERSCAN_TILES = 2;
const OVERSCAN = OVERSCAN_TILES * TILE;

import { InGameShellController, WebGameHostAdapter, type GameWindow } from './ingame-shell.js';

type SurfaceScale = readonly [number, number];
const UNIT_SCALE: SurfaceScale = [1, 1];

class ProtocolError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'ProtocolError';
  }
}

const WEBGPU_STARTUP_GRACE_MS = 500;

function isCosmeticPlaneFilter(type: string | undefined): boolean {
  return type === 'blur' || type === 'bloom' || type === 'drop_shadow'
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

class Game extends InGameShellController {
  protected readonly mode = 'ingame';
  protected get animatePrompts() { return this.settings.display.interfaceMotion && !reducedMotion(); }
  protected get connected() { return this.ws?.readyState === WebSocket.OPEN; }
  protected get muted() { return this.settings.audio.muted; }
  protected get fullscreen() { return !!document.fullscreenElement; }
  protected canSendLine() { return this.connected; }
  protected releaseFrameWalk(frame:HTMLIFrameElement) { this.input?.setFrameWalk(frame,false); }
  protected focusPanelControl(id:'view'|'cmd') { focusGameControl(id); }
  focusMap() { focusGameControl('view'); }
  setSidebarWidth(width:number) { setSkinSidebarWidth(width); this.fitCanvas(); }
  setSidebarCollapsed(closed:boolean) { if (!closed) revealDockedPanel('chat'); }
  protected submapMoving(id: number, now: number, mapId?: string) {
    return super.submapMoving(id, now, mapId) || this.isAtomMoving(id, now);
  }
  protected submapTiming() {
    return {
      tickMs: Math.max(1, (this.view?.tl ?? 0.5) * 100),
      authorityTime: this.view?.wt !== undefined ? this.view.wt * 100 : undefined,
    };
  }
  protected wantsMapContextMenu(e: MouseEvent) {
    return !this.bridge && this.popupMenusEnabled && (e.shiftKey || !skinFlag(this.skinWinget('map', 'right-click'), false));
  }
  protected sendSubmapMouse(msg: import('./native-bridge.js').SubmapMouseMsg) {
    if (msg.kind === 'context_menu') {
      this.send({ t: 'context_menu', request: this.verbMenu.begin(), id: msg.id, x: msg.x ?? 0, y: msg.y ?? 0 });
      return;
    }
    const { t: _t, kind, ...rest } = msg;
    this.send({ t: kind, ...rest });
  }
  protected paintSubmap: NonNullable<InGameShellController['paintSubmap']> = (ctx, ops, frames, subAnchors, x0, y1) => {
        const frameOf = new Map(frames.map((frame) => [frame.op, frame]));
        const place = (op: DrawOp, _sw: number, sh: number): [number, number] => {
          const frame = frameOf.get(op);
          const fx = frame ? frame.x : (op.abs?.[0] ?? 0) + op.px;
          const fy = frame ? frame.y : (op.abs?.[1] ?? 0) + op.py;
          return [fx - x0, y1 - fy - sh];
        };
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
  };

  private flicks = new Map<number, { icon: string; state: string; kind: 'state' | 'icon'; playback: SpritePlayback; queued: number }>();
  private spriteTimelines = new SpriteTimelines();
  private lastAnimationSample: number | null = null;
  private emitters = new Map<string, ParticleEmitter>();
  private particleSlots = new Map<ParticleEmitter, ParticleSlotBinding[]>();
  private subMapEmitters = new Set<ParticleEmitter>();
  private dirtyParticleEmitters = new Set<ParticleEmitter>();
  private particleAssetRevision = -1;
  private hasEdgeAlignedScreen = false;
  private edgeScreenAssetRevision = -1;
  replayMode = false;
  private _replayRate = 0;
  private replayAnimTime = 0;
  private replayAnimLastNow: number | null = null;
  private replayAnimRateDirty = false;
  private replayAnimWtSync: number | null = null;
  private replayAnimLastWt: number | null = null;
  /** Earliest `animNow` (ms) at which any `animatedOps` entry can advance to its next DMI frame. */
  nextDmiFrameAt = -Infinity;
  private lastAnimScanNow = -Infinity;
  /** Diagnostic counter incremented only when `draw()` actually scans `animatedOps`. */
  animatedOpScans = 0;
  get replayRate(): number { return this._replayRate; }
  set replayRate(next: number) {
    const rate = Number.isFinite(next) && next > 0 ? next : 0;
    if (rate === this._replayRate) return;
    const prev = this._replayRate;
    this._replayRate = rate;
    if (this.replayMode) {
      this.replayAnimRateDirty = true;
      this.nextDmiFrameAt = -Infinity;
      if (this.clock) {
        const refNow = this.frameNow || performance.now();
        if (prev === 0 && rate > 0) {
          this.clock = { wt: this.clock.wt, at: refNow };
        } else if (prev > 0) {
          const wt = this.clock.wt + Math.max(0, refNow - this.clock.at) / 100 * prev;
          this.clock = { wt, at: refNow };
        }
      }
      this.requestDraw();
    }
  }
  private peekAnimClock(now: number): number {
    if (!this.replayMode) return now;
    if (this.replayAnimWtSync !== null) return this.replayAnimWtSync;
    if (this.replayAnimLastNow === null) return this.clock ? this.clock.wt * 100 : now;
    if (this.replayAnimRateDirty || this._replayRate === 0) return this.replayAnimTime;
    return this.replayAnimTime + Math.max(0, now - this.replayAnimLastNow) * this._replayRate;
  }
  private sampleAnimClock(now: number): number {
    if (!this.replayMode) return now;
    if (this.replayAnimWtSync !== null) {
      this.replayAnimTime = this.replayAnimWtSync;
      this.replayAnimWtSync = null;
      this.replayAnimLastNow = now;
      this.replayAnimRateDirty = false;
      if (this.clock) this.clock = { wt: this.clock.wt, at: now };
      return this.replayAnimTime;
    }
    if (this.replayAnimLastNow === null) {
      this.replayAnimTime = this.clock ? this.clock.wt * 100 : now;
      this.replayAnimLastNow = now;
      this.replayAnimRateDirty = false;
      return this.replayAnimTime;
    }
    if (this.replayAnimRateDirty) {
      this.replayAnimLastNow = now;
      this.replayAnimRateDirty = false;
      if (this.clock) this.clock = { wt: this.clock.wt, at: now };
      return this.replayAnimTime;
    }
    if (this._replayRate > 0) {
      const dt = Math.max(0, now - this.replayAnimLastNow);
      this.replayAnimTime += dt * this._replayRate;
    }
    this.replayAnimLastNow = now;
    return this.replayAnimTime;
  }
  ws!: WebSocket;
  private recorder?:PovRecorder;
  view: ViewMsg | null = null;
  private atlasPrefetch = new SceneAtlasPrefetch();
  private lastWalkingStep = -Infinity;

  private walking(now: number): boolean {
    return this.input?.walking || now < this.lastWalkingStep + Math.max(120, (this.view?.tl ?? 1) * 200);
  }
  canvas = $<HTMLCanvasElement>('view');
  ctx = this.canvas.getContext('2d')!;
  out = $<HTMLDivElement>('out');
  protected readonly appendChat = bindChatHistory(this.out);
  /** Sprites of the current view, in draw order. */
  ops: DrawOp[] = [];
  private mouseOps: DrawOp[] = [];
  private pendingMouseOps: {
    ops: DrawOp[];
    hitBoxes: DrawOp[];
    opOrder: ReadonlyMap<DrawOp, number>;
    previous?: readonly DrawOp[];
    previousOrder?: ReadonlyMap<DrawOp, number>;
  } | null = null;
  private pendingMouseOpsSentinel: DrawOp[] | null = null;
  private painted = false;
  private priorPick?: {
    ops?: DrawOp[]; resolveOps?: () => DrawOp[];
    masters: Map<number, App>; planeHitModes: Map<number, PlaneHitMode>; groups: Map<number, DrawOp>; view: ViewMsg;
    glides: Map<number, StepGlide>; camera: [number, number]; phase: [number, number]; now: number;
  };
  private pickGroups = new Map<number, DrawOp>();
  private planeHitModes = new Map<number, PlaneHitMode>();
  readonly replayAudio = new Map<string,string>();
  sounds = new SoundPlayer((file) => this.replayAudio.get(file) ?? serverPath(`/rsc/${file.split('/').map(encodeURIComponent).join('/')}${resourceQuery(file)}`),
    {onAcousticPulse:p => this.acousticHud.pulse(p)});
  /** Secondary map controls (BYOND `type=map`, e.g. tgui's character preview), by id. */
  /** Sprites of screen objects placed on secondary maps ("id:x,y"), by lowercased map id. */
  masters = new Map<number, App>();
  planeCanvas = document.createElement('canvas');
  pipelineCanvases = new Map<number, HTMLCanvasElement>();
  pipelineRevisions = new RenderRevisions();
  pipelineRendered = new Map<number, number>();
  pipelineTinted = new RenderSurfaceCache<HTMLCanvasElement>(32 * 1024 * 1024);
  pipelineSprites = new RenderSurfaceCache<{ canvas: HTMLCanvasElement; x: number; y: number }>(64 * 1024 * 1024);
  lastPipelineOps: DrawOp[] | null = null;
  private animatedOps: DrawOp[] = [];
  private animatedOpIndex = new Map<DrawOp, number>();
  private lastAnimOps: DrawOp[] | null = null;
  private lastAnimAssetRev = -1;
  private lastAnimGlobalAssets = -1;
  private opFrameScannedAt = -Infinity;
  private opFrameScannedAnimNow = -Infinity;
  /** The legacy info panel tab the player picked. */
  /** The server clock (world.time at `at`) and when the view's animations end. */
  clock: { wt: number; at: number } | null = null;
  animEnd = -Infinity;
  private structuralAnimationEnd = -Infinity;
  private bindings: AnimationBinding[] = [];
  private boundAnimOps = new Set<DrawOp>();
  private boundAnimPlanes = new Map<number, number>();
  private particlePlanes = new Set<number>();
  private dirtyPlanes = new Set<number>();
  private animationRevisions = new Map<number, number>();
  private stableSpriteFrame = 0;
  private opFrameStamp = 0;
  private nextStaticGroupId = 0;
  private leafColors = new WeakMap<Color[], { matrix?: Matrix; needsRaw: boolean; finite: boolean }>();
  private staticRows = new WeakMap<Atom, {
    revision: number; sequence: number; count: number; ops: DrawOp[]; noMouseOps?: DrawOp[]; hits: DrawOp[]; texts: MaptextOp[]; relocatable: boolean; sideMap: boolean; inheritedAlpha: number;
  }>();
  private screenRows = new WeakMap<ViewMsg['screen'][number], {
    rx: number; ry: number; pipeline: ViewMsg['pipeline']; iconW: number; iconH: number;
    positions: [number, number][]; rows: Atom[]; grid: [number, number] | null;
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
  private moveSeq = 0;
  private rasterScale: [number, number] = [1,1];
  private snapPixel(value: number, axis: number) {
    const scale = this.rasterScale[axis];
    return snapTexel(value,scale);
  }

  private pose(id: number, now: number, scene?: Game['priorPick']): [number,number] {
    return glideAt((scene?.glides ?? this.glides).get(id), now);
  }

  private updateListener(v: ViewMsg | undefined, _now: number) {
    const options = this.settings.gameplay;
    this.sounds.setView(options.spatialAcoustics ? v : undefined, options.occlusionStrength);
  }

  private nextMoveSeq() {
    this.lastWalkingStep = performance.now();
    this.moveSeq = (this.moveSeq + 1) >>> 0;
    if (this.moveSeq === 0) this.moveSeq = 1;
    return this.moveSeq;
  }

  /** Non-zero SIDE_MAP glide row deltas baked into the current `this.ops` layout. */
  private glideSideRows = new Map<number, number>();
  // Resolved views are immutable. Reuse the previous step's position index
  // rather than rebuilding both sides of every adjacent movement.
  private readonly glideRows = new WeakMap<ViewMsg, { synthesizeEye: boolean; rows: ReadonlyMap<number, Atom> }>();
  private readonly lightsKeyCache = new WeakMap<ViewMsg, string>();

  private viewLightsBaseKey(v: ViewMsg | undefined): string {
    if (!v?.lights?.length) return '';
    let key = this.lightsKeyCache.get(v);
    if (key !== undefined) return key;
    const parts: string[] = [];
    for (const l of v.lights) parts.push(l.join(','));
    key = parts.join(';');
    this.lightsKeyCache.set(v, key);
    return key;
  }

  private resolveFrameLights(v: ViewMsg | undefined, now: number): { lights?: import('./protocol.js').VisibleLight[]; key: string } {
    if (!v?.lights?.length) return { lights: v?.lights, key: '' };
    const baseKey = this.viewLightsBaseKey(v);
    if (!this.glides.size) return { lights: v.lights, key: baseKey };
    const eyeId = v.eyeId ?? v.mobId;
    const rows = atomRowMap(v.atoms);
    const movers: { cx: number; cy: number; gx: number; gy: number; isEye: boolean }[] = [];
    for (const [id, g] of this.glides) {
      const row = rows.get(id);
      if (!row || row[3] === 0 || row[7] !== undefined) continue;
      const [gx, gy] = glideAt(g, now);
      if (Math.abs(gx) <= 1e-3 && Math.abs(gy) <= 1e-3) continue;
      const step = (eyeId === id ? v.eyeStep : undefined) ?? row[5].step;
      movers.push({
        cx: (row[1] - 1) * TILE + 16 + (step?.[0] ?? 0),
        cy: (row[2] - 1) * TILE + 16 + (step?.[1] ?? 0),
        gx, gy, isEye: eyeId === id,
      });
    }
    if (!movers.length) return { lights: v.lights, key: baseKey };
    let shifted: import('./protocol.js').VisibleLight[] | undefined;
    const deltaParts: string[] = [];
    for (let i = 0; i < v.lights.length; i++) {
      const l = v.lights[i];
      let best: { d2: number; gx: number; gy: number } | undefined;
      for (const m of movers) {
        const dx = Math.abs(l[0] - m.cx), dy = Math.abs(l[1] - m.cy);
        if (dx <= 16 && dy <= 16) {
          const d2 = dx * dx + dy * dy - (m.isEye ? 4 : 0);
          if (!best || d2 < best.d2) best = { d2, gx: m.gx, gy: m.gy };
        }
      }
      if (best) {
        shifted ??= v.lights.slice();
        const nx = Math.round((l[0] + best.gx) * 4) / 4;
        const ny = Math.round((l[1] + best.gy) * 4) / 4;
        shifted[i] = [nx, ny, l[2], l[3], l[4], l[5], l[6], l[7], l[8]];
        deltaParts.push(`${i}:${nx},${ny}`);
      }
    }
    return shifted ? { lights: shifted, key: `${baseKey}@${deltaParts.join(';')}` } : { lights: v.lights, key: baseKey };
  }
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
  private fogGridPixels?: Uint8Array;
  private fogGridKey = '';
  /** The object under the pointer (MouseEntered/MouseExited/MouseMove). */
  private hovered = 0;
  private lastMoveSent?: [number, number, number, number | undefined, number | undefined];
  private lastMoveSendMs = -Infinity;
  private pendingMoveFlushAt = Infinity;
  private pendingMovePayload?: {
    msg: { t: 'mouse_move'; id: number; ix: number; iy: number; vx?: number; vy?: number; shift: boolean; ctrl: boolean; alt: boolean; sl: string };
    sent: [number, number, number, number | undefined, number | undefined];
  };
  private hoverPoint?: Pick<MouseEvent, 'clientX' | 'clientY' | 'shiftKey' | 'ctrlKey' | 'altKey'>;
  private hoverGeometryChanged = false;
  private hoverPending = false;
  private canvasRect: DOMRect | null = null;
  private canvasRectGetter: (() => DOMRect) | null = null;
  private lastAutoHoverAt = -Infinity;
  private performanceMeterActive = false;
  private lastDustTick = -1;
  private rafPending = false;
  private idleWakeTimer?: ReturnType<typeof setTimeout>;
  private pulseActiveUntil = -Infinity;
  private sceneHasLoadingIcons = false;
  private gpuSlowStreak = 0;
  private gpuFastStreak = 0;
  private gpuAdaptiveFast = false;
  private lastGpuFrameAt = -Infinity;
  private lastFrameRendered = false;
  private lastFrameBackpressure = false;
  private lastDeferredRevision = -1;
  private maptextsReadyList?: readonly MaptextOp[];
  private maptextsReadyRev = -1;
  private maptextsReadyScale = -1;
  private readonly maptextReqScratch = { html: '', w: 0, h: 0 };
  private layoutDirty = false;
  private softwareFallbackNotified = false;
  private softwareFallbackToast?: HTMLElement;
  private softwareFallbackUnlisten?: () => void;
  lastPipelineAssets = -1;
  private frameIndices = new Int32Array(0);
  /** Unsupported sprite-filter types already reported to the console. */
  private warnedSpriteFilters = new Set<string>();
  private warnedMaptextTaint = false;
  private gpu: GPUBackend | null = null;
  private activeGpuInfo?: GpuInfo;
  private readonly search = new URLSearchParams(location.search);
  private readonly localLighting = this.search.get('localLighting') !== '0';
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
  private planeInputs = new Map<number, {
    layoutRev: number; ops: readonly DrawOp[]; opsLen: number; assets: number; deferredRev: number; glideIdsVersion: number;
    spriteRevision: number; texts: readonly MaptextOp[];
    rawSources: string[]; iconSources: string[]; resolvedSources: string[];
    targets: ReadonlyMap<string, number>; spriteTargets: ReadonlyMap<string, DrawOp>;
    masterFilters: readonly AppearanceFilter[] | undefined;
    eyeId: number | undefined; mobId: number | undefined;
    icons: Map<string, RenderNode>;
    iconPaths: Set<string>; positionedIdx: number[]; positionedOps: DrawOp[]; animatedIdx: number[];
    animOpsRef: readonly DrawOp[] | null; animatedSlot: Int32Array;
  }>();
  private planeSpriteCache = new Map<number, CachedPlaneSprites>();
  /** Diagnostic counters for per-plane incremental GPUSprite[] caching. */
  planeSpriteCacheHits = 0;
  planeSpriteCacheBuilds = 0;
  private readonly boxScratch: [number, number] = [0, 0];
  private readonly posKeyScratch: number[] = [];
  private readonly gpuPlanesScratch = new Map<number, GPUPlane>();
  private readonly gpuDataInputsScratch = new Set<string>();
  private readonly gpuGameColorInputsScratch = new Set<string>();
  private readonly gpuInactiveGameInputsScratch = new Set<string>();
  private readonly gpuMastersWithGameRelayScratch = new Set<number>();
  private readonly gpuSpriteImagesScratch = new Map<string, { region: GLTextureRegion; width: number; height: number } | null>();
  private readonly gpuSynthOffsetsScratch = new Map<string, [number, number]>();
  private readonly gpuCheckedBatchesScratch = new Set<GPUPlaneOperation>();
  private readonly gpuDeferredMasksScratch = new Set<number>();
  private readonly gpuDynOutScratch: GPUPlaneOperation[] = [];
  private lastSightShadeStr?: string;
  private sightShadeStrId = 0;
  private lastSightOpaqueStr?: string;
  private sightOpaqueStrId = 0;
  private lastSightSolidStr?: string;
  private sightSolidStrId = 0;
  private nextLayoutRevision = 0;
  private spriteTargetInputs = new WeakMap<DrawOp, {
    scene: ReturnType<Game['indexScene']>; assets: number; deferredRev: number; members: DrawOp[]; texts: MaptextOp[];
    planes: Set<number>; sources: string[]; icons: Map<string, RenderNode>; iconPaths: Set<string>;
    animation: number; key: string; animated: DrawOp[];
  }>();
  private gpuLayout?: { scene: ReturnType<Game['indexScene']>; planes: Map<number, {
    master: App | undefined; masterKey: string; textsHash: string; seqH1: number; seqH2: number;
    hasTexts: boolean; ops: readonly DrawOp[]; revision: number;
  }> };
  private layoutSeq = 0;
  private lastHoverLayoutSeq = -1;
  private cachedPhysicalRelay?: { scene: ReturnType<Game['indexScene']>; key: string; op: DrawOp | undefined };
  private masterAnimVersion = 0;
  private presentationSize = { width: 1, height: 1 };
  private presentationDpr = 1;
  private canvasPresentation?: HTMLCanvasElement;
  private canvasLogicalSizes = new WeakMap<HTMLCanvasElement, MapSize>();
  private gpuSize = '';
  private gpuDisabled: false | 'software_webgl' | 'gpu_unavailable' | 'render_error' = false;
  /** Active key bindings. GameInput retains this map across skin changes. */
  /** Mouse position over the map, in pixels (for [[map.mouse-pos]]). */
  mouse: [number, number] = [0, 0];
  private input!: GameInput;
  private pendingPings = new Map<number, number>();
  private lastPongAt: number | null = null;
  mousePress: { button: 'left' | 'right' | 'middle'; trackButtons: boolean; x: number; y: number; lx: number; ly: number; downAt: number; dragging: boolean; previewReady: boolean; pointerId: number; lastDragId: number | undefined; lastDragAt: number; readonly source: ReturnType<Game['hit']> } | null = null;
  private dragPreview?: { ghost: HTMLCanvasElement; offsetX: number; offsetY: number };
  private hasCustomMapCursor = false;
  private dragGhostEnabled = true;
  devtools: DevTools;
  suppressClick = false;
  suppressDblClick = false;
  /** Skin browser controls over the map, by id. */
  /** is-visible of skin controls, kept even before their window exists. */
  /** Messages wait until the skin is known: it decides where windows go. */
  private pending: ServerMsg[] | null = [];
  private bridge = false;
  private popupMenusEnabled = true;


  private readonly playerKey: string;
  private readonly byondAdOverlay: ByondAdOverlay;

  viewRescue?: ViewRescue;
  onFrameRendered?: (canvas: HTMLCanvasElement) => void;

  getOutputCanvas(): HTMLCanvasElement {
    return this.canvas.dataset.renderer && this.canvas.dataset.renderer !== 'canvas' && this.gpu
      ? this.gpu.canvas
      : this.canvasPresentation?.style.display === 'block'
        ? this.canvasPresentation
        : this.canvas;
  }

  forceRedraw(): void {
    this.lastPipelineOps = null;
    this.nextDmiFrameAt = -Infinity;
  }

  constructor(key: string, locale: string, session?: string, replay=false) {
    super(new WebGameHostAdapter(document, msg => this.send(msg)));
    this.replayMode = replay;
    this.playerKey = key;
    this.byondAdOverlay = new ByondAdOverlay({
      doc: document,
      getLocale: () => document.documentElement.lang || locale || 'en',
      onAdDone: () => this.send({ t: 'byond_ad_done', type: 'byond_ad_done' }),
      onOpenExternal: (url) => { window.open(url, '_blank', 'noopener,noreferrer'); },
    });
    this.dragGhostEnabled = this.settings.display.dragGhost !== false;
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
    const endpoint = socketUrl(location.href, session ? location.port : wsPort, new URLSearchParams());
    const viewMode = explicitView !== 'full' && binaryFallback(endpoint) ? 'delta' : explicitView === 'delta' || explicitView === 'full'
      ? explicitView
      : explicitView === 'bin' || explicitView === 'binary'
        ? 'bin'
        : (this.settings.display.preferBinaryView ? 'bin' : 'delta');
    const params = new URLSearchParams({ key, locale, token: nameToken(key), cid: computerId(), view: viewMode, appearances: 'cache', order: 'runs', layers: 'cache' });
    params.set('ext2', '1');
    if (viewMode === 'bin') params.set('view_fallback', 'delta');
    if (search.get('edge') !== 'off') params.set('edge', 'guard');
    if (search.get('sight') !== 'off') {
      params.set('sight', 'shade');
      params.set('sight_turf', '1');
    }
    if (search.get('poses') !== '0') params.set('poses', '1');
    if (!replay) try {
      const resume = sessionStorage.getItem('dmrun-resume');
      if (resume) { params.set('resume', resume); sessionStorage.removeItem('dmrun-resume'); }
    } catch { /* Session storage can be unavailable. */ }
    if (session) {
      params.delete('token');
      params.delete('key');
      params.set('session', session);
    }
    const primaryPort = session ? location.port : wsPort;
    const explicitQuic = port && /^\d{1,5}$/.test(port) && +port > 0 && +port <= 65535
      ? viewQuicOffer(`https://${location.hostname}:${port}/dmrun-view-quic`, loopback ? search.get('viewQuicPin') : undefined)
      : undefined;
    const supportsQuic = typeof globalThis.WebTransport === 'function';
    const quicDisabled = search.get('quic') === '0' || search.get('viewQuic') === '0';
    const negotiatedQuic = supportsQuic && !quicDisabled;
    let quic = explicitQuic;
    const unsubscribe = onPlayerSettingsChange(settings => this.applySettings(settings));
    if (!replay) this.installRecorder();
    const connect = (previous?: number) => {
      if (previous !== undefined) {
        params.delete('resume');
        params.set('rejoin_from',String(previous));
        params.set('locale',$<HTMLSelectElement>('live-locale').value || locale);
        if (!session) params.set('token',nameToken(key));
        this.input.resetRound();
        this.pending = [];
        this.skinRevision = 0;
        quic = explicitQuic;
      }
      const inflate = search.get('compress') === 'off' ? undefined : rawInflater();
      if (inflate) params.set('compress', 'deflate');
      else params.delete('compress');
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
      const socket = this.ws = new WebSocket(socketUrl(location.href, primaryPort, params).href);
      let retired = false;
      if (previous !== undefined) void this.loadSkin();
      this.ws.binaryType = 'arraybuffer';
      const appearances = new ViewAppearances();
      const dmrb = new DmrbDecoder();
      const trackEntry = trackWorldEntry(key);
      const handshakeTimeout = setTimeout(() => {
        if (this.ws.readyState === WebSocket.CONNECTING) this.ws.close();
      }, 30_000);
      type Arrival = { at: number; trace?: SocketReceipt };
      const deliver = (m: ServerMsg, bytes: number, receipt?: Arrival, textReadyAt = 0, rescued = false, binary = false) => {
        if (retired) return;
        if (m.t === 'view' || m.t === 'view_delta') {
          if (receipt?.trace) this.devtools.movement?.viewTextReady(m, receipt.trace, textReadyAt);
          if (rescued) this.devtools.movement?.viewRescued(m);
          // The server serializes the Q4 pair unchanged in JSON. DMRB's
          // cursor has already converted it to fractional map pixels.
          if (!binary && m.eyeStepFrac) m.eyeStepFrac=[m.eyeStepFrac[0]/16,m.eyeStepFrac[1]/16];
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
        if (m.t === 'byond_ad') {
          this.byondAdOverlay.handleEvent(m);
          return;
        }
        if (m.t === 'denied' || m.t === 'reboot' || m.t === 'replaced') {
          this.byondAdOverlay.hide();
          this.panelKeys.reset();
        }
        if (m.t === 'denied' && m.reason === 'session_expired' && session) { reloadGamePage(); return; }
        if (m.t === 'denied') { nameRefused(key, m.reason, m.message); return; }
        if (m.t === 'reboot') {
          if (serverRebooting(m,connect)) {
            retired = true;
            clearInterval(pingTimer);
            clearTimeout(handshakeTimeout);
            this.viewRescue?.close();
            socket.close();
            this.discardRound();
          }
          return;
        }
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
      let retryDelta = false;
      const failed = (err?: unknown) => {
        if (retired) return;
        if (err !== undefined) console.error('[dmrun] closing WebSocket on protocol error:', err);
        this.ws.close(4002, 'Invalid game message');
      };
      const runOrdered = (fn: () => void) => {
        if (retired || retryDelta) return;
        try { fn(); } catch (err) { failed(err); }
      };
      const receive = (text: string, bytes: number, receipt?: Arrival) => {
        const textReadyAt = receipt?.trace?.compressed ? performance.now() : 0;
        const rawPacket = JSON.parse(text) as Record<string, unknown>;
        if (typeof rawPacket.t !== 'string' && typeof rawPacket.type === 'string') {
          rawPacket.t = rawPacket.type;
        }
        const packet = rawPacket as unknown as RescueWire;
        if (packet.t === 'rescue_capable') {
          if (supportsQuic && !quicDisabled && packet.quic && typeof packet.quic.url === 'string') {
            quic = explicitQuic ?? viewQuicOffer(packet.quic.url, packet.quic.pin);
          }
          if (this.viewRescue) {
            this.viewRescue.capable = true;
            this.viewRescue.proactive = !!quic;
            if (quic) this.viewRescue.pairOnJoin();
          }
          return;
        }
        if (packet.t === 'rescue_offer') {
          this.viewRescue?.offer(packet.ticket, session ?? '', (m, bytes) => deliver(m.t === 'binary' ? dmrb.decode(m.data, inflateFrame) : m, bytes, undefined, 0, true, m.t==='binary'));
          return;
        }
        if (packet.t === 'rescue_packet') {
          const message = this.viewRescue?.primary(packet, performance.now());
          if (message && message.t !== 'binary') deliver(message, bytes, receipt, textReadyAt);
          return;
        }
        deliver(packet, bytes, receipt, textReadyAt);
      };
      const receiveBinary = (data: Uint8Array, bytes: number, receipt?: Arrival) => {
        if (retired || retryDelta) return;
        let view: ViewMsg | ViewDelta;
        try {
          if (this.viewRescue && !this.viewRescue.primaryBinary(data, performance.now())) return;
          view = dmrb.decode(data, inflateFrame);
        } catch (err) {
          if (viewMode !== 'bin' || !binaryFallback(endpoint, true)) { failed(err); return; }
          retryDelta = true;
          console.warn('[dmrun] DMRB decode failed, reconnecting with delta views', err);
          this.ws.close(4001, 'Retry delta views');
          return;
        }
        try { deliver(view, bytes, receipt, receipt?.trace?.compressed ? performance.now() : 0, false, true); }
        catch (err) { failed(err); }
      };
      this.ws.onmessage = e => {
        if (retired) return;
        const movement = this.devtools.movement;
        // Capture the callback boundary even when tracing is off. Ordered
        // decompression and preceding view layout are not part of ping RTT.
        const at = performance.now();
        const receipt: Arrival = { at, trace: movement && !document.hidden
          ? movement.socketCallback(at, typeof e.data !== 'string') : undefined };
        const measureBytes = ((this.settings.display.performanceHud || gameSettingsOpen()) && !document.hidden)
          || this.devtools.isTelemetryOpen;
        const bytes = typeof e.data === 'string'
          ? (measureBytes ? wireBytes(e.data) : e.data.length)
          : (e.data as ArrayBuffer).byteLength;
        if ((this.settings.display.performanceHud || gameSettingsOpen()) && !document.hidden) this.performanceMeter.receive(bytes);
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
      let pingTimer: number | undefined;
      let pingId = 0;
      this.ws.onclose = async () => {
        if (decoder) await decoder.finish().catch(failed);
        if (retired) return;
        this.panelKeys.reset();
        this.byondAdOverlay.hide();
        this.viewRescue?.close();
        for (const w of this.windows.values()) w.box.classList.remove('overlay-blur');
        this.verbMenu.close();
        clearTimeout(handshakeTimeout);
        clearInterval(pingTimer);
        this.pendingPings.clear();
        this.pending = null;
        this.sounds.play({ file: '' });
        for (const w of this.windows.values()) this.postToWindowFrame(w, { dmrunMuted: true });
        this.devtools.setNetworkRtt(null);
        this.cancelMousePress(false);
        this.suppressClick = false;
        this.suppressDblClick = false;
        this.input.dispose();
        this.hasCustomMapCursor = false;
        void this.mapCursor.set(null);
        unsubscribe();
        if (retryDelta) reconnectGame(key);
        else connection(key, 'disconnected');
      };
      this.ws.onopen = () => {
        if (retired) return;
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
    };
    if (!replay) connect();
    this.devtools = this.installInspector(() => {
      this.ensureLayout();
      return {
        ops: this.ops, masters: this.masters, map: this.canvas, preference: this.gpuMode, webgpu: this.webgpuStatus, gpuMs: this.gpu?.lastGpuMs,
        localLightingBytes: this.localLighting ? this.gpu?.localLightingBytes ?? 0 : undefined,
        output: this.canvas.dataset.renderer && this.canvas.dataset.renderer !== 'canvas' && this.gpu
          ? this.gpu.canvas : this.canvasPresentation?.style.display === 'block' ? this.canvasPresentation : this.canvas,
      };
    }, (negotiatedQuic || requestedPort) ? () => quic && this.viewRescue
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
    setControlsReader(() => ({
      macros: this.macros,
      popup: this.bridge || !this.popupMenusEnabled ? 'off' : skinFlag(this.skinWinget('map', 'right-click'), false) ? 'shift' : 'click',
    }));
    setSummaryReader(() => ({
      renderer: this.canvas.dataset.renderer,
      requested: this.gpuMode,
      fallback: this.canvasFallback,
      audio: this.sounds.outputState,
      quic: this.viewRescue ? 'QUIC ' + this.viewRescue.quicStatus().state + ' · ' + this.viewRescue.quicStatus().repairedViews : undefined,
    }));
    // Debugging from the console or automation: the running game.
    (window as unknown as { dmrun: Game }).dmrun = this;
    $<HTMLSelectElement>('live-locale').value = locale;
    if (!replay) void this.loadSkin();
    const observeStage = new ResizeObserver(() => this.fitCanvas());
    observeStage.observe($('stage'));
    observeStage.observe(this.canvas);
    window.addEventListener('scroll', () => { this.canvasRect = null; }, { passive: true, capture: true });
    const observeToolbar = new ResizeObserver(() => this.fitWindows());
    observeToolbar.observe($('side-head'));
    observeToolbar.observe($('side-tabs'));
    this.requestDraw();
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
      for (const w of this.windows.values()) this.postToWindowFrame(w, { dmrunMuted: settings.audio.muted });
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
    this.setDragGhostEnabled(settings.display.dragGhost !== false);
    this.updateListener(this.view ?? undefined, performance.now());
    if (rescale) this.fitCanvas();
    this.requestDraw();
  }

  protected fontsReady = () => {
    // The maptext revision redraws the scene even when there is no new view.
    this.hoverGeometryChanged = true;
    this.syncTooltipFonts();
    this.requestDraw();
  };

  async loadSkin(rev = 0) {
    const socket = this.ws;
    if (rev < this.skinRevision) return;
    this.skinRevision = rev;
    try {
      const response = await fetch(serverPath(rev ? `/skin?v=${rev}` : '/skin'), { cache: 'no-cache' });
      if (!response.ok) throw new Error(`skin HTTP ${response.status}`);
      const skin = await response.json() as Skin;
      if (this.ws !== socket) return;
      if (this.skinRevision === rev && (this.pending || rev)) this.installSkin(skin);
    } catch (error) {
      console.warn('skin unavailable', error);
    }
    if (this.ws === socket) this.flushPending();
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

  send(msg: object) {
    if (!this.replayMode && this.ws?.readyState === WebSocket.OPEN) this.ws.send(JSON.stringify(msg));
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
    return cacheKey(a) === cacheKey(b);
  }

  private autoSaveReplay?: () => Promise<void>;

  private installRecorder() {
    let assets:ClipAssets | undefined;
    let saving=false;
    let fullSession=false;
    const isAutoSave = () => {
      try { return localStorage.getItem('dmrun-pov-autosave') === '1'; } catch { return false; }
    };
    const configure=(enabled:boolean, full=isAutoSave())=>{
      fullSession = full;
      // Full-session auto-save gets a 128 MiB budget with no 3-minute trim; rolling clips stay compact (32 MiB / 3 min).
      assets=enabled ? new ClipAssets(full ? 8<<20 : 4<<20) : undefined;
      this.sounds.onResource=assets?.receive;
      this.recorder=enabled
        ? new PovRecorder(full ? 120<<20 : 28<<20, full ? Number.POSITIVE_INFINITY : 180_000)
        : undefined;
    };
    try {
      const auto = isAutoSave();
      if (auto || localStorage.getItem('dmrun-pov')==='1') configure(true, auto);
    } catch {}
    const saveRecorder=async (rec: PovRecorder | undefined, recAssets: ClipAssets | undefined, prefix='dmrun', silentIfEmpty=false)=>{
      if (saving) return;
      if (silentIfEmpty && !rec?.hasView) return;
      saving=true;
      try {
        if (!rec) throw Error(replayText(detectDocumentLocale(document), 'enablePovFirst'));
        const url=URL.createObjectURL(new Blob([await rec.save(performance.now(),recAssets?.collect)],{type:'application/octet-stream'}));
        const link=document.createElement('a');
        link.href=url;link.download=`${prefix}-${Date.now()}.dmrec`;
        link.click();
        setTimeout(()=>URL.revokeObjectURL(url),30000);
      } catch (error) { if (!silentIfEmpty) this.print(String(error)); }
      finally { saving=false; }
    };
    this.autoSaveReplay = async () => {
      const prevRec = this.recorder;
      const prevAssets = assets;
      const auto = isAutoSave();
      const povOn = (() => { try { return localStorage.getItem('dmrun-pov') === '1'; } catch { return false; } })();
      configure(auto || povOn, auto);
      if (!auto || !prevRec?.hasView) return;
      await saveRecorder(prevRec, prevAssets, 'session', true);
    };
    document.addEventListener('dmrun-pov',event=>{
      const {action,enabled}=(event as CustomEvent).detail;
      if (action==='save_pov_clip') void saveRecorder(this.recorder, assets, fullSession ? 'session' : 'dmrun');
      else if (action==='auto_save_session_replay') void this.autoSaveReplay?.();
      else if (action==='toggle_pov_recorder') {
        configure(Boolean(enabled), isAutoSave());
        if (this.view) this.recorder?.record(this.view);
      } else if (action==='toggle_auto_save_replay') {
        const auto = Boolean(enabled);
        const povOn = (() => { try { return localStorage.getItem('dmrun-pov') === '1'; } catch { return false; } })();
        configure(auto || povOn, auto);
        if (this.view) this.recorder?.record(this.view);
      }
    });
    document.addEventListener('keydown',e=>{
      if (e.altKey && e.code==='F9' && !e.repeat) {e.preventDefault();void saveRecorder(this.recorder, assets, fullSession ? 'session' : 'dmrun');}
    },true);
  }

  /** Keep the device, texture atlas and decoded resources. No old IDs, deltas
   * or movement intents may survive a round boundary. */
  private discardRound() {
    void this.autoSaveReplay?.();
    this.resetPlayback();
    this.sounds.setView(undefined);
    this.acousticHud.clear();
    this.input.resetRound();
    this.cancelMousePress(false);
    this.suppressClick = false;
    this.suppressDblClick = false;
    this.verbMenu.close();
    this.skinActionRowCtl?.close();
    this.hasCustomMapCursor = false;
    void this.mapCursor.set(null);
    this.hovered = 0;
    this.lastMoveSent = undefined;
    this.lastMoveSendMs = -Infinity;
    this.pendingMoveFlushAt = Infinity;
    this.pendingMovePayload = undefined;
    this.hoverPoint = this.priorPick = undefined;
    this.hoverPending = false;
    this.layoutDirty = false;
    this.hasEdgeAlignedScreen = false;
    this.edgeScreenAssetRevision = -1;
    this.pendingPings.clear();
    this.lastPongAt = null;
    this.devtools.setNetworkRtt(null);
    this.pending = null;
    this.bridge = false;
    this.popupMenusEnabled = true;
    this.moveSeq = 0;
    this.lastWalkingStep = -Infinity;
    this.lastAutoHoverAt = -Infinity;
    this.camera = new CameraFollow();
    this.cameraPhase = [0,0];
    this.cameraOffset = [0,0];
    this.followCameraOffset = [0,0];
    this.phaseRelay = undefined;
    this.feedback.clearPulses();
    this.pulseActiveUntil = -Infinity;
    if (this.idleWakeTimer !== undefined) {
      clearTimeout(this.idleWakeTimer);
      this.idleWakeTimer = undefined;
    }
    this.clock = this.lastAnimationSample = null;
    this.animEnd = this.structuralAnimationEnd = -Infinity;
    this.mapFormat = this.presentedSurfaces = this.gpuLayout = undefined;
    this.painted = false;
    this.ops = [];
    this.mouseOps = [];
    this.pendingMouseOps = null;
    this.pendingMouseOpsSentinel = null;
    this.bindings = [];
    this.boundAnimOps.clear();
    this.boundAnimPlanes.clear();
    this.particlePlanes.clear();
    this.pickGroups.clear();
    this.planeHitModes.clear();
    this.animatedOps = [];
    this.animatedOpIndex.clear();
    this.lastAnimOps = null;
    this.lastAnimGlobalAssets = -1;
    this.opFrameScannedAt = -Infinity;
    this.opFrameScannedAnimNow = -Infinity;
    this.nextDmiFrameAt = -Infinity;
    this.lastAnimScanNow = -Infinity;
    this.masters.clear();
    this.departingAtoms = [];
    this.emitters.clear();
    this.particleSlots.clear();
    this.dirtyParticleEmitters.clear();
    this.subMapEmitters.clear();
    this.maptexts = [];
    this.maptextLayer.update([],false);
    this.pipelineRendered.clear();
    this.planeInputs.clear();
    this.planeSpriteCache.clear();
    this.gpuGraph?.dispose();
    this.gpuGraph = null;
    this.gpuSize = '';
    for (const id of [...this.windows.keys()]) this.closeWindow(id);
    this.controlOverrides.clear();
    this.controlVisible.clear();
    this.skinWindows?.dispose();
    this.skinWindows = this.skin = null;
    this.verbs = [];
    this.verbsEl.replaceChildren();
    this.statTab = null;
    this.maybeEl('stat-tabs')?.remove();
    this.maybeEl('stat-body')?.remove();
    this.inputCommand = this.cmdEl.value = '';
    this.cacheScope = '';
    this.shadeGeometry = this.shadeLights = undefined;
    for (const prompt of this.doc.querySelectorAll('.modal')) prompt.remove();
    if (this.recorder) this.recorder = new PovRecorder(28<<20);
  }

  resetPlayback() {
    this.sounds.play({file:''});
    this.clearGlides();
    this.flicks.clear();
    this.cameraOffset = [0, 0];
    this.followCameraOffset = [0, 0];
    this.cameraPhase = [0, 0];
    this.camera.setCenter(NaN, 0, true);
    this.departingAtoms = [];
    this.priorPick = undefined;
    this.view=null;
    this.layoutDirty = false;
    this.lastPipelineOps=null;
    this.nextDmiFrameAt = -Infinity;
    this.lastAnimScanNow = -Infinity;
    this.replayAnimLastNow = null;
    this.replayAnimWtSync = null;
    this.replayAnimLastWt = null;
    this.replayAnimRateDirty = false;
    this.surfaceMemory.clear();
  }

  onMessage(m: ServerMsg, delta?: ViewDelta, receivedAt?: number) {
    // DMRB and JSON deltas both re-enter here as fully resolved views.
    this.recorder?.record(m);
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
        this.onMessage({ t: 'view', wt: m.wt, ackSeq: m.ackSeq, lights: m.lights, stepSize: m.stepSize,
          sightSolidOpaque: m.sightSolidOpaque, eyeStepFrac: m.eyeStepFrac, mobId: m.mobId, eyeId: m.eyeId, eyeStep: m.eyeStep,
          eyePixel: m.eyePixel, clientAnim: m.clientAnim,
          eyeGlide: m.eyeGlide, eyeMount: m.eyeMount, moveTrace: m.moveTrace,
          edgeGuard: m.edgeGuard, edgeForget: m.edgeForget, sightShade: m.sightShade,
          vacuum: m.vacuum, sightOpaque: m.sightOpaque, sightTurfOpaque: m.sightTurfOpaque, sightFlags: m.sightFlags, cz: m.cz,
          cx: m.cx, cy: m.cy, rx: m.rx, ry: m.ry, tl: m.tl, pipeline: m.pipeline, mf: m.mf,
          atoms, screen }, m, receivedAt);
        break;
      }
      case 'view': {
        if (m.eyeStepFrac) m.eyeStep = m.eyeStepFrac;
        const now = performance.now();
        if (m.wt !== undefined) {
          this.clock = { wt: m.wt, at: now };
          if (this.replayMode && m.wt !== this.replayAnimLastWt) {
            this.replayAnimLastWt = m.wt;
            this.replayAnimWtSync = m.wt * 100;
            this.nextDmiFrameAt = -Infinity;
          }
        }
        const previous = this.view;
        this.updateListener(m, now);
        if (!previous && this.devtools.movement) this.send({ t: 'movement_trace', enabled: true, transportCapture: this.devtools.movement.transportCapture });
        this.rememberDepartingSurfaces(m);
        if (previous?.mobId !== m.mobId) {
          if (this.mousePress) this.mousePress.previewReady = false;
          if (this.dragPreview) this.clearDragPreview();
        }
        // Identical rows cannot add atlas paths, so skip both the scan and layout.
        if (previous && !m.edgeForget?.length && m.atoms === previous.atoms && m.screen === previous.screen &&
            m.cx === previous.cx && m.cy === previous.cy && m.cz === previous.cz && m.eyeId === previous.eyeId && m.eyeMount === previous.eyeMount &&
            m.eyeStep?.[0] === previous.eyeStep?.[0] && m.eyeStep?.[1] === previous.eyeStep?.[1] &&
            m.eyePixel?.[0] === previous.eyePixel?.[0] && m.eyePixel?.[1] === previous.eyePixel?.[1] &&
            this.sameClientAnim(m.clientAnim, previous.clientAnim) &&
            m.edgeGuard?.length === previous.edgeGuard?.length && (!m.edgeGuard || m.edgeGuard.every((id, i) => id === previous.edgeGuard?.[i])) &&
            m.rx === previous.rx && m.ry === previous.ry && m.pipeline === previous.pipeline) {
          if (m.sightShade !== previous.sightShade || m.sightOpaque !== previous.sightOpaque ||
              m.sightSolidOpaque !== previous.sightSolidOpaque || m.lights !== previous.lights ||
              m.sightTurfOpaque !== previous.sightTurfOpaque || m.sightFlags !== previous.sightFlags) this.lastPipelineOps = null;
          this.view = m;
          this.noteAppliedMovement(previous, m, delta);
          this.requestDraw();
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
          const pending = this.pendingMouseOps && this.mouseOps === this.pendingMouseOpsSentinel
            ? this.pendingMouseOps : null;
          this.priorPick = {
            ops: pending ? undefined : this.mouseOps,
            resolveOps: pending ? () => this.resolvePendingMouseOps(pending) : undefined,
            masters: this.masters, planeHitModes: this.planeHitModes, groups: this.pickGroups,
            view: this.view, glides: new Map(this.glides), camera: this.cameraOffset, phase: this.cameraPhase, now: this.frameNow,
          };
        }
        // Discount ordered decoding time without retargeting behind the last
        // displayed pose or replaying a suspended tab's entire backlog.
        const at = Math.min(now, Math.max(receivedAt ?? now, this.frameNow, now - 50));
        this.startGlides(this.view, m, at);
        if (this.glides.size) this.nextDmiFrameAt = -Infinity;
        this.view = m;
        this.noteAppliedMovement(previous, m, delta);
        if (this.flicks.size) {
          const visible = new Set([...m.atoms.map(a => a[0]), ...m.screen.map(s => s[0]), ...this.departingAtoms.map(a => a[0])]);
          for (const id of this.flicks.keys()) if (!visible.has(id)) this.flicks.delete(id);
        }
        if (m.clientAnim?.length) this.animEnd = Math.max(this.animEnd, appearanceEnd({ an: m.clientAnim }));
        this.layoutDirty = true;
        this.requestDraw();
        break;
      }
      case 'msg':
        this.print(m.text);
        break;
      case 'reload_assets':
        invalidateSprites(m.paths, m.rev);
        this.sounds.invalidate(m.paths);
        this.nextDmiFrameAt = -Infinity;
        this.requestDraw();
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
      case 'preload':
        if (typeof m.file === 'string') this.sounds.preload(m.file);
        break;
      case 'statpanels':
        this.renderStatPanels(m.panels, m.active);
        if (this.replayMode) showInitialStatusPanel();
        break;
      case 'pong':
        if (typeof m.ts === 'number' && this.pendingPings.get(m.id) === m.ts) {
          this.lastPongAt = receivedAt ?? performance.now();
          const rtt = Math.max(0, this.lastPongAt - m.ts);
          this.devtools.setNetworkRtt(rtt);
          if (this.viewRescue) this.viewRescue.rtt = rtt;
          for (const id of this.pendingPings.keys()) if (id <= m.id) this.pendingPings.delete(id);
        }
        break;
      case 'locale':
        if (m.locale === 'en' || m.locale === 'zh-Hans') setLocale(m.locale);
        break;
      case 'map_cursor': {
        const custom = normalizeCursorSpec(m.cursor) !== null;
        this.hasCustomMapCursor = custom;
        if (custom) this.clearDragPreview();
        void this.mapCursor.set(m.cursor);
        break;
      }
      case 'clock':
        this.clock = { wt: m.wt, at: performance.now() };
        if (this.replayMode && m.wt !== this.replayAnimLastWt) {
          this.replayAnimLastWt = m.wt;
          this.replayAnimWtSync = m.wt * 100;
          this.nextDmiFrameAt = -Infinity;
        }
        this.requestDraw();
        break;
      case 'map_format': {
        const changed = this.mapFormat !== m.format;
        this.mapFormat = m.format;
        if (changed && this.view) {
          this.layoutDirty = true;
          this.lastPipelineOps = null;
          this.requestDraw();
        }
        break;
      }
      case 'flick': {
        const app = this.view?.atoms.find(a => a[0] === m.id)?.[5] ?? this.view?.screen.find(s => s[0] === m.id)?.[3];
        const path = m.kind === 'icon' ? m.value : m.icon == null ? app?.i : m.icon;
        if (!path || !app) break;
        const now = performance.now();
        this.flicks.set(m.id, { icon: path, state: m.kind === 'icon' ? '' : m.value, kind: m.kind, playback: {}, queued: now });
        this.updateFlicks(now, this.peekAnimClock(now));
        this.nextDmiFrameAt = -Infinity;
        if (this.view) this.layoutDirty = true;
        this.requestDraw();
        break;
      }
      case 'measure':
        this.handleMeasure(m);
        break;
      case 'skin':
        this.installSkin(m.skin);
        this.requestDraw();
        break;
      case 'world_cache_scope':
      case 'cache_scope':
        if (this.applyCacheScope(m.id)) {
          this.surfaceMemory.clear();
          this.presentedSurfaces = undefined;
          this.lastPipelineOps = null;
          this.requestDraw();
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
        this.requestDraw();
        break;
      }
      case 'winclone':
        this.winclone(String(m.src), String(m.id));
        break;
      case 'stats':
        this.devtools.recordServerStats(m);
        break;
      case 'inspect_reply':
        this.host.onInspectReply(m);
        break;
      case 'popup_mode':
        this.popupMenusEnabled = m.enabled;
        if (!m.enabled) this.verbMenu.close();
        renderControls();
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
        this.renderVerbs(m.list);
        break;
      }
    }
  }

  /** browse(html, "window=id;size=WxH"): a floating window; empty html closes it. */

  /** Assign iframe srcdoc and buffer output() calls until the document's load
   * event confirms its window bridge and JS handlers are ready. */

  /** output(text, "control:func"): call func in that window, or print to chat. */

  /** Recenter all open floating windows (including TGUI popups like tgui_say and tgui-window-*) onto the viewport. */

  /** winclone(): a copy of a skin window under a new name, hidden until shown. */

  /**
   * The window a skin control name refers to: "id", "id.browser",
   * "mapwindow.escape_menu" (a control inside another window), "id:func".
   */

  /** A browser control docked in the side column; shown once it is ready. */

  /**
   * Show or hide a window. Windows that draw themselves stay rendered while
   * hidden (as in BYOND), so their page can focus an input before it shows.
   */

  /** A new floating window opens centered over the map. */

  /** Tell a window where it now is (see BRIDGE). */

  /** Apply size and position together so there is only one viewport clamp. */

  /** winset(): the subset of window parameters browser windows use. */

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
          this.ensureLayout(burstNow);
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
            this.requestDraw();
          }
        }
      } else if (/^\.reconnect(?:\s|$)/i.test(line)) {
        reconnectGame(this.playerKey);
      } else if (['.configure', '.quit'].includes(line)) {
        // These client-side commands do not apply.
      } else {
        // Do not speculatively predict DMF KeyDown/KeyUp text macros (e.g. TGStation
        // SSmovement loops move asynchronously with variable delay/Bump(), so predicting
        // a tile step on KeyDown caused guaranteed first-step rubber-banding).
        this.send({ t: 'command', text: line });
      }
    }
  }

  /** .winset "a.b=c;d.e=f" or conditional clauses "a.b=x?a.b=y:a.b=z". */

  /** The game's winget(): skin controls as this page lays them out, in
   * BYOND's text form ("640x480", "true"). Unknown values are "". */

  /** winget() from a browser window: answer with what we know of it. */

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
        // Seed tg's first chat page when missing or corrupt/empty. SPLURT's v5
        // migration expects an explicit boolean for every type in MESSAGE_TYPES.
        if (String(st.key).endsWith('chat-state') && this.isMissingChatState(v)) {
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

  private isMissingChatState(raw: string | null): boolean {
    if (raw === null) return true;
    try {
      const parsed = JSON.parse(raw);
      return !parsed || typeof parsed !== 'object' || Array.isArray(parsed) || Object.keys(parsed).length === 0;
    } catch {
      return true;
    }
  }

  /** A byond:// call from a browser window: Topic(), winset or winget. */

  /** alert()/input(): a modal; the server-side proc waits for the answer. */

  /** byPlayer: the player closed it, so run its on-close command. */

  /** winset of a secondary map control: created with type=map inside a window
   * (tgui's ByondUi), moved/resized by pos and size, removed by parent="". */

  /** Draw each secondary map: its screen objects, scaled to fit the control
   * (BYOND's zoom=0) and centered. */

  /** client.RenderIcon(): one appearance with its overlays, as PNG base64. */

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
    // Cap integrated GPU backing unless the user explicitly chose supersampling (>100%).
    // Changing unrelated options (e.g. fpsLimit or volumetric) sets preset='custom' and must not
    // silently push integrated GPUs to 3M+ physical pixels on HiDPI screens.
    const capIntegratedBacking = this.gpu?.gpuInfo?.tier === 'integrated'
      && (this.settings.quality.resolutionScale === 'auto-integer'
        || resolutionFactor(this.settings.quality.resolutionScale) <= 1);
    const physical = capIntegratedBacking
      ? backingSize(width, height, this.presentationDpr, 1920 * 1080, 1920)
      : backingSize(width, height, this.presentationDpr);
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
    this.canvasRect = null;
    this.hoverGeometryChanged = true;
    this.requestDraw();
  }

  private getCanvasRect(): DOMRect {
    if (!this.canvasRect || this.canvas.getBoundingClientRect !== this.canvasRectGetter) {
      const rect = this.canvas.getBoundingClientRect();
      this.canvasRectGetter = this.canvas.getBoundingClientRect;
      if (rect.width > 0 && rect.height > 0) this.canvasRect = rect;
      else this.canvasRect = null;
      return rect;
    }
    return this.canvasRect;
  }

  /** Canvas pixel under the mouse, y measured from the bottom. */
  canvasPoint(ev: Pick<MouseEvent, 'clientX' | 'clientY'>): [number, number] {
    const rect = this.getCanvasRect();
    if (!(rect.width > 0 && rect.height > 0)) return [0, 0];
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
    const [cx, cy] = scene?.camera ?? this.cameraOffset;
    const [gx, gy] = this.pose(op.id, scene?.now ?? this.frameNow, scene);
    return [(op.tx - v.cx + v.rx) * TILE + op.px + relativeTexel(v,op.id,gx,cx,0,this.rasterScale[0]),
      (op.ty - v.cy + v.ry) * TILE + op.py + relativeTexel(v,op.id,gy,cy,1,this.rasterScale[1])];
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
    const baseX = (op.tx - v.cx + v.rx) * TILE + pad + op.px;
    const baseY = (op.ty - v.cy + v.ry) * TILE + pad + op.py;
    const id = op.id;
    const eyeId = v.eyeId ?? v.mobId;
    const isEye = id === eyeId || id === v.eyeMount;
    const glide = this.glides.size ? this.glides.get(id) : undefined;
    const stepMap = viewStepMap(v);
    if (!glide && !isEye && (stepMap.size === 0 || !stepMap.has(id))) {
      return [baseX, baseY];
    }
    const [gx, gy] = glide ? glideAt(glide, this.frameNow) : ZERO_OFFSET;
    const cx = this.cameraOffset[0], cy = this.cameraOffset[1];
    const sx = this.rasterScale[0], sy = this.rasterScale[1];
    const dx = relativeTexel(v, id, gx, cx, 0, sx) - snapTexel(cx, sx);
    const dy = relativeTexel(v, id, gy, cy, 1, sy) - snapTexel(cy, sy);
    return [baseX + dx, baseY + dy];
  }

  /** Whether an atom currently has an active step/throw glide (for `movement = 1` DMI states). */
  private isAtomMoving(id: number, now: number): boolean {
    if (!this.glides.size) return false;
    const glide = this.glides.get(id);
    return !!glide && !glide.pixelOnly && now < glide.t0 + glide.ms + 50;
  }

  /** Sprite data supplies tile positions. Only world-anchored content
   * depends on the camera and the current pixel offsets of moving atoms. */
  private positionKeyInto(ops: readonly Pick<DrawOp, 'id' | 'abs'>[], texts: readonly MaptextOp[], panAnchored: boolean, out: number[]): number[] {
    out.length = 0;
    const view = this.view;
    if (!view) return out;
    const cx = this.cameraOffset[0], cy = this.cameraOffset[1];
    const sx = this.rasterScale[0], sy = this.rasterScale[1];
    const ix = snapTexel(cx, sx), iy = snapTexel(cy, sy);
    const eyeId = view.eyeId ?? view.mobId;
    if (!panAnchored && eyeId !== undefined) {
      let hasEye = false;
      let hasNonEye = false;
      for (let i = 0; i < ops.length; i++) {
        const op = ops[i];
        if (op.abs) continue;
        if (op.id === eyeId) hasEye = true;
        else { hasNonEye = true; break; }
      }
      if (!hasNonEye) {
        for (let i = 0; i < texts.length; i++) {
          const t = texts[i];
          if (t.abs) continue;
          if (t.id === eyeId) hasEye = true;
          else { hasNonEye = true; break; }
        }
      }
      if (!hasEye && !hasNonEye) return out;
      if (hasEye && !hasNonEye) {
        // An eye-only non-overscan plane (e.g. TG GHOST_PLANE feeding *Non-Game) stays
        // at its relativeTexel screen pose during smooth camera glide; omit (ix, iy) so
        // gliding does not bust the HiDPI HUD composite at 60Hz.
        const [x, y] = this.pose(eyeId, this.frameNow);
        const rx = relativeTexel(view, eyeId, x, cx, 0, sx);
        const ry = relativeTexel(view, eyeId, y, cy, 1, sy);
        out.push(view.cx, view.cy, view.rx, view.ry, -1e9, rx, ry);
        return out;
      }
    }
    const glides = this.glides;
    const hasGlides = glides.size > 0;
    const mobId = view.mobId;
    let started = false;
    const append = (op: Pick<DrawOp, 'id' | 'abs'>) => {
      if (op.abs) return;
      if (!started) {
        started = true;
        if (panAnchored) out.push(view.cx, view.cy, view.rx, view.ry);
        else out.push(view.cx, view.cy, view.rx, view.ry, ix, iy);
      }
      const id = op.id;
      const glide = hasGlides ? glides.get(id) : undefined;
      if (glide || id === mobId || id === eyeId) {
        const [x, y] = glide ? glideAt(glide, this.frameNow) : ZERO_OFFSET;
        const dx = relativeTexel(view, id, x, cx, 0, sx) - ix;
        const dy = relativeTexel(view, id, y, cy, 1, sy) - iy;
        if (dx || dy) out.push(id, dx, dy);
      }
    };
    for (let i = 0; i < ops.length; i++) append(ops[i]);
    for (let i = 0; i < texts.length; i++) append(texts[i]);
    return out;
  }

  private positionKey(ops: readonly Pick<DrawOp, 'id' | 'abs'>[], texts: readonly MaptextOp[] = [], panAnchored = false): number[] {
    return this.positionKeyInto(ops, texts, panAnchored, []);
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
    const [x, y] = eyeId === undefined ? ZERO_OFFSET : this.pose(eyeId, now);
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
      if (!eye || eye[7] !== undefined || view.eyeStepFrac) {
        rows.set(eyeId, [eyeId, view.cx, view.cy, 1, '', { step: view.eyeStep }, view.eyeGlide ?? eye?.[6]]);
      }
    }
    this.glideRows.set(view, { synthesizeEye, rows });
    return rows;
  }

  /** Move adjacent atoms at their DM glide speed, and keep the eye on the same glide. */
  startGlides(old: ViewMsg | null, next: ViewMsg, now = performance.now()) {
    const tickMs = Math.max(1, (next.tl ?? 1) * 100);
    const pixelEye = old?.eyeStep !== undefined || next.eyeStep !== undefined;
    const isRemoteTileEye = next.eyeId !== undefined && next.mobId !== undefined && next.eyeId !== next.mobId && !pixelEye;
    const maxCenterStep = isRemoteTileEye ? 1 : 4;
    let snap = this.camera.setCenter(next.cx * TILE, next.cy * TILE,
      !old || old.rx !== next.rx || old.ry !== next.ry || old.eyeId !== next.eyeId || old.mobId !== next.mobId || old.cz !== next.cz ||
      !old.atoms.length || !next.atoms.length ||
      Math.max(Math.abs(next.cx - old.cx), Math.abs(next.cy - old.cy)) > maxCenterStep);
    const [sx, sy] = next.eyeStep ?? [0, 0];
    if (!snap && this.settings.display.pixelMovement) {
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
        const isEye = targetEyeId !== undefined && id === targetEyeId;
        let speed = a[6] ?? (isEye ? next.eyeGlide : undefined) ?? 0;
        if (speed < 0) { this.deleteGlide(id); continue; }
        if (isEye && isRemoteTileEye) {
          if (speed <= 0) { this.deleteGlide(id); continue; }
          if (speed < 16) speed = 16;
        }
        const p = before?.get(id);
        if (!p || p === a) continue;
        const [px, py] = (p[7] === undefined ? p[5]?.step : undefined) ?? [0, 0];
        const [ax, ay] = (a[7] === undefined ? a[5]?.step : undefined) ?? [0, 0];
        let dx = (p[1] - a[1]) + (px - ax) / TILE, dy = (p[2] - a[2]) + (py - ay) / TILE;
        const worldMoved = Math.abs(dx) >= 1e-4 || Math.abs(dy) >= 1e-4;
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
        if (Math.max(Math.abs(dx), Math.abs(dy)) > 1.5) {
          if (Math.max(Math.abs(dx), Math.abs(dy)) <= (speed > 0 ? MAX_THROW_GLIDE_TILES : 4)) {
            this.setGlide(id, throwGlide(this.glides.get(id), dx, dy, tileMs, tickMs, now, stamp, speed === 0));
          } else {
            this.deleteGlide(id);
          }
          continue;
        }
        const g = stepGlide(this.glides.get(id), dx, dy, tileMs, tickMs, now, stamp);
        if (!g.before && g.t0 > this.frameNow && now - this.frameNow <= 25) {
          g.t0 = this.frameNow;
        }
        this.setGlide(id, g);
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
      const [cpx, cpy] = this.clientCameraPixel(now);
      const cx = x - cpx, cy = y - cpy;
      const leftPx = Math.max(0, x, cx, gx, dx > 0 ? dx * TILE : 0);
      const rightPx = Math.max(0, -x, -cx, -gx, dx < 0 ? -dx * TILE : 0);
      const bottomPx = Math.max(0, y, cy, gy, dy > 0 ? dy * TILE : 0);
      const topPx = Math.max(0, -y, -cy, -gy, dy < 0 ? -dy * TILE : 0);
      if (leftPx || rightPx || bottomPx || topPx || this.cameraOffset[0] || this.cameraOffset[1] || this.departingAtoms.length) {
        const previous = this.departingAtoms.length
          ? { ...old, atoms: [...old.atoms, ...this.departingAtoms] } : old;
        const edge = departingViewEdge(previous, next, leftPx, rightPx, bottomPx, topPx);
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
    if (iconStateChanged) {
      delete (slot as CachedDrawOp)[LEAF_ICON_SYM];
      delete (slot as CachedDrawOp)[STABLE_SPRITE_SYM];
    }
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
            this.gpuLayout.planes.set(plane, {
              master: undefined, masterKey: '', textsHash: '', seqH1: 0, seqH2: 0,
              hasTexts: false, ops: [], revision: ++this.nextLayoutRevision,
            });
          }
          scene.maptextSlotsCache.delete(plane);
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
          scene.maptextSlotsCache.delete(plane);
          this.planeInputs.delete(plane);
        }
        if (base.group !== undefined) {
          for (const targetOp of scene.spriteTargets.values()) this.spriteTargetInputs.delete(targetOp);
        }
      }
      this.lastAnimOps = null;
      this.sceneOps = undefined;
    } else if (iconStateChanged) {
      if (scene) {
        this.planeInputs.delete(plane);
      }
      this.lastAnimOps = null;
      this.sceneOps = undefined;
    }
    this.particlePlanes.add(plane);
    this.animationRevisions.set(plane, revision);
    return true;
  }

  /** Flush any coalesced pending view layout on demand before reading scene ops. */
  ensureLayout(now?: number) {
    if (!this.layoutDirty || !this.view) return;
    this.layoutDirty = false;
    if (now === undefined) this.layout(this.view);
    else this.layout(this.view, now);
  }

  /** Build the ordered scene and bind numeric timelines to their flattened slots. */
  layout(m: ViewMsg, now = performance.now()) {
    this.layoutDirty = false;
    flattenState.animTime = this.lastAnimationSample = this.serverTime(now);
    let staticAppearance = false;
    flattenState.sprite = (id, app, top) => {
      const flick = top ? this.flicks.get(id) : undefined;
      const selection = this.spriteTimelines.select(id, app, top, flick?.playback.start === undefined
        ? undefined : { icon: flick.icon, state: flick.state, playback: flick.playback, oneShot: true });
      if (app.an || app.filters?.some(f => f.an?.length) || app.particles || selection.playback) staticAppearance = false;
      return selection;
    };
    this.animEnd = m.clientAnim?.length ? appearanceEnd({ an: m.clientAnim }) : -Infinity;
    this.structuralAnimationEnd = -Infinity;
    this.bindings.length = 0;
    this.boundAnimOps.clear();
    this.boundAnimPlanes.clear();
    this.particlePlanes.clear();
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
        this.particlePlanes.add(binding.plane);
        const list = this.particleSlots.get(emitter);
        if (list) list.push(binding);
        else this.particleSlots.set(emitter, [binding]);
      }
      return clip;
    };
    const sideMap = this.isSideMap(m);
    this.glideSideRows.clear();
    // Map visible world atoms with custom static/animated alpha so non-override
    // client.images without RESET_ALPHA inherit their loc's live alpha (BYOND).
    let locApps: Map<number, App> | undefined;
    for (let i = 0; i < atoms.length; i++) {
      const row = atoms[i];
      if (row[7] !== undefined) continue;
      const app = row[5];
      if (app.a !== undefined || app.an !== undefined) {
        (locApps ??= new Map()).set(row[0], app);
      } else if (locApps?.has(row[0])) {
        locApps.delete(row[0]);
      }
    }
    const locAppFor = (row: Atom, pos?: [number, number]): App | undefined =>
      !pos && row[7] !== undefined && ((row[5].f ?? 0) & 4) === 0 ? locApps?.get(row[7]) : undefined;
    const add: typeof flatten = (row, target, order, pos, hits, particleSurface) => {
      const locApp = locAppFor(row, pos);
      const inheritedAlpha = locApp ? appEffectiveAlpha(locApp, flattenState.animTime) : 1;
      const locAlphaEnd = locApp ? appAlphaAnimationEnd(locApp) : -Infinity;
      const end = Math.max(appearanceEnd(row[5]), locAlphaEnd);
      const start = target.length, hit = hits?.length ?? 0, text = maptexts.length, sequence = order.n;
      const glideY = sideMap && !pos ? glideAt(this.glides.get(row[0]), now)[1] : 0;
      const glideRowDelta = glideY ? sideMapGlideRowDelta(glideY) : 0;
      if (glideRowDelta !== 0) this.glideSideRows.set(row[0], glideRowDelta);
      flatten(row, target, order, pos, hits, particleSurface, sideMap, glideY, inheritedAlpha);
      if (end === -Infinity || end <= (this.lastAnimationSample ?? -Infinity)) return;
      this.animEnd = Math.max(this.animEnd, end);
      const binding = bindAnimation(row, end, this.lastAnimationSample, sequence, pos,
        target.slice(start), hits?.slice(hit), maptexts.slice(text), sideMap, locApp);
      if (binding && target !== ops) {
        const secondaryPlanes = new Set<number>();
        this.bindings.push({ end, update: wt => binding.update(wt, secondaryPlanes) });
      } else if (binding) {
        this.bindings.push(binding);
        for (let k = start; k < target.length; k++) {
          const bop = target[k];
          this.boundAnimOps.add(bop);
          this.boundAnimPlanes.set(bop.plane, (this.boundAnimPlanes.get(bop.plane) ?? 0) + 1);
        }
      } else this.structuralAnimationEnd = Math.max(this.structuralAnimationEnd, end);
    };
    const revision = assetRevision();
    const addStatic = (row: Atom, pos?: [number, number], hits?: DrawOp[], noMouse = false) => {
      const sequence = seq.n;
      const glideY = sideMap && !pos ? glideAt(this.glides.get(row[0]), now)[1] : 0;
      const locApp = locAppFor(row, pos);
      const inheritedAlpha = locApp ? appEffectiveAlpha(locApp, flattenState.animTime) : 1;
      const locAlphaAnimated = !!locApp && appAlphaAnimationEnd(locApp) > (this.lastAnimationSample ?? -Infinity);
      const eligible = !this.flicks.has(row[0]) && Math.round(glideY) === 0 && !locAlphaAnimated;
      const cached = eligible ? this.staticRows.get(row) : undefined;
      // An unrelated decode or upload retry does not change this tree's playback.
      if (cached && cached.revision !== revision && this.spriteRevision(cached.ops) <= cached.revision) cached.revision = revision;
      if (cached && cached.sideMap === sideMap && cached.inheritedAlpha === inheritedAlpha && cached.revision === revision && (cached.sequence === sequence || cached.relocatable)) {
        const offset = sequence - cached.sequence;
        let list = cached.ops;
        if (noMouse) {
          list = cached.noMouseOps ?? (cached.noMouseOps = cached.ops.map(op => op.mo === 0 ? op : { ...op, mo: 0 }));
        }
        for (const op of list) {
          if (offset) this.opOrder.set(op, op.seq + offset);
          ops.push(op);
        }
        if (hits && !noMouse) for (const op of cached.hits) {
          if (offset) this.opOrder.set(op, op.seq + offset);
          hits.push(op);
        }
        for (const text of cached.texts) maptexts.push(text);
        seq.n += cached.count;
        return;
      }
      const start = ops.length, hit = hits?.length ?? 0, text = maptexts.length;
      staticAppearance = eligible && !noMouse;
      add(row, ops, seq, pos, noMouse ? undefined : hits);
      if (noMouse) {
        for (let j = start; j < ops.length; j++) ops[j].mo = 0;
        return;
      }
      if (staticAppearance) {
        const entries = ops.slice(start);
        const hitEntries = hits?.slice(hit) ?? [];
        const canRelocate = text === maptexts.length;
        if (canRelocate && entries.some(op => op.group !== undefined)) {
          // Remap layout-local group IDs to globally unique negative IDs so static
          // filtered / KEEP_TOGETHER atoms stay relocatable across view steps.
          const remap = new Map<number, number>();
          const mapGroup = (g: number) => {
            let neg = remap.get(g);
            if (neg === undefined) { neg = -(++this.nextStaticGroupId); remap.set(g, neg); }
            return neg;
          };
          const remapList = (list: DrawOp[]) => {
            for (let i = 0; i < list.length; i++) {
              const op = list[i];
              if (op.group !== undefined) op.group = mapGroup(op.group);
              if (op.parentGroup !== undefined) op.parentGroup = mapGroup(op.parentGroup);
              if (op.hitOrigin?.group !== undefined) op.hitOrigin.group = mapGroup(op.hitOrigin.group);
            }
          };
          remapList(entries);
          if (hitEntries.length) remapList(hitEntries);
        }
        this.staticRows.set(row, { revision, sequence, count: seq.n - sequence, ops: entries,
          hits: hitEntries, texts: maptexts.slice(text),
          relocatable: canRelocate, sideMap, inheritedAlpha });
      }
    };
    const edgeGuard = m.edgeGuard?.length ? new Set(m.edgeGuard) : undefined;
    for (let i = 0; i < atoms.length; i++) {
      const row = atoms[i];
      const noMouse = i < this.departingAtoms.length || !!edgeGuard?.has(row[0]);
      addStatic(row, undefined, noMouse ? undefined : hitBoxes, noMouse);
    }
    // The HUD joins the same plane/layer order (it sits on high planes).
    this.hasEdgeAlignedScreen = false;
    for (const screen of m.screen ?? []) {
      const [id, loc, name, app] = screen;
      if ((app.f ?? 0) & 128) {
        if (isSecondaryMapScreenLoc(loc)) continue;
        const plane = app.p ?? 0;
        const hasFilterAnim = !!app.filters?.some(f => f.an?.length);
        if (app.an || hasFilterAnim) {
          const timeline = app.an;
          const sampled = { ...app };
          const update = (wt: number, dirty: Set<number>) => {
            let changed = false;
            if (timeline) {
              const values = sample(timeline, wt, app.as, app) as Partial<App> | null;
              const nextA = values?.a ?? app.a;
              const nextTr = values?.tr ?? app.tr;
              const nextC = values?.c ?? app.c;
              if (sampled.a !== nextA || !sameValue(sampled.tr, nextTr) || !sameValue(sampled.c, nextC)) {
                sampled.a = nextA;
                sampled.tr = nextTr;
                sampled.c = nextC;
                changed = true;
              }
            }
            if (hasFilterAnim && app.filters) {
              const nextFilters = app.filters.map(f => sampleFilter(f, wt));
              if (!sameFilters(sampled.filters, nextFilters)) {
                sampled.filters = nextFilters;
                changed = true;
              }
            }
            if (changed) {
              dirty.add(plane);
              this.masterAnimVersion++;
            }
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
          const locSpec = loc || 'CENTER,CENTER';
          let iconW = TILE;
          let iconH = TILE;
          if (screenLocUsesEdgeAlignment(locSpec)) {
            this.hasEdgeAlignedScreen = true;
            const loaded = app.i ? icon(app.i) : null;
            if (loaded) {
              iconW = loaded.meta.w || TILE;
              iconH = loaded.meta.h || TILE;
            }
          }
          let placement = this.screenRows.get(screen);
          if (!placement || placement.rx !== m.rx || placement.ry !== m.ry || placement.pipeline !== m.pipeline
              || placement.iconW !== iconW || placement.iconH !== iconH) {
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
            const positions = screenPositions(locSpec, m.rx * 2 + 1, m.ry * 2 + 1, iconW, iconH);
            placement = { rx: m.rx, ry: m.ry, pipeline: m.pipeline, iconW, iconH, positions, grid: null,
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
      let iconW = TILE;
      let iconH = TILE;
      if (screenLocUsesEdgeAlignment(loc)) {
        this.hasEdgeAlignedScreen = true;
        const flickIcon = this.flicks.get(id)?.icon;
        const iconPath = flickIcon || app.i;
        const loaded = iconPath ? icon(iconPath) : null;
        if (loaded) {
          iconW = loaded.meta.w || TILE;
          iconH = loaded.meta.h || TILE;
        }
      }
      let placement = this.screenRows.get(screen);
      if (!placement || placement.rx !== m.rx || placement.ry !== m.ry || placement.pipeline !== m.pipeline
          || placement.iconW !== iconW || placement.iconH !== iconH) {
        const positions = screenPositions(loc, m.rx * 2 + 1, m.ry * 2 + 1, iconW, iconH);
        const grid = m.pipeline && app.i && !app.an && !app.particles && app.m === 0 && !app.tr && !app.rs && !app.rt && !(app.o?.length || app.u?.length) && (!app.b || app.b === 1)
          ? tileGrid(positions, TILE) : null;
        const top = { p: 0, ...app };
        const slots = grid ? positions.slice(0, 1) : positions;
        placement = { rx: m.rx, ry: m.ry, pipeline: m.pipeline, iconW, iconH, positions: slots, grid,
          rows: slots.map(() => [id, 0, 0, 3, name, top]) };
        this.screenRows.set(screen, placement);
      }
      for (let i = 0; i < placement.rows.length; i++) {
        const start = ops.length;
        addStatic(placement.rows[i], placement.positions[i], placement.grid ? undefined : hitBoxes);
        if (placement.grid && ops.length === start + 1) ops[start].grid = placement.grid;
      }
    }
    this.edgeScreenAssetRevision = assetRevision();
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
    if (!hitBoxes.length) {
      this.mouseOps = this.ops;
      this.pendingMouseOps = null;
      this.pendingMouseOpsSentinel = null;
    } else if (!sideMap && !hitBoxes.some(op => op.group !== undefined)) {
      // `this.ops` is already sorted; sort the small hitBox list and merge in O(N + H)
      // while keeping each root group's contiguous block intact.
      const sortedHits = sortDrawOps(hitBoxes, this.drawSequence);
      const merged = new Array<DrawOp>(this.ops.length + sortedHits.length);
      let i = 0, j = 0, out = 0;
      const n = this.ops.length, hn = sortedHits.length;
      while (i < n && j < hn) {
        if (compareDrawOps(this.ops[i], sortedHits[j], this.drawSequence) <= 0) {
          const cur = this.ops[i++];
          merged[out++] = cur;
          if (cur.groupAnchor && cur.parentGroup === undefined && cur.group !== undefined) {
            while (i < n && this.ops[i].group !== undefined && !(this.ops[i].groupAnchor && this.ops[i].parentGroup === undefined)) {
              merged[out++] = this.ops[i++];
            }
          }
        } else {
          merged[out++] = sortedHits[j++];
        }
      }
      while (i < n) merged[out++] = this.ops[i++];
      while (j < hn) merged[out++] = sortedHits[j++];
      this.mouseOps = merged;
      this.pendingMouseOps = null;
      this.pendingMouseOpsSentinel = null;
    } else {
      // On SIDE_MAP (and grouped hitBoxes), defer the full duplicate sort + overlap
      // resolution until pointer hover/click actually reads `getMouseOps()`.
      const prevMouseOps = this.pendingMouseOps && this.mouseOps === this.pendingMouseOpsSentinel
        ? undefined : this.mouseOps;
      const sentinel: DrawOp[] = [];
      this.mouseOps = sentinel;
      this.pendingMouseOpsSentinel = sentinel;
      this.pendingMouseOps = {
        ops,
        hitBoxes,
        opOrder: this.opOrder,
        previous: prevMouseOps,
        previousOrder,
      };
    }
    this.pickGroups = new Map();
    for (const op of ops) if (op.groupAnchor) this.pickGroups.set(op.group!, op);
    this.masters = masters;
    this.planeHitModes = computePlaneHitModes(masters, m.screen, atoms);
    this.surfaceLighting = [...masters.values()].some(master =>
      master.rt === 'lighting_plane' || master.filters?.some(filter => filter.render_source?.includes('RENDER_PLANE_EMISSIVE')));
    this.surfaceFov = this.ops.some(op => op.screen && op.alpha > 0 && op.source?.startsWith('*FOV Game rendering plate'));
    this.layoutSeq++;
    this.nextDmiFrameAt = -Infinity;
    flattenState.animTime = null;
  }

  private updateAnimations(time: number) {
    this.dirtyPlanes.clear();
    for (const binding of this.bindings) {
      if (time < binding.end || (this.lastAnimationSample ?? -Infinity) < binding.end) binding.update(time, this.dirtyPlanes, this.rasterScale);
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

  private resolvePendingMouseOps(pending: NonNullable<Game['pendingMouseOps']>): DrawOp[] {
    const seq = pending.opOrder === this.opOrder
      ? this.drawSequence
      : (op: DrawOp) => pending.opOrder.get(op) ?? op.seq;
    return this.orderOps([...pending.ops, ...pending.hitBoxes], pending.previous, pending.previousOrder, seq);
  }

  getMouseOps(): DrawOp[] {
    const pending = this.pendingMouseOps;
    if (pending) {
      if (this.mouseOps !== this.pendingMouseOpsSentinel) {
        return this.mouseOps;
      }
      this.mouseOps = this.resolvePendingMouseOps(pending);
      this.pendingMouseOps = null;
      this.pendingMouseOpsSentinel = null;
    }
    return this.mouseOps;
  }

  /** A position-only delta usually preserves the previous sequence permutation. */
  private orderSlotsByDepth(ops: DrawOp[], previous?: readonly DrawOp[], previousOrder?: ReadonlyMap<DrawOp, number>, sequence = this.drawSequence): DrawOp[] {
    // Under SIDE_MAP, resolveSideMapOverlaps can reorder overlapping sprites out of
    // monotonic compareDrawOps order (and fractional pixel_y deltas can introduce new
    // overlaps without breaking compareDrawOps), so always run sortDrawOps.
    if (previous?.length === ops.length && !ops.some(op => op.sideY !== undefined)) {
      const slots = this.orderSlots;
      slots.length = 0;
      let unique = true;
      for (const op of ops) {
        const s = sequence(op);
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
          if (!next || (last && compareDrawOps(last, next, sequence) > 0)) { ordered = false; break; }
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
    return sortDrawOps(ops, sequence);
  }

  private orderOps(ops: DrawOp[], previous?: readonly DrawOp[], previousOrder?: ReadonlyMap<DrawOp, number>, sequence = this.drawSequence): DrawOp[] {
    if (!ops.some(op => op.group !== undefined)) return this.orderSlotsByDepth(ops, previous, previousOrder, sequence);
    return orderGroupedDrawOps(
      ops,
      (roots) => this.orderSlotsByDepth(roots, previous?.filter(op => op.group === undefined || (op.groupAnchor && op.parentGroup === undefined)), previousOrder, sequence),
      sequence,
    );
  }

  /** Start after the asset is ready, then play a single DMI cycle. */
  private updateFlicks(now: number, animNow = now): boolean {
    let changed = false;
    for (const [id, flick] of this.flicks) {
      const loaded = icon(flick.icon);
      if (!loaded && !failedIcon(flick.icon) && now - flick.queued < 60000) continue;
      let state = loaded?.meta.states[flick.state];
      if (!state && loaded && flick.kind === 'icon') {
        const firstState = Object.keys(loaded.meta.states)[0];
        if (firstState !== undefined) {
          flick.state = firstState;
          state = loaded.meta.states[firstState];
        }
      }
      if (!state || (flick.playback.start !== undefined && animNow - flick.playback.start >= flickDuration(state))) {
        this.flicks.delete(id);
        changed = true;
      } else if (flick.playback.start === undefined) {
        flick.playback.start = animNow;
        changed = true;
      }
    }
    return changed;
  }

  /** world.time now, from the last 'clock' message (null before one came). */
  serverTime(now = performance.now()): number | null {
    if (!this.clock) return null;
    return this.clock.wt + Math.max(0, now - this.clock.at) / 100 * (this.replayMode ? this.replayRate : 1);
  }

  /** BYOND's legacy info panels (Stat(), stat(), statpanel()): one tab per
   * panel above the verb list; the shown tab is client.statpanel. */

  /** Place each maptext box like its sprite: (maptext_x, maptext_y) from the
   * atom's pixel position in BYOND's bottom-up coordinates.
   * Legacy views use the DOM layer. Pipeline views use it for boxes whose
   * rasterization failed. */
  drawMaptext() {
    const v = this.view;
    if (!v) return;
    this.ensureLayout();
    const list = this.maptexts;
    if (v.pipeline) {
      const mtRev = maptextRevision();
      const scale = this.maptextLayer.getDisplayScale();
      if (!list.length) {
        if (this.maptextLayer.hasDomItems()) this.maptextLayer.update([], false);
        return;
      }
      if (!this.maptextLayer.hasFailedRasters()
          && this.maptextsReadyList === list
          && this.maptextsReadyRev === mtRev
          && this.maptextsReadyScale === scale) {
        if (this.maptextLayer.hasDomItems()) this.maptextLayer.update([], false);
        return;
      }
      const H = this.canvas.height;
      let items: MaptextItem[] | undefined;
      let allCached = true;
      const req = this.maptextReqScratch;
      for (let i = 0; i < list.length; i++) {
        const m = list[i];
        req.html = m.html; req.w = m.w; req.h = m.h;
        if (!this.maptextLayer.hasRaster(req)) {
          // Start decoding even when a cached pipeline frame skips drawing.
          const r = this.maptextLayer.raster(req);
          if (!r || !this.maptextLayer.hasRaster(req)) allCached = false;
        }
        if (!this.maptextLayer.hasFailedRasters() || !this.maptextLayer.rasterFailed(req)) continue;
        allCached = false;
        const op = { id: m.id, tx: m.tx, ty: m.ty, abs: m.abs, px: m.px, py: m.py } as DrawOp;
        const [left, bottom] = this.spriteBox(op);
        const [x, y] = maptextDomPosition(left, bottom, H, m);
        (items ??= []).push({ key: `${m.id}:${i}`, html: m.html, x, y, w: m.w, h: m.h, alpha: m.alpha });
      }
      if (allCached && !this.maptextLayer.hasFailedRasters()) {
        this.maptextsReadyList = list;
        this.maptextsReadyRev = mtRev;
        this.maptextsReadyScale = scale;
      } else {
        this.maptextsReadyList = undefined;
      }
      if (items) this.maptextLayer.update(items, false);
      else if (this.maptextLayer.hasDomItems()) this.maptextLayer.update([], false);
      return;
    }
    const H = this.canvas.height;
    const items: MaptextItem[] = [];
    for (let i = 0; i < list.length; i++) {
      const m = list[i];
      const op = { id: m.id, tx: m.tx, ty: m.ty, abs: m.abs, px: m.px, py: m.py } as DrawOp;
      const [left, bottom] = this.spriteBox(op);
      const [x, y] = maptextDomPosition(left, bottom, H, m);
      items.push({ key: `${m.id}:${i}`, html: m.html, x, y, w: m.w, h: m.h, alpha: m.alpha });
    }
    this.maptextLayer.update(items, true);
  }

  /** Is anything mid-glide at `now`? */
  gliding(now: number): boolean {
    const [sx, sy] = this.view?.eyeStep ?? [0, 0];
    if (this.followCameraOffset[0] !== -sx || this.followCameraOffset[1] !== -sy) return true;
    for (const g of this.glides.values()) if (now - g.t0 < g.ms) return true;
    return false;
  }

  /** Is the camera/eye itself actively gliding at `now` (ignoring background conveyor/mob glides)? */
  private cameraGliding(now: number): boolean {
    const [sx, sy] = this.view?.eyeStep ?? [0, 0];
    if (this.followCameraOffset[0] !== -sx || this.followCameraOffset[1] !== -sy) return true;
    const eyeId = this.view?.eyeId ?? this.view?.mobId;
    if (eyeId !== undefined) {
      const g = this.glides.get(eyeId);
      if (g && now - g.t0 < g.ms) return true;
    }
    return false;
  }

  private getAtomRows(view: ViewMsg): ReadonlyMap<number, Atom> {
    return atomRowMap(view.atoms);
  }

  /** The topmost sprite under the mouse, using its displayed frame and
   * bounds. Mouse-opaque sprites also hit on transparent pixels. */
  hit(ev: Pick<MouseEvent, 'clientX' | 'clientY'>, point?: [number, number]) {
    if (!this.view) return null;
    const [mx, my] = point ?? this.canvasPoint(ev);
    const scene = this.priorPick;
    if (!scene && this.layoutDirty) this.ensureLayout();
    const ops = scene ? (scene.ops ??= scene.resolveOps!()) : this.getMouseOps();
    const groups = scene?.groups ?? this.pickGroups;
    const [phaseX, phaseY] = scene?.phase ?? this.cameraPhase;
    const [cx, cy] = scene?.camera ?? this.cameraOffset;
    const view = scene?.view ?? this.view;
    const sightFlags = view.sightFlags ?? 0;
    let shaded = false;
    if (this.settings.display.sightShade && view.pipeline && !isFullXray(sightFlags) && sightShadeBlocks(view, mx - this.snapPixel(cx,0) - phaseX, my - this.snapPixel(cy,1) - phaseY)) {
      const targets = new Set<string>();
      for (const master of (scene?.masters ?? this.masters).values()) if (master.rt) targets.add(master.rt);
      for (const target of targets) if (isGameColorPlate(target, targets)) { shaded = true; break; }
    }
    const atomsById = shaded && sightFlags ? this.getAtomRows(view) : undefined;
    let fallbackHit: {
      op: DrawOp;
      ops: DrawOp[];
      id: number;
      ix: number;
      iy: number;
      vx: number | undefined;
      vy: number | undefined;
      grabX: number;
      grabY: number;
      now: number;
    } | null = null;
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
          if (group.target?.startsWith('*')) return null;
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
      let visX: number | undefined, visY: number | undefined;
      if (op.transform) {
        const visHalfW = (Math.abs(op.transform[0]) * w + Math.abs(op.transform[1]) * h) / 2;
        const visHalfH = (Math.abs(op.transform[3]) * w + Math.abs(op.transform[4]) * h) / 2;
        visX = Math.floor(x - (left + w / 2 + op.transform[2] - visHalfW));
        visY = Math.floor(y - (bottom + h / 2 + op.transform[5] - visHalfH));
      }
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
        return { op, ops, id, ix: reportX, iy: reportY, vx: visX, vy: visY, grabX: mx - left, grabY: my - bottom, now: scene?.now ?? this.frameNow };
      };
      if (ix < 0 || iy < 0 || ix >= w || iy >= h) continue;
      if (op.mo === 2) return hit();
      if (!ic) {
        if (op.icon && op.mo === 1 && !fallbackHit) fallbackHit = hit();
        continue;
      }
      const st = ic.meta.states[op.state] ?? ic.meta.states[''];
      if (!st) continue;
      const cols = ic.meta.cols;
      const sampleNow = scene?.now ?? this.frameNow;
      const idx = opFrameIndex(st, op, this.peekAnimClock(sampleNow), false, !!st.movement && !op.screen && this.isAtomMoving(op.id, sampleNow));
      const sx = (idx % cols) * w + ix;
      const sy = Math.floor(idx / cols) * h + (h - 1 - iy);
      if (alphaAt(ic.img, sx, sy, op.colors) > 0) return hit();
    }
    return fallbackHit;
  }

  private flushPendingMove(now: number) {
    const pending = this.pendingMovePayload;
    this.pendingMovePayload = undefined;
    this.pendingMoveFlushAt = Infinity;
    if (!pending || !this.hoverPoint || this.hovered !== pending.msg.id || this.mousePress?.dragging) return;
    this.lastMoveSendMs = now;
    this.lastMoveSent = pending.sent;
    this.send(pending.msg);
  }

  private updateHover(now = performance.now()) {
    if (this.mousePress?.dragging) {
      this.pendingMovePayload = undefined;
      this.pendingMoveFlushAt = Infinity;
      return;
    }
    const point = this.hoverPoint;
    if (!point) return;
    const canvasPoint = this.canvasPoint(point);
    const [mx, my] = canvasPoint;
    this.mouse = [Math.floor(mx), Math.floor(this.canvas.height - my)];
    const inside = mx >= 0 && my >= 0 && mx < this.canvas.width && my < this.canvas.height;
    const h = inside ? this.hit(point, canvasPoint) : null;
    const id = h?.id ?? 0;
    const ix = (h?.ix ?? 15) + 1;
    const iy = (h?.iy ?? 15) + 1;
    const vis = h?.vx !== undefined && h?.vy !== undefined ? { vx: h.vx + 1, vy: h.vy + 1 } : {};
    const base = { ix, iy, ...vis,
      shift: point.shiftKey, ctrl: point.ctrlKey, alt: point.altKey, sl: screenLoc(mx, my) };
    if (id !== this.hovered) {
      if (this.hovered) this.send({ t: 'mouse_exited', id: this.hovered, ...base });
      if (id) this.send({ t: 'mouse_entered', id, ...base });
      this.hovered = id;
      this.lastMoveSent = id ? [id, ix, iy, vis.vx, vis.vy] : undefined;
      this.lastMoveSendMs = now;
      this.pendingMovePayload = undefined;
      this.pendingMoveFlushAt = Infinity;
      return;
    }
    if (!id) {
      this.pendingMovePayload = undefined;
      this.pendingMoveFlushAt = Infinity;
      return;
    }
    const isScreen = !!h?.op.screen;
    const isWorldTurf = !isScreen && !!this.view && this.getAtomRows(this.view).get(id)?.[3] === 0;
    const minDelta = isWorldTurf ? 2 : 1;
    const prev = this.lastMoveSent;
    if (prev && prev[0] === id) {
      const dx = Math.abs(ix - prev[1]);
      const dy = Math.abs(iy - prev[2]);
      const dvx = vis.vx !== undefined && prev[3] !== undefined ? Math.abs(vis.vx - prev[3]) : (vis.vx !== prev[3] ? minDelta : 0);
      const dvy = vis.vy !== undefined && prev[4] !== undefined ? Math.abs(vis.vy - prev[4]) : (vis.vy !== prev[4] ? minDelta : 0);
      if (Math.max(dx, dy, dvx, dvy) < minDelta) {
        this.pendingMovePayload = undefined;
        this.pendingMoveFlushAt = Infinity;
        return;
      }
    }
    const minInterval = isScreen ? 50 : 120;
    const elapsed = now - this.lastMoveSendMs;
    if (elapsed >= 0 && elapsed < minInterval) {
      this.pendingMovePayload = {
        msg: { t: 'mouse_move', id, ...base },
        sent: [id, ix, iy, vis.vx, vis.vy],
      };
      this.pendingMoveFlushAt = this.lastMoveSendMs + minInterval;
      return;
    }
    this.lastMoveSendMs = now;
    this.lastMoveSent = [id, ix, iy, vis.vx, vis.vy];
    this.pendingMovePayload = undefined;
    this.pendingMoveFlushAt = Infinity;
    this.send({ t: 'mouse_move', id, ...base });
  }

  /** Send a click as BYOND reports it: icon-x/y, button, modifiers, screen-loc. */
  sendClick(ev: MouseEvent, button: 'left' | 'right' | 'middle', double = false) {
    const h = this.hit(ev);
    if (!h || !this.view) return;
    const [mx, my] = this.canvasPoint(ev);
    const sl = screenLoc(mx, my);
    if (!double && this.settings.display.clickRipples && this.ws?.readyState === WebSocket.OPEN) {
      const [wx, wy] = this.viewOrigin();
      const pulseNow = performance.now();
      this.pulseActiveUntil = Math.max(this.pulseActiveUntil, pulseNow + 250);
      this.feedback.pulse(pulseNow, () => {
        const [x, y] = this.viewOrigin();
        return this.feedbackPosition(h.op.screen ? mx : mx + wx - x, h.op.screen ? my : my + wy - y);
      });
      this.requestDraw();
    }
    const vis = h.vx !== undefined && h.vy !== undefined ? { vx: h.vx + 1, vy: h.vy + 1 } : {};
    this.send({ t: 'click', id: h.id, ix: h.ix + 1, iy: h.iy + 1, ...vis, button, shift: ev.shiftKey, ctrl: ev.ctrlKey, alt: ev.altKey, sl, double });
  }

  private feedbackPosition(x: number, y: number): [number, number] {
    return [100 * x / this.canvas.width, 100 * (1 - y / this.canvas.height)];
  }

  private rasterViewOrigin(): [number, number] {
    const { cx, cy, rx, ry } = this.view!;
    return [(cx - rx) * TILE - this.snapPixel(this.cameraOffset[0],0), (cy - ry) * TILE - this.snapPixel(this.cameraOffset[1],1)];
  }

  private viewOrigin(): [number, number] {
    const [x, y] = this.rasterViewOrigin();
    return [x - this.cameraPhase[0], y - this.cameraPhase[1]];
  }

  sendMouse(
    ev: MouseEvent,
    t: 'mouse_down' | 'mouse_up' | 'mouse_drag' | 'mouse_drop',
    button: 'left' | 'right' | 'middle',
    hitOverride?: ReturnType<Game['hit']> | null,
  ) {
    let h: ReturnType<Game['hit']> | null;
    if (hitOverride !== undefined) {
      h = hitOverride;
    } else {
      const rect = this.getCanvasRect();
      const inside = ev.clientX >= rect.left && ev.clientX < rect.right && ev.clientY >= rect.top && ev.clientY < rect.bottom;
      h = inside ? this.hit(ev) : null;
    }
    let [mx, my] = this.canvasPoint(ev);
    if (t === 'mouse_drag' || t === 'mouse_drop') {
      mx = Math.max(0, Math.min(Math.max(0, this.canvas.width - 1e-6), mx));
      my = Math.max(0, Math.min(Math.max(0, this.canvas.height - 1e-6), my));
    }
    const sl = screenLoc(mx, my);
    const vis = h?.vx !== undefined && h?.vy !== undefined ? { vx: h.vx + 1, vy: h.vy + 1 } : {};
    this.send({ t, id: h?.id ?? 0, ix: (h?.ix ?? 15) + 1, iy: (h?.iy ?? 15) + 1, ...vis, button, shift: ev.shiftKey, ctrl: ev.ctrlKey, alt: ev.altKey, sl });
    return h;
  }

  private iconFrame(op: DrawOp, now: number, startPlayback = true, animNow = this.peekAnimClock(now)) {
    const ic = icon(op.icon);
    const state = ic && (ic.meta.states[op.state] ?? ic.meta.states['']);
    if (!ic || !state) return null;
    const { w, h, cols } = ic.meta;
    const frame = opFrameIndex(state, op, animNow, startPlayback, !!state.movement && !op.screen && this.isAtomMoving(op.id, now));
    return { image: tint(ic.img, frame % cols * w, Math.floor(frame / cols) * h, w, h, op.colors), sw: w, sh: h };
  }

  setDragGhostEnabled(enabled: boolean): void {
    this.dragGhostEnabled = enabled;
    if (!enabled) this.clearDragPreview();
  }

  private isDragGhostEnabled(): boolean {
    return this.dragGhostEnabled && this.settings.display.dragGhost !== false;
  }

  private appReportsDragPointer(app: App | undefined, depth = 0): boolean {
    if (!app) return false;
    if (app.dp !== undefined) return true;
    if (depth >= 8) return false;
    return Boolean(
      app.o?.some(c => this.appReportsDragPointer(c, depth + 1)) ||
      app.u?.some(c => this.appReportsDragPointer(c, depth + 1)),
    );
  }

  private findVisDragPointer(app: App | undefined, targetId: number, depth = 0): number | undefined {
    if (!app) return undefined;
    if (app.vi === targetId) return app.dp;
    if (depth >= 8) return undefined;
    for (const list of [app.o, app.u]) {
      if (!list) continue;
      for (const child of list) {
        const found = this.findVisDragPointer(child, targetId, depth + 1);
        if (found !== undefined) return found;
      }
    }
    return undefined;
  }

  private canPreviewDrag(source: NonNullable<ReturnType<Game['hit']>>): boolean {
    if (!this.isDragGhostEnabled() || this.hasCustomMapCursor || source.op.grid) return false;
    const targetId = source.op.hitId ?? source.id;
    let dp: number | undefined;
    if (source.op.screen) {
      dp = this.view?.screen.find(s => s[0] === targetId)?.[3]?.dp;
      if (dp === undefined && this.view) {
        for (const s of this.view.screen) {
          dp = this.findVisDragPointer(s[3], targetId);
          if (dp !== undefined) break;
        }
      }
    } else {
      dp = this.view?.atoms.find(a => a[0] === targetId)?.[5]?.dp;
      if (dp === undefined && this.view) {
        for (const a of this.view.atoms) {
          dp = this.findVisDragPointer(a[5], targetId);
          if (dp !== undefined) break;
        }
      }
    }
    if (dp !== undefined) return dp !== 0 && (source.op.mo ?? 1) > 0;
    const viewHasDp = Boolean(
      this.view?.atoms.some(a => this.appReportsDragPointer(a[5])) ||
      this.view?.screen.some(s => this.appReportsDragPointer(s[3])),
    );
    if (viewHasDp) return false;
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

  private cancelMousePress(suppressClick = true) {
    const press = this.mousePress;
    if (!press) return;
    this.mousePress = null;
    try { this.canvas.releasePointerCapture(press.pointerId); } catch {}
    this.clearDragPreview();
    if (suppressClick) {
      this.suppressClick = true;
      this.suppressDblClick = true;
    }
    if (press.dragging) {
      this.send({ t: 'mouse_drop', id: 0, button: press.button });
      if (this.hoverPoint) this.hoverPending = true;
    }
    this.send({ t: 'mouse_up', id: 0, button: press.button });
  }

  protected refreshInputMode() {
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
        this.requestDraw();
        this.send({ t: 'move', dir, seq: this.nextMoveSeq() });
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
        else this.toggleInspector();
        this.requestDraw();
        return true;
      },
    });
    this.refreshInputMode();
    bindCommandBar(cmd, line => {
      if (this.ws?.readyState !== WebSocket.OPEN) return false;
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
      const x = mx - this.snapPixel(camera[0],0) - phase[0], y = my - this.snapPixel(camera[1],1) - phase[1];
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
    const buttonBitmask = (button: 'left' | 'right' | 'middle') =>
      button === 'left' ? 1 : button === 'right' ? 2 : 4;
    let popupPress = false;
    this.canvas.addEventListener('pointerdown', (e) => {
      popupPress = e.button === 2 && wantsMenu(e);
      if (popupPress) {
        if (this.mousePress) {
          const prevMask = buttonBitmask(this.mousePress.button);
          const buttonsKnown = typeof e.buttons === 'number' && (e.buttons > 0 || this.mousePress.trackButtons);
          if (buttonsKnown && (e.buttons & prevMask) === 0) this.cancelMousePress(false);
        }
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
      if (e.button < 0 || e.button > 2) return;
      const button = mouseButton(e);
      if (this.mousePress) {
        const prevMask = buttonBitmask(this.mousePress.button);
        const buttonsKnown = typeof e.buttons === 'number' && (e.buttons > 0 || this.mousePress.trackButtons);
        const prevReleased = button === this.mousePress.button || (buttonsKnown && (e.buttons & prevMask) === 0);
        if (!prevReleased) return;
        this.cancelMousePress(false);
      }
      this.suppressClick = false;
      this.suppressDblClick = false;
      let source = this.sendMouse(e, 'mouse_down', button);
      let previewReady = false;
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
        previewReady = true;
      }
      const [lx, ly] = this.canvasPoint(e);
      try { this.canvas.setPointerCapture(e.pointerId); } catch {}
      this.mousePress = {
        button,
        trackButtons: typeof e.buttons === 'number' && (e.buttons & buttonBitmask(button)) !== 0,
        x: e.clientX, y: e.clientY, lx, ly, downAt: performance.now(),
        dragging: false, previewReady, pointerId: e.pointerId,
        lastDragId: undefined, lastDragAt: -Infinity, source,
      };
    });
    window.addEventListener('pointermove', (e) => {
      const press = this.mousePress;
      if (!press || e.pointerId !== press.pointerId) return;
      if (press.trackButtons && typeof e.buttons === 'number' && (e.buttons & buttonBitmask(press.button)) === 0) {
        this.cancelMousePress(false);
        return;
      }
      if (!press.source) return;
      const dist = Math.hypot(e.clientX - press.x, e.clientY - press.y);
      if (!press.dragging) {
        if (dist < (press.button === 'left' ? 6 : 3)) return;
        if (press.button === 'left') {
          const [lx, ly] = this.canvasPoint(e);
          if (Math.hypot(lx - press.lx, ly - press.ly) <= 5) return;
        }
        press.dragging = true;
        this.pendingMovePayload = undefined;
        this.pendingMoveFlushAt = Infinity;
        document.body.classList.add('map-dragging');
      }
      const now = performance.now();
      if (press.dragging && press.button === 'left' && press.previewReady && !this.dragPreview &&
          !this.hasCustomMapCursor && this.isDragGhostEnabled() && this.canPreviewDrag(press.source)) {
        if (press.source.op.screen || (dist >= 12 && (now - press.downAt) >= 80)) {
          this.startDragPreview(press.source);
        }
      }
      const rect = this.getCanvasRect();
      const inside = e.clientX >= rect.left && e.clientX < rect.right && e.clientY >= rect.top && e.clientY < rect.bottom;
      const h = inside ? this.hit(e) : null;
      const targetId = h?.id ?? 0;
      if (press.lastDragId === undefined || targetId !== press.lastDragId || now - press.lastDragAt >= 1000 / 30) {
        press.lastDragId = targetId;
        press.lastDragAt = now;
        this.sendMouse(e, 'mouse_drag', press.button, h);
      }
      this.moveDragPreview(e);
    });
    window.addEventListener('pointerup', (e) => {
      const press = this.mousePress;
      if (!press || e.pointerId !== press.pointerId) return;
      const button = mouseButton(e);
      if (button !== press.button) return;
      try { this.canvas.releasePointerCapture(press.pointerId); } catch {}
      if (press.dragging) {
        this.sendMouse(e, 'mouse_drop', button);
        if (this.hoverPoint) this.hoverPending = true;
      }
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
      this.hoverPending = true;
      this.requestDraw();
    });
    this.canvas.addEventListener('mouseleave', () => {
      if (this.hovered) this.send({ t: 'mouse_exited', id: this.hovered, ix: 16, iy: 16 });
      this.hovered = 0;
      this.lastMoveSent = undefined;
      this.pendingMoveFlushAt = Infinity;
      this.pendingMovePayload = undefined;
      this.hoverPoint = undefined;
      this.hoverPending = false;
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
      this.cancelMousePress(false);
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
      if (!document.hidden) {
        this.requestDraw();
        return;
      }
      this.feedback.clearPulses();
      this.cancelMousePress(false);
    });
    window.addEventListener('focus', () => {
      if (!this.rafPending && this.view) this.requestDraw();
    });
    window.addEventListener('keydown', () => {
      if (!this.rafPending && this.view) this.requestDraw();
    }, { passive: true });
    document.addEventListener('pointerdown', () => {
      if (!this.rafPending && this.view) this.requestDraw();
    }, { passive: true });
    window.addEventListener('message', (e) => {
      // Only our own browse() windows may send Topic() calls.
      const from = this.findWindowBySource(e.source);
      if (!from) return;
      this.handleWindowMessage(from, e.data, from.popout?.frame.contentWindow === e.source);
    });
    $<HTMLSelectElement>('live-locale').addEventListener('change', (e) => {
      const locale = (e.target as HTMLSelectElement).value as Locale;
      setLocale(locale);
      this.send({ t: 'locale', locale });
    });
  }

  protected override onPopoutFrameMessage(from: GameWindow, data: unknown): void {
    this.handleWindowMessage(from, data, true);
  }

  private handleWindowMessage(from: GameWindow, rawData: unknown, fromPopout: boolean): void {
    if (!rawData || typeof rawData !== 'object') return;
    const data = rawData as Record<string, any>;
    const activeFrame = fromPopout && from.popout ? from.popout.frame : from.frame;
    const state = this.frameOutput.get(activeFrame);
    if ('dmrunReleaseDirections' in data) {
      if (from.selfManaged && state && state.gen === data.generation &&
          data.dmrunReleaseDirections === true && Object.keys(data).length === 2) this.panelKeys.release(state);
      return;
    }
    if ('dmrunWalk' in data) {
      if (!from.selfManaged || !isIframeWalkMessage(data, state?.gen)) return;
      if (!data.dmrunWalk || (this.shown(from) && (fromPopout ? !from.popout?.closed : (!from.frame.inert && !from.box.inert)))) {
        this.input.setFrameWalk(activeFrame, data.dmrunWalk);
      }
      return;
    }
    if (state && data.dmrunDocumentLoaded === state.gen) {
      state.ready = true;
      if (from.id === 'tooltip') this.syncTooltipFonts(from);
      this.postBox(from);
      this.postToWindowFrame(from, { dmrunMuted: this.settings.audio.muted });
      for (const item of state.queue.splice(0)) {
        this.postToWindowFrame(from, { dmrunOutput: item, generation: state.gen });
      }
      if (from.docked === 'stat') {
        state.dockReady = true;
        this.showDocked(from);
      }
      this.focusWindowIfRequested(from);
      return;
    }
    if (data.generation !== undefined && data.generation !== state?.gen) return;
    if (data.dmrunEscape === true && state && data.generation === state.gen && from.overlay && this.shown(from) &&
        !document.querySelector('.modal, dialog[open], #player-settings[open], #dm-settings-overlay.open:not(.dm-settings-floating), #dm-settings-overlay.open.dm-settings-focused')) {
      const macro = this.macros.get('ESCAPE');
      if (macro) {
        this.cancelMousePress();
        this.runCommand(macro.command, 'Escape');
      }
    }
    if (isIframeHotkeyPayload(data.dmrunHotkey) && state && data.generation === state.gen &&
        !document.hidden && !document.querySelector('.modal, dialog[open], #player-settings[open], #dm-settings-overlay.open:not(.dm-settings-floating), #dm-settings-overlay.open.dm-settings-focused')) {
      const hk = data.dmrunHotkey;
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
    if (!fromPopout && data.dmrunFocus === true && state && data.generation === state.gen && !from.box.inert) {
      this.clearFrameHostSelection(from.frame);
      this.floating.focus(from.id);
    }
    if (!fromPopout && !from.popout && 'dmrunDragZone' in data && isDragZonePayload(data.dmrunDragZone) && state && data.generation === state.gen &&
        from.selfManaged && !from.docked && !from.overlay && !from.utility) {
      this.updateWindowDragStrip(from, data.dmrunDragZone);
    }
    if (!fromPopout && !from.popout && isIframeDragStartPayload(data.dmrunDragStart) && state && data.generation === state.gen &&
        from.selfManaged && !from.docked && !from.overlay && !from.utility && !from.box.inert && this.shown(from)) {
      this.startIframeDrag(from, state, data.dmrunDragStart);
    }
    if (!fromPopout && isIframeDragMovePayload(data.dmrunDragMove) && state && data.generation === state.gen &&
        this.activeIframeDrag?.windowId === from.id) {
      const move = data.dmrunDragMove;
      if (typeof move.dx === 'number' && typeof move.dy === 'number') {
        this.activeIframeDrag.moveByDelta(move.dx, move.dy);
      } else if (typeof move.clientX === 'number' && typeof move.clientY === 'number') {
        this.activeIframeDrag.moveByIframeClient(move.clientX, move.clientY, move.seq);
      }
    }
    if (!fromPopout && data.dmrunDragCancel && state && data.generation === state.gen && this.activeIframeDrag?.windowId === from.id) {
      const cancel = typeof data.dmrunDragCancel === 'object' ? data.dmrunDragCancel : null;
      const notify = !!cancel?.notify;
      if (notify && typeof cancel?.dx === 'number' && Number.isFinite(cancel.dx) &&
          typeof cancel?.dy === 'number' && Number.isFinite(cancel.dy)) {
        this.activeIframeDrag.moveByDelta(cancel.dx, cancel.dy);
      }
      this.activeIframeDrag.stop(notify);
    }
    if (from.docked === 'chat' && state && data.generation === state.gen && typeof data.dmrunCommandInput === 'boolean') {
      from.providesInput = data.dmrunCommandInput;
      this.updateCommandBar();
    }
    if (from.docked && state && data.generation === state.gen && isDockedBrowserReadyMessage(data)) {
      state.dockReady = true;
      this.showDocked(from);
    }
    const href = data.dmrunTopic;
    if (typeof href === 'string') this.send({ t: 'topic', href });
    const call = data.dmrunCall;
    if (typeof call === 'string' && data.generation === state?.gen) this.windowCall(from, call, data.geometrySequence);
    if (isSubMapSyncPayload(data.dmrunSubmap) && data.generation === state?.gen) {
      this.applySubMapSync(from, data.dmrunSubmap);
    }
    const lg = data.dmrunLog;
    if (lg && typeof lg.text === 'string') {
      const id = [...this.windows].find(([, w]) => w === from)?.[0];
      (lg.level === 'error' ? console.error : lg.level === 'warn' ? console.warn : console.log)(`[${id}] ${lg.text}`);
    }
    const st = data.dmrunStorage;
    if (st && typeof st.id === 'number') {
      this.postToWindowFrame(from, { dmrunStorageReply: { id: st.id, value: this.storage(st) }, generation: state?.gen });
    }
  }

  private leafIcon(op: DrawOp, load: boolean) {
    const revision = assetRevision();
    const holder = op as CachedDrawOp;
    const cached = holder[LEAF_ICON_SYM];
    if (cached?.revision === revision) return cached;
    const loaded = load ? icon(op.icon) : icons.get(op.icon);
    const state = loaded && (loaded.meta.states[op.state] ?? loaded.meta.states['']);
    if (!loaded || !state) return;
    const leaf = { revision, icon: loaded, state };
    Object.defineProperty(holder, LEAF_ICON_SYM, { value: leaf, configurable: true, writable: true, enumerable: false });
    return leaf;
  }

  /** Compute an op's current DMI frame index at most once per draw() frame. */
  private cachedOpFrame(
    op: DrawOp,
    state: LoadedIcon['meta']['states'][string],
    animNow: number,
    moveNow = animNow,
    moving?: boolean,
  ): number {
    if (state.f <= 1) return opFrameIndex(state, op, animNow, true, false);
    const holder = op as CachedDrawOp;
    const stamp = this.opFrameStamp;
    const cached = holder[FRAME_CACHE_SYM];
    if (cached?.stamp === stamp) return cached.frame;
    const isMoving = moving ?? (!!state.movement && !op.screen && this.isAtomMoving(op.id, moveNow));
    const frame = opFrameIndex(state, op, animNow, true, isMoving);
    if (cached) {
      cached.stamp = stamp;
      cached.frame = frame;
    } else {
      Object.defineProperty(holder, FRAME_CACHE_SYM, {
        value: { stamp, frame },
        configurable: true, writable: true, enumerable: false,
      });
    }
    return frame;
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
      let revision = 0;
      let loading = false;
      for (let i = 0; i < this.ops.length; i++) {
        const op = this.ops[i];
        const rev = assetRevision(op.icon);
        if (rev > revision) revision = rev;
        if (!loading && op.icon && !icons.has(op.icon) && !failedIcon(op.icon)) loading = true;
        const flt = op.filters;
        if (flt) {
          for (let j = 0; j < flt.length; j++) {
            const fIcon = flt[j].icon;
            if (!fIcon) continue;
            const frev = assetRevision(fIcon);
            if (frev > revision) revision = frev;
            if (!loading && !icons.has(fIcon) && !failedIcon(fIcon)) loading = true;
          }
        }
      }
      this.masters.forEach((app) => {
        for (const filter of app.filters ?? []) {
          if (!filter.icon) continue;
          const frev = assetRevision(filter.icon);
          if (frev > revision) revision = frev;
          if (!loading && !icons.has(filter.icon) && !failedIcon(filter.icon)) loading = true;
        }
      });
      this.sceneRevision = revision;
      this.sceneHasLoadingIcons = loading;
    }
    return this.sceneRevision;
  }

  private refreshAnimatedOps(rev: number) {
    const globalAssets = assetRevision();
    if (this.lastAnimOps === this.ops && this.lastAnimAssetRev === rev) {
      this.lastAnimGlobalAssets = globalAssets;
      return;
    }
    this.lastAnimOps = this.ops;
    this.lastAnimAssetRev = rev;
    this.lastAnimGlobalAssets = globalAssets;
    this.nextDmiFrameAt = -Infinity;
    this.opFrameScannedAt = -Infinity;
    this.opFrameScannedAnimNow = -Infinity;
    const animated: DrawOp[] = [];
    const indexMap = this.animatedOpIndex;
    indexMap.clear();
    for (let i = 0; i < this.ops.length; i++) {
      const op = this.ops[i];
      if (op.groupAnchor) continue;
      const ic = icons.get(op.icon);
      const state = ic && (ic.meta.states[op.state] ?? ic.meta.states['']);
      if (state && state.f > 1) {
        indexMap.set(op, animated.length);
        animated.push(op);
      }
    }
    this.animatedOps = animated;
  }

  private recordFrame(now: number, backend: string, drawMs?: number) {
    if (drawMs !== undefined) this.reportGpuInfo(backend === 'canvas' ? canvasGpuInfo : this.gpu?.gpuInfo);
    const movement = this.devtools.movement;
    const v = this.view;
    if (movement && !document.hidden && v) {
      const at = performance.now();
      if (drawMs === undefined) movement.skipSubmit(at, this.frameDecision);
      else movement.submit(at, v.cx * TILE - this.snapPixel(this.cameraOffset[0],0) - this.cameraPhase[0],
        v.cy * TILE - this.snapPixel(this.cameraOffset[1],1) - this.cameraPhase[1]);
    }
    this.devtools.recordFrame(now, drawMs ?? 0, drawMs !== undefined, backend, this.ops.length, this.emitters.size, this.maptexts.length);
    const isGpuBackend = backend === 'webgl' || backend === 'webgpu';
    if (isGpuBackend && this.frameDecision === 'backpressure') {
      const gpuMs = this.gpu?.kind === backend ? this.gpu.lastGpuMs : undefined;
      if (gpuMs === undefined) {
        this.gpuSlowStreak++;
        this.gpuFastStreak = 0;
        if (this.gpuSlowStreak >= 6) this.gpuAdaptiveFast = true;
      }
      this.lastGpuFrameAt = now;
      this.lastFrameBackpressure = true;
    } else if (drawMs !== undefined && isGpuBackend) {
      const wasBackpressure = this.lastFrameBackpressure;
      this.lastGpuFrameAt = now;
      this.lastFrameBackpressure = false;
      const gpuMs = this.gpu?.kind === backend ? this.gpu.lastGpuMs : undefined;
      // When hardware GPU timing (`lastGpuMs`) is unavailable (WebGL2 with telemetry closed or
      // WebGPU without `timestamp-query`), use `drawMs` instead of wall-clock rAF interval so
      // 46-94ms server ticks or browser scheduling gaps never falsely trip `gpuAdaptiveFast` and
      // toggle GI2D/beams off and back on. Genuine GPU saturation still increments `gpuSlowStreak`
      // via `frameDecision === 'backpressure'` above.
      const sampleMs = gpuMs !== undefined ? Math.max(drawMs, gpuMs) : drawMs;
      const fastLimit = gpuMs !== undefined ? 13 : 18.5;
      if (sampleMs > 28) {
        this.gpuSlowStreak++;
        this.gpuFastStreak = 0;
        if (this.gpuSlowStreak >= 6) this.gpuAdaptiveFast = true;
      } else if (gpuMs === undefined && wasBackpressure) {
        // Right after a backpressure skip, keep streak steady instead of decaying on CPU-only drawMs.
      } else if (sampleMs < fastLimit) {
        this.gpuSlowStreak = Math.max(0, this.gpuSlowStreak - 1);
        if (this.gpuAdaptiveFast && ++this.gpuFastStreak >= 180) {
          this.gpuAdaptiveFast = false;
          this.gpuFastStreak = 0;
        }
      } else {
        this.gpuSlowStreak = Math.max(0, this.gpuSlowStreak - 1);
      }
    } else if (!isGpuBackend) {
      this.lastGpuFrameAt = -Infinity;
      this.lastFrameBackpressure = false;
    } else {
      this.lastFrameBackpressure = false;
    }
    this.lastFrameRendered = drawMs !== undefined;
    if (drawMs !== undefined && this.onFrameRendered) {
      try {
        this.onFrameRendered(this.getOutputCanvas());
      } catch { /* ignore transient capture errors */ }
    }
    const wantMeter = (this.settings.display.performanceHud || gameSettingsOpen()) && !document.hidden;
    if (wantMeter) {
      if (!this.performanceMeterActive) {
        this.performanceMeter.reset(now);
        this.performanceMeterActive = true;
      }
      const sample = this.performanceMeter.frame(now, drawMs);
      if (sample) setPerformanceSample(sample);
    } else {
      this.performanceMeterActive = false;
    }
  }

  private reportGpuInfo(gpuInfo?: GpuInfo) {
    if (this.activeGpuInfo === gpuInfo) return;
    this.activeGpuInfo = gpuInfo;
    if (gpuInfo?.renderer) this.canvas.dataset.gpuRenderer = gpuInfo.renderer;
    else delete this.canvas.dataset.gpuRenderer;
    setPlayerMetrics({ gpuInfo, backend: gpuInfo?.backend });
  }

  requestDraw = () => {
    if (this.idleWakeTimer !== undefined) {
      clearTimeout(this.idleWakeTimer);
      this.idleWakeTimer = undefined;
    }
    if (this.rafPending) return;
    this.rafPending = true;
    requestAnimationFrame(this.draw);
  };

  private scheduleIdleWake(delayMs: number) {
    if (this.rafPending) return;
    if (this.idleWakeTimer !== undefined) {
      clearTimeout(this.idleWakeTimer);
      this.idleWakeTimer = undefined;
    }
    const ms = Math.max(1, Math.ceil(delayMs));
    const timer = setTimeout(() => {
      if (this.idleWakeTimer !== timer) return;
      this.idleWakeTimer = undefined;
      this.requestDraw();
    }, ms);
    (timer as unknown as { unref?: () => void }).unref?.();
    this.idleWakeTimer = timer;
  }

  draw = (stamp: number) => {
    this.rafPending = false;
    if (this.idleWakeTimer !== undefined) {
      clearTimeout(this.idleWakeTimer);
      this.idleWakeTimer = undefined;
    }
    let wakeDelayMs: number | undefined;
    try {
      wakeDelayMs = this.drawFrame(stamp);
    } finally {
      if (wakeDelayMs === undefined || wakeDelayMs <= 16) this.requestDraw();
      else if (Number.isFinite(wakeDelayMs)) this.scheduleIdleWake(wakeDelayMs);
    }
  };

  private drawFrame(stamp: number): number | undefined {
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
    const wantMeter = (this.settings.display.performanceHud || gameSettingsOpen()) && !document.hidden;
    if (!v) {
      if (!movement && !this.devtools.isTelemetryOpen && !wantMeter
          && this.webgpuGrace === undefined && !this.pendingWebGPU) {
        return Infinity;
      }
      return;
    }
    // The selected adapter may still be initializing when the first view arrives.
    if (v.pipeline && this.webgpuGrace !== undefined && !this.gpu) return;
    if (this.presentationDpr !== (window.devicePixelRatio || 1)) this.fitCanvas();
    const activeBackend = this.canvas.dataset.renderer || this.gpu?.kind || 'canvas';
    const animNow = this.sampleAnimClock(now);
    const replayPaused = this.replayMode && this._replayRate === 0;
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
    const flicksChanged = this.updateFlicks(now, animNow);
    const edgeEyeId = v.eyeId ?? v.mobId;
    const edgeEyeGlide = edgeEyeId !== undefined ? this.glides.get(edgeEyeId) : undefined;
    const edgeEyeGliding = !!edgeEyeGlide && now < edgeEyeGlide.t0 + edgeEyeGlide.ms;
    const edgeExpired = this.departingAtoms.length > 0
      && !this.followCameraOffset[0] && !this.followCameraOffset[1]
      && !this.cameraOffset[0] && !this.cameraOffset[1]
      && !edgeEyeGliding;
    if (edgeExpired) this.departingAtoms = [];
    const maxLive = this.particleMaxLive(v);
    const worldCamX = v.cx * TILE - this.cameraOffset[0];
    const worldCamY = v.cy * TILE - this.cameraOffset[1];
    let didLayout = false;
    let preAdvancedEmitters: Set<ParticleEmitter> | undefined;
    if (this.hasEdgeAlignedScreen && this.edgeScreenAssetRevision !== assetRevision()) {
      this.layoutDirty = true;
    }
    if (this.layoutDirty) {
      // Advance existing particle emitters BEFORE layout() so layout populates fresh
      // particle slots in a single pass instead of triggering a second layout() right after.
      if (this.emitters.size) {
        preAdvancedEmitters = new Set();
        for (const emitter of this.emitters.values()) {
          emitter.maxLive = maxLive;
          const bindings = this.particleSlots.get(emitter);
          if (emitter.worldCameraLocked) emitter.syncWorldCamera(worldCamX, worldCamY, v.cz, bindings?.[0]?.baseLinear);
          else emitter.clearWorldCamera();
          if (!replayPaused) emitter.advance(now);
          this.dirtyParticleEmitters.delete(emitter);
          preAdvancedEmitters.add(emitter);
        }
      }
      this.ensureLayout(now);
      didLayout = true;
    }
    let particleLayout = false;
    let particleRevision: number | undefined;
    const particleAssetsChanged = this.emitters.size > 0 && this.particleAssetRevision !== assetRevision();
    if (particleAssetsChanged) this.particleAssetRevision = assetRevision();
    for (const emitter of this.emitters.values()) {
      if (preAdvancedEmitters?.has(emitter)) continue;
      emitter.maxLive = maxLive;
      const bindings = this.particleSlots.get(emitter);
      const cameraShifted = emitter.worldCameraLocked
        ? emitter.syncWorldCamera(worldCamX, worldCamY, v.cz, bindings?.[0]?.baseLinear)
        : (emitter.clearWorldCamera(), false);
      const burstDirty = this.dirtyParticleEmitters.delete(emitter);
      if (replayPaused && !burstDirty && !cameraShifted && !particleAssetsChanged) continue;
      const stepped = emitter.advance(now);
      const live = emitter.hasLiveParticles();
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
    if (particleLayout || (!didLayout && (flicksChanged || edgeExpired || this.glideSideDepthChanged(v, now) ||
        animationChanged && (this.lastAnimationSample ?? -Infinity) < this.structuralAnimationEnd))) {
      this.layout(v, now);
      didLayout = true;
    } else if (!didLayout && animationChanged) {
      this.updateAnimations(wt);
    }
    const subMapsAnimChanged = animationChanged || (didLayout && wt !== null && wt < this.animEnd);
    if (this.subMaps.size) this.drawSubMaps(now, subMapsAnimChanged);
    // Sub-pixel relay presentation shifts the entire game plate in physical pixels.
    // Only enable it for detached observers (when the followed eye sprite is not drawn
    // inside the world plate), because the followed player sprite is rasterized onto the
    // integer-pixel overscan plate and fractional relay panning would shift the centered
    // player sprite backward by up to 1 map pixel on every integer pixel crossing.
    this.phaseRelay = this.physicalCamera && !this.drawsEye && this.gpu && v.pipeline && this.gpuMode !== 'canvas' &&
      (!this.canvas.dataset.renderer || this.canvas.dataset.renderer === this.gpu.kind)
      ? this.physicalCameraRelay() : undefined;
    this.cameraPhase = this.phaseRelay ? this.sampleCameraPhase() : [0, 0];
    // A visible eye must be rasterized separately from the camera on discrete/WebGPU
    // devices. Skip supersampled physical world planes on Performance preset, pixel
    // reconstruction upscalers (sharp-bilinear/xbr-lite need native texels), and
    // non-discrete WebGL2 adapters (e.g. Intel UHD iGPUs) where 10x FBO fillrate
    // collapses frame rate.
    const q = this.settings.quality;
    const allowPhysicalRaster = this.physicalCamera && !this.phaseRelay && !!this.gpu && v.pipeline && this.gpuMode !== 'canvas'
      && q.preset !== 'performance' && !q.reducePlaneFilters && !reconstructsWorldPixels(q)
      && this.gpu.gpuInfo?.tier === 'discrete'
      && !this.gpuAdaptiveFast;
    this.rasterScale = allowPhysicalRaster
      ? [Math.min(2, Math.max(1, this.presentationSize.width / this.canvas.width)),
        Math.min(2, Math.max(1, this.presentationSize.height / this.canvas.height))]
      : [1, 1];
    const moved = this.frameMotion.sample(v, this.cameraOffset, this.glides, now, this.cameraPhase, this.rasterScale);
    const cameraAt = movement && !document.hidden ? performance.now() : undefined;
    if (movement && cameraAt !== undefined) {
      const detailGlide = movement.samplingViewDetail && v.eyeId !== undefined ? this.glides.get(v.eyeId) : undefined;
      const glideSample = !detailGlide ? 'none' : now < detailGlide.t0 && 'before' in detailGlide && detailGlide.before
        ? 'prior' : now <= detailGlide.t0 ? 'anchor' : now < detailGlide.t0 + detailGlide.ms ? 'slide' : 'settled';
      const active = glideSample !== 'none' && glideSample !== 'settled';
      movement.sampleCamera(cameraAt, v.cx * TILE - this.snapPixel(this.cameraOffset[0],0) - this.cameraPhase[0],
        v.cy * TILE - this.snapPixel(this.cameraOffset[1],1) - this.cameraPhase[1], now, active,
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
    const canSkipAnimScan = this.nextDmiFrameAt > -Infinity
      && animNow >= this.lastAnimScanNow
      && animNow < this.nextDmiFrameAt;
    if (!canSkipAnimScan) {
      this.opFrameStamp++;
      this.lastAnimScanNow = animNow;
      this.animatedOpScans++;
      let earliest = Infinity;
      if (this.frameIndices.length < this.animatedOps.length) this.frameIndices = new Int32Array(this.animatedOps.length);
      for (let i = 0; i < this.animatedOps.length; i++) {
        const op = this.animatedOps[i];
        const ic = icons.get(op.icon)!;
        const state = (ic.meta.states[op.state] ?? ic.meta.states[''])!;
        const moving = !!state.movement && !op.screen && this.isAtomMoving(op.id, now);
        const frame = this.cachedOpFrame(op, state, animNow, now, moving);
        if (frame !== this.frameIndices[i]) framesChanged = true;
        this.frameIndices[i] = frame;
        if (earliest > -Infinity) {
          if (moving) {
            earliest = -Infinity;
          } else {
            const nextAt = nextOpFrameAt(state, op, animNow, false);
            if (nextAt < earliest) earliest = nextAt;
          }
        }
      }
      this.nextDmiFrameAt = earliest;
      this.opFrameScannedAt = now;
      this.opFrameScannedAnimNow = animNow;
    }
    const maptextChanged = this.lastMaptextRevision !== maptextRevision();
    const deferredAssets = deferredUploadRevision();
    const spritesChanged = moved || this.lastPipelineOps !== this.ops ||
      this.lastPipelineAssets !== assets || this.lastDeferredRevision !== deferredAssets || framesChanged;
    if (timing) {
      const at = performance.now();
      timing.assetsMs = at - stageAt;
      stageAt = at;
    }
    // Re-pick with the geometry sampled for this frame. Explicit pointer/geometry updates
    // stay immediate; passive glide/layout/animation re-picks throttle while walking so
    // holding movement keys does not spam hover hit-testing + canvas alphaAt readbacks.
    const layoutChanged = this.layoutSeq !== this.lastHoverLayoutSeq;
    const walking = this.walking(now);
    const hoverInterval = walking ? 250 : 48;
    if (this.hoverPending || this.hoverGeometryChanged || (!walking && layoutChanged)
        || ((layoutChanged || spritesChanged) && Math.abs(now - this.lastAutoHoverAt) >= hoverInterval)) {
      this.hoverPending = false;
      this.lastHoverLayoutSeq = this.layoutSeq;
      this.updateHover(now);
      this.lastAutoHoverAt = now;
    } else if (this.pendingMovePayload && (now >= this.pendingMoveFlushAt || now < this.lastMoveSendMs)) {
      if ((layoutChanged || spritesChanged) && (!walking || Math.abs(now - this.lastAutoHoverAt) >= hoverInterval)) {
        this.lastHoverLayoutSeq = this.layoutSeq;
        this.updateHover(now);
        this.lastAutoHoverAt = now;
      } else {
        this.flushPendingMove(now);
      }
    }
    this.hoverGeometryChanged = false;
    if (timing) timing.hoverMs = performance.now() - stageAt;
    const hasDustBeams = this.gpu && this.gpuMode !== 'canvas' && v.pipeline && this.settings.quality.dustDensity > 0 && hasBeams(this.settings.quality, v.lights);
    // When stationary, pace drifting dust motes to ~15 Hz (and skip under GPU slow-frame guard)
    // instead of forcing full-screen post-processing at 60-144 Hz while standing still.
    const dustTick = hasDustBeams ? Math.floor(animNow / 66) : -1;
    const driftingDust = !!(hasDustBeams && !this.gpuAdaptiveFast
      && (spritesChanged || maptextChanged || dustTick !== this.lastDustTick));
    if (!this.gpu?.deviceLost && !spritesChanged && !maptextChanged && !driftingDust) {
      const isGliding = this.gliding(now);
      this.frameDecision = isGliding ? 'between-pixels' :
        this.input?.directionHeld ? 'awaiting-step' : 'stationary';
      this.recordFrame(now, activeBackend);
      if (this.frameDecision === 'stationary') {
        const canSleep =
          !this.layoutDirty &&
          !isGliding &&
          !this.departingAtoms.length &&
          !this.emitters.size &&
          !this.flicks.size &&
          !this.subMaps.size &&
          !animationChanged &&
          !(wt !== null && wt < this.animEnd) &&
          !this.input?.directionHeld &&
          !(this.input?.movementDirection) &&
          !this.hoverPending &&
          !this.hoverGeometryChanged &&
          !this.pendingMovePayload &&
          performance.now() >= this.pulseActiveUntil &&
          !this.maptextLayer.hasPendingWork() &&
          !this.atlasPrefetch.hasPending() &&
          !this.sceneHasLoadingIcons &&
          !this.pendingWebGPU &&
          this.webgpuGrace === undefined &&
          !this.gpu?.deviceLost &&
          !movement &&
          !this.devtools.isTelemetryOpen &&
          !wantMeter &&
          !(this.replayMode && this._replayRate !== 0) &&
          this.nextDmiFrameAt !== -Infinity;
        if (canSleep) {
          let nextDelay = Infinity;
          if (!replayPaused) {
            if (Number.isFinite(this.nextDmiFrameAt)) {
              nextDelay = Math.min(nextDelay, Math.max(0, this.nextDmiFrameAt - animNow));
            }
            if (hasDustBeams && !this.gpuAdaptiveFast) {
              nextDelay = Math.min(nextDelay, Math.max(0, (dustTick + 1) * 66 - animNow));
            }
          }
          if (this.viewRescue?.capable && this.viewRescue.proactive) {
            nextDelay = Math.min(nextDelay, 4000);
          }
          if (nextDelay > 16) return nextDelay;
        }
      }
      return;
    }
    if (driftingDust) this.lastDustTick = dustTick;
    this.frameDecision = moved ? 'motion' : 'scene';
    this.frameMotion.submitted();
    this.lastPipelineOps = this.ops;
    this.lastPipelineAssets = assets;
    this.lastDeferredRevision = deferredAssets;
    this.lastMaptextRevision = maptextRevision();
    if (v.pipeline) {
      this.maptextLayer.beginFrame(true, walking ? 3 : 6, walking ? 6 : 12);
      let inGpu = false;
      try {
        if (timing) stageAt = performance.now();
        inGpu = this.gpuMode === 'canvas' ? this.setFallback() : this.drawGPUPipeline(now, timing);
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
      } finally {
        this.maptextLayer.endFrame();
      }
      if (ordinaryEye(v) && !this.surfaceFov) {
        this.presentedSurfaces = { view: v, now, offset: [
          this.snapPixel(this.cameraOffset[0],0) + this.cameraPhase[0],
          this.snapPixel(this.cameraOffset[1],1) + this.cameraPhase[1],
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
      const idx = opFrameIndex(st, op, animNow, true, !!st.movement && !op.screen && this.isAtomMoving(op.id, now));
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
  }

  protected whenWingetReady(controls: string[], props: string[], reply: () => void): void {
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

  protected mapHardwareMode(): boolean {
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
    this.rasterScale=[1,1];
    this.gpuSlowStreak = 0;
    this.gpuFastStreak = 0;
    this.gpuAdaptiveFast = false;
    this.lastGpuFrameAt = -Infinity;
    this.cancelWebGPURequest();
    if (this.fogGridSurface) {
      this.gpu?.destroy(this.fogGridSurface);
      this.fogGridSurface = undefined;
      this.fogGridPixels = undefined;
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
    this.planeSpriteCache.clear();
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
    this.webgpuGrace = setTimeout(() => {
      this.webgpuGrace = undefined;
      this.requestDraw();
    }, WEBGPU_STARTUP_GRACE_MS);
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
        this.requestDraw();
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
    const { gpuGraph: graph, gpuTextures: textures, gpuSize: size, fogGridSurface: oldFogSurface, fogGridPixels: oldFogPixels, fogGridKey: oldFogKey } = this;
    this.gpuGraph = null;
    this.gpuTextures = null;
    this.fogGridSurface = undefined;
    this.fogGridPixels = undefined;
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
    this.fogGridPixels = oldFogPixels;
    this.fogGridKey = oldFogKey;
    return false;
  }

  private attachGpu(backend: GPUBackend): void {
    this.gpuPlan = undefined;
    this.planeSpriteCache.clear();
    if (this.localLighting) backend.enableLocalLighting?.();
    backend.efficientPostFX = this.search.get('postFX') !== 'off';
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
    if (backend.gpuInfo?.tier === 'integrated' && this.canvas.parentElement) this.fitCanvas();
    this.requestDraw();
  }

  private transformedBoundsYUp(transform: Transform | undefined, x: number, y: number, w: number, h: number, pad: number, originX?: number, originY?: number): [number, number, number, number] {
    if (!transform) {
      const x0 = Math.floor(x - pad), y0 = Math.floor(y - pad);
      return [x0, y0, Math.max(1, Math.ceil(x + w + pad) - x0), Math.max(1, Math.ceil(y + h + pad) - y0)];
    }
    const a = transform[0], b = transform[1], c = transform[2], d = transform[3], e = transform[4], f = transform[5];
    const ox = originX ?? x + w * 0.5, oy = originY ?? y + h * 0.5;
    const lx0 = x - ox, ly0 = y - oy, lx1 = lx0 + w, ly1 = ly0 + h;
    const p0x = ox + a * lx0 + b * ly0 + c, p0y = oy + d * lx0 + e * ly0 + f;
    const p1x = ox + a * lx1 + b * ly0 + c, p1y = oy + d * lx1 + e * ly0 + f;
    const p2x = ox + a * lx0 + b * ly1 + c, p2y = oy + d * lx0 + e * ly1 + f;
    const p3x = ox + a * lx1 + b * ly1 + c, p3y = oy + d * lx1 + e * ly1 + f;
    const left = Math.min(p0x, p1x, p2x, p3x);
    const right = Math.max(p0x, p1x, p2x, p3x);
    const bottom = Math.min(p0y, p1y, p2y, p3y);
    const top = Math.max(p0y, p1y, p2y, p3y);
    const x0 = Math.floor(left - pad), y0 = Math.floor(bottom - pad);
    return [x0, y0, Math.max(1, Math.ceil(right + pad) - x0), Math.max(1, Math.ceil(top + pad) - y0)];
  }

  private renderNodes(
    scene: ReturnType<Game['indexScene']>, sourceId: (name: string) => string,
    spriteFrame: (op: DrawOp) => number | null,
    overscanPlanes?: ReadonlySet<number>,
    frameIndices?: Int32Array,
  ): { nodes: Map<string, RenderNode>; textSurfaces: Set<string> } {
    const { planeOps, spriteTargets, groupAnchors } = scene;
    const textNodes = new Set<string>();
    const worldTextNodes = new Set<string>();
    // A label on the map must preserve the native world and lighting grid
    // even when a display option such as the frame limit makes it Custom.
    const nativeWorld = hasNativeWorldSurfaces(this.settings.quality);
    const wantsTextSurface = (text: MaptextOp) => !nativeWorld || text.screen;
    for (const [plane, texts] of scene.planeTexts) {
      if (texts.some(t => t.screen)) textNodes.add(`plane:${plane}`);
      else if (!nativeWorld && texts.length) worldTextNodes.add(`plane:${plane}`);
    }
    const nodes = new Map<string, RenderNode>();
    // During a glide the camera changes on every frame, while the flattened
    // appearances (including inline resources) last until the next layout.
    // Compare them once per layout and use their small revision in frame keys.
    const previous = this.gpuLayout;
    if (previous?.scene !== scene) {
      const planes: NonNullable<Game['gpuLayout']>['planes'] = new Map();
      for (const [id, ops] of planeOps) {
        const texts = scene.planeTexts.get(id) ?? EMPTY_MAPTEXTS;
        const master = this.masters.get(id);
        const old = previous?.planes.get(id);
        const hasTexts = texts.length > 0;
        if (previous && old && master === previous.scene.masters.get(id)
            && sameItems(ops, previous.scene.planeOps.get(id))
            && sameItems(texts, previous.scene.planeTexts.get(id))) {
          if (!hasTexts) {
            planes.set(id, old);
            continue;
          }
          const [s1, s2] = opSeqsHash(ops, this.drawSequence);
          if (old.hasTexts && old.seqH1 === s1 && old.seqH2 === s2) {
            planes.set(id, old);
            continue;
          }
        }
        const masterKey = master ? (master === old?.master ? old.masterKey : cacheKey(master)) : '';
        const textsHash = hasTexts ? maptextsHash(texts) : '';
        const [seqH1, seqH2] = hasTexts ? opSeqsHash(ops, this.drawSequence) : [0, 0];
        if (!old || old.masterKey !== masterKey || old.hasTexts !== hasTexts
            || old.textsHash !== textsHash || old.seqH1 !== seqH1 || old.seqH2 !== seqH2
            || old.ops.length !== ops.length) {
          planes.set(id, { master, masterKey, textsHash, seqH1, seqH2, hasTexts, ops, revision: ++this.nextLayoutRevision });
          continue;
        }
        let same = true;
        for (let i = 0; i < ops.length; i++) {
          const a = ops[i], b = old.ops[i];
          if (a === b) continue;
          if (!sameDrawOp(a as unknown as Record<string, unknown>, b as unknown as Record<string, unknown>)) {
            same = false;
            break;
          }
        }
        if (same) {
          planes.set(id, { master, masterKey, textsHash, seqH1, seqH2, hasTexts, ops, revision: old.revision });
        } else {
          planes.set(id, { master, masterKey, textsHash, seqH1, seqH2, hasTexts, ops, revision: ++this.nextLayoutRevision });
        }
      }
      this.gpuLayout = { scene, planes };
    }
    const addSources = (sources: string[], op: DrawOp, icons: Map<string, RenderNode>, iconPaths?: Set<string>) => {
      if (iconPaths && op.icon) iconPaths.add(op.icon);
      if (op.source) sources.push(sourceId(op.source));
      if (op.filters?.length) {
        sources.push(...filterSources(op.filters, icons, sourceId, assetRevision));
        if (iconPaths) for (const f of op.filters) if (f.icon) iconPaths.add(f.icon);
      }
    };
    const assets = assetRevision();
    const deferred = deferredUploadRevision();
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
          const iconPaths = new Set<string>();
          addSources(sources, op, icons, iconPaths);
          for (const member of members) addSources(sources, member, icons, iconPaths);
          const selfId = sourceId(name);
          const filteredSources = sources.filter(src => src !== selfId);
          const animated = members.filter(member => spriteFrame(member) !== null);
          input = { scene, assets, deferredRev: deferred, members, texts, planes, sources: filteredSources, icons, iconPaths, animation: -1, key: '', animated };
          this.spriteTargetInputs.set(op, input);
        } else if (input.deferredRev !== deferred) {
          const changed = recentDeferredPaths(input.deferredRev);
          let affected = false;
          for (let i = 0; i < changed.length; i++) {
            const p = changed[i];
            if (!input.iconPaths.has(p)) continue;
            affected = true;
            const iconNode = input.icons.get(`icon:${p}`);
            if (iconNode) iconNode.local = String(assetRevision(p));
          }
          input.deferredRev = deferred;
          if (affected) input.animation = -1;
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
    const eyeId = this.view?.eyeId ?? this.view?.mobId;
    const mobId = this.view?.mobId;
    const posScratch = this.posKeyScratch;
    const canUseFrameIndices = !!frameIndices && this.lastAnimOps === this.ops;
    const collectFilterDeps = (
      filters: readonly AppearanceFilter[] | undefined,
      rawSources: string[],
      iconSources: string[],
      iconNodes: Map<string, RenderNode>,
      iconPaths: Set<string>,
    ) => {
      for (const f of filters ?? []) {
        if (f.icon) iconPaths.add(f.icon);
        if (f.render_source) rawSources.push(f.render_source);
        else if ((f.type === 'displace' || f.type === 'alpha' || f.type === 'layer') && f.icon) {
          const iconId = `icon:${f.icon}`;
          iconNodes.set(iconId, { local: String(assetRevision(f.icon)), sources: [] });
          iconSources.push(iconId);
        }
      }
    };
    for (const [id, ops] of planeOps) {
      const master = this.masters.get(id);
      const masterFilters = master?.filters;
      const layoutRev = this.gpuLayout!.planes.get(id)!.revision;
      const texts = scene.planeTexts.get(id) ?? EMPTY_MAPTEXTS;
      let input = this.planeInputs.get(id);
      if (!input || input.layoutRev !== layoutRev || input.opsLen !== ops.length || input.assets !== assets
          || input.glideIdsVersion !== this.glideIdsVersion || input.texts !== texts
          || input.eyeId !== eyeId || input.mobId !== mobId || input.masterFilters !== masterFilters) {
        const positionedIdx: number[] = [], positionedOps: DrawOp[] = [], animatedIdx: number[] = [];
        const rawSources: string[] = [], iconSources: string[] = [];
        const seenPositionedIds = new Set<number>();
        const iconNodes = new Map<string, RenderNode>();
        const iconPaths = new Set<string>();
        let hasNonEyeWorld = false;
        let hasEyeWorld = false;
        for (let i = 0; i < ops.length; i++) {
          const op = ops[i];
          if (op.icon) iconPaths.add(op.icon);
          if (canUseFrameIndices && !op.groupAnchor) {
            if (this.animatedOpIndex.has(op)) animatedIdx.push(i);
          } else if (spriteFrame(op) !== null) {
            animatedIdx.push(i);
          }
          if (!op.abs) {
            const isEye = eyeId !== undefined && op.id === eyeId;
            if (isEye) {
              if (!hasEyeWorld) { positionedIdx.push(i); positionedOps.push(op); hasEyeWorld = true; }
            } else if (!hasNonEyeWorld) {
              positionedIdx.push(i);
              positionedOps.push(op);
              seenPositionedIds.add(op.id);
              hasNonEyeWorld = true;
            } else if ((this.glides.has(op.id) || op.id === mobId) && !seenPositionedIds.has(op.id)) {
              positionedIdx.push(i);
              positionedOps.push(op);
              seenPositionedIds.add(op.id);
            }
          }
          if (op.source) rawSources.push(op.source);
          if (op.filters) collectFilterDeps(op.filters, rawSources, iconSources, iconNodes, iconPaths);
        }
        collectFilterDeps(masterFilters, rawSources, iconSources, iconNodes, iconPaths);
        const resolvedSources = new Array<string>(rawSources.length + iconSources.length);
        for (let i = 0; i < rawSources.length; i++) resolvedSources[i] = sourceId(rawSources[i]);
        for (let i = 0; i < iconSources.length; i++) resolvedSources[rawSources.length + i] = iconSources[i];
        const animatedSlot = new Int32Array(animatedIdx.length);
        let animOpsRef: readonly DrawOp[] | null = null;
        if (canUseFrameIndices && animatedIdx.length) {
          for (let i = 0; i < animatedIdx.length; i++) {
            const slot = this.animatedOpIndex.get(ops[animatedIdx[i]]);
            animatedSlot[i] = slot === undefined ? -1 : slot;
          }
          animOpsRef = this.animatedOps;
        } else {
          animatedSlot.fill(-1);
        }
        input = {
          layoutRev, ops, opsLen: ops.length, assets, deferredRev: deferred, glideIdsVersion: this.glideIdsVersion,
          spriteRevision: this.spriteRevision(ops), texts,
          rawSources, iconSources, resolvedSources,
          targets: scene.targets, spriteTargets: scene.spriteTargets,
          masterFilters, eyeId, mobId,
          icons: iconNodes, iconPaths, positionedIdx, positionedOps, animatedIdx, animOpsRef, animatedSlot,
        };
        this.planeInputs.set(id, input);
      } else {
        if (input.ops !== ops) {
          input.ops = ops;
          const pIdx = input.positionedIdx;
          const pOps = input.positionedOps;
          pOps.length = pIdx.length;
          for (let i = 0; i < pIdx.length; i++) pOps[i] = ops[pIdx[i]];
          input.animOpsRef = null;
        }
        if (canUseFrameIndices && input.animatedIdx.length && input.animOpsRef !== this.animatedOps) {
          const aIdx = input.animatedIdx;
          const aSlot = input.animatedSlot;
          for (let i = 0; i < aIdx.length; i++) {
            const slot = this.animatedOpIndex.get(ops[aIdx[i]]);
            aSlot[i] = slot === undefined ? -1 : slot;
          }
          input.animOpsRef = this.animatedOps;
        }
        if (input.deferredRev !== deferred) {
          const changed = recentDeferredPaths(input.deferredRev);
          for (let i = 0; i < changed.length; i++) {
            const p = changed[i];
            if (!input.iconPaths.has(p)) continue;
            const rev = assetRevision(p);
            if (rev > input.spriteRevision) input.spriteRevision = rev;
            const iconNode = input.icons.get(`icon:${p}`);
            if (iconNode) iconNode.local = String(rev);
          }
          input.deferredRev = deferred;
        }
        if (input.rawSources.length > 0 && (input.targets !== scene.targets || input.spriteTargets !== scene.spriteTargets)) {
          const { rawSources, iconSources, resolvedSources } = input;
          resolvedSources.length = rawSources.length + iconSources.length;
          for (let i = 0; i < rawSources.length; i++) resolvedSources[i] = sourceId(rawSources[i]);
          for (let i = 0; i < iconSources.length; i++) resolvedSources[rawSources.length + i] = iconSources[i];
          input.targets = scene.targets;
          input.spriteTargets = scene.spriteTargets;
        }
      }
      const { resolvedSources: sources, texts: mts, positionedOps, animatedIdx, animatedSlot } = input;
      for (const [key, node] of input.icons) nodes.set(key, node);
      let frameKey = '';
      if (animatedIdx.length) {
        let h1 = 2166136261 >>> 0;
        let h2 = 0x9e3779b9 >>> 0;
        const useFastFrames = canUseFrameIndices && input.animOpsRef === this.animatedOps;
        for (let i = 0; i < animatedIdx.length; i++) {
          const idx = animatedIdx[i];
          const slot = useFastFrames ? animatedSlot[i] : -1;
          const fr = (slot >= 0 ? frameIndices![slot] : (spriteFrame(ops[idx]) ?? -1)) + 1;
          h1 = Math.imul(h1 ^ ((idx << 16) ^ fr), 16777619) >>> 0;
          h2 = Math.imul(h2 ^ ((fr << 11) ^ idx), 2246822519) >>> 0;
        }
        frameKey = `${animatedIdx.length}:${h1.toString(36)}:${h2.toString(36)}`;
      }
      const isOs = !!overscanPlanes?.has(id);
      const posKey = this.positionKeyInto(positionedOps, mts, isOs, posScratch);
      let pk1 = 2166136261 >>> 0, pk2 = 0x9e3779b9 >>> 0;
      for (let pi = 0; pi < posKey.length; pi++) {
        const q = Math.round(posKey[pi] * 16) | 0;
        pk1 = Math.imul(pk1 ^ q, 16777619) >>> 0;
        pk2 = Math.imul(pk2 ^ (q + ((pi * 31) | 0)), 2246822519) >>> 0;
      }
      const posKeyStr = posKey.length ? `${posKey.length}:${pk1.toString(36)}:${pk2.toString(36)}` : '';
      nodes.set(`plane:${id}`, {
        local: `${layoutRev}|${this.animationRevisions.get(id) ?? 0}|${this.canvas.width}x${this.canvas.height}`
          + `|${isOs ? 'os' : 'sc'}:${posKeyStr}|${input.spriteRevision}|${mts.length ? maptextRevision() : 0}|${frameKey}`,
        sources,
      });
    }
    if (this.planeInputs.size > planeOps.size + 16) {
      for (const id of this.planeInputs.keys()) if (!planeOps.has(id)) this.planeInputs.delete(id);
    }
    // Keep `*Game rendering plate` and planes feeding only `*Game rendering plate`
    // at world resolution so world maptexts (signs, status displays) never promote
    // the overscanned world plate to 4x-16x HiDPI or break `plane.world` / `gameColor`,
    // while HUD and non-game overlays (e.g. Runechat) remain HiDPI crisp.
    const gamePlates = new Set<string>();
    for (const [id, master] of this.masters) {
      if (isGameColorPlate(master.rt, scene.targets)) gamePlates.add(`plane:${id}`);
    }
    const gamePlateOnly = new Set<string>(gamePlates);
    if (gamePlates.size && worldTextNodes.size) {
      const consumers = new Map<string, Set<string>>();
      for (const [id, node] of nodes) {
        for (const src of node.sources) {
          let set = consumers.get(src);
          if (!set) consumers.set(src, set = new Set());
          set.add(id);
        }
      }
      let grew = true;
      while (grew) {
        grew = false;
        for (const [src, cons] of consumers) {
          if (gamePlateOnly.has(src) || cons.size === 0) continue;
          let allGame = true;
          for (const c of cons) if (!gamePlateOnly.has(c)) { allGame = false; break; }
          if (allGame) { gamePlateOnly.add(src); grew = true; }
        }
      }
    }
    for (const key of worldTextNodes) {
      if (!gamePlateOnly.has(key)) textNodes.add(key);
    }
    const textSurfaces = maptextSurfaceNodes(nodes, textNodes, gamePlates.size ? gamePlates : undefined);
    const { width, height } = this.presentationSize;
    for (const key of textSurfaces) {
      const node = nodes.get(key);
      if (node) node.local += `|text:${this.settings.quality.hidpiMaptext}:${width}x${height}`;
    }
    return { nodes, textSurfaces };
  }

  private static readonly EMPTY_MAPTEXT_SLOTS = {
    before: new Map<DrawOp, MaptextOp[]>(),
    after: new Map<DrawOp, MaptextOp[]>(),
    tail: [] as MaptextOp[],
  };

  /** Memoize standalone maptext slots per `(scene, planeId)` so they compute once
   * per 20 Hz layout instead of every 60 Hz frame. */
  private cachedMaptextSlots(
    scene: ReturnType<Game['indexScene']>,
    plane: number,
    ops: readonly DrawOp[],
  ) {
    const planeTexts = scene.planeTexts.get(plane);
    if (!planeTexts?.length) return Game.EMPTY_MAPTEXT_SLOTS;
    const hit = scene.maptextSlotsCache.get(plane);
    if (hit && hit.ops === ops && hit.opsLen === ops.length && hit.texts === planeTexts) {
      return hit.result;
    }
    const result = this.maptextSlots(ops, planeTexts);
    scene.maptextSlotsCache.set(plane, { ops, opsLen: ops.length, texts: planeTexts, result });
    return result;
  }

  /** Find the sprite slots for standalone maptext on a sorted plane. */
  private maptextSlots(ops: readonly DrawOp[], planeTexts: readonly MaptextOp[] = []) {
    if (!planeTexts.length) return Game.EMPTY_MAPTEXT_SLOTS;
    const texts = planeTexts.filter(m => m.group === undefined);
    if (!texts.length) return Game.EMPTY_MAPTEXT_SLOTS;
    const before = new Map<DrawOp, MaptextOp[]>(), after = new Map<DrawOp, MaptextOp[]>();
    const tail: MaptextOp[] = [];
    const depth = (a: MaptextOp | DrawOp, b: MaptextOp | DrawOp) => compareDepth(a, b, false, this.drawSequence);
    texts.sort((a, b) => depth(a, b) || (a.beforeSeq ?? 0) - (b.beforeSeq ?? 0));
    let bySeq: Map<number, DrawOp> | undefined;
    for (let i = 0; i < texts.length; i++) {
      if (texts[i].afterSeq !== undefined) { bySeq = new Map<number, DrawOp>(); break; }
    }
    const rootOps: DrawOp[] = [];
    let monotonic = true;
    let prevRoot: DrawOp | undefined;
    for (let i = 0; i < ops.length; i++) {
      const op = ops[i];
      if (bySeq) {
        const seq = this.drawSequence(op);
        if (!bySeq.has(seq)) bySeq.set(seq, op);
      }
      if (op.group === undefined || (op.groupAnchor && op.parentGroup === undefined)) {
        if (monotonic && prevRoot && compareDrawOps(prevRoot, op, this.drawSequence) > 0) monotonic = false;
        prevRoot = op;
        rootOps.push(op);
      }
    }
    for (const text of texts) {
      const owner = text.afterSeq === undefined ? undefined : bySeq!.get(text.afterSeq);
      let next = owner;
      if (!next && rootOps.length) {
        const beforeSeq = text.beforeSeq ?? Infinity;
        if (monotonic) {
          let lo = 0, hi = rootOps.length;
          while (lo < hi) {
            const mid = (lo + hi) >>> 1;
            const op = rootOps[mid];
            const order = depth(op, text);
            if (order > 0 || (order === 0 && this.drawSequence(op) >= beforeSeq)) hi = mid;
            else lo = mid + 1;
          }
          next = lo < rootOps.length ? rootOps[lo] : undefined;
        } else {
          for (let i = 0; i < rootOps.length; i++) {
            const op = rootOps[i];
            const order = depth(op, text);
            if (order > 0 || (order === 0 && this.drawSequence(op) >= beforeSeq)) { next = op; break; }
          }
        }
      }
      if (!next) {
        tail.push(text);
      } else {
        const slots = owner ? after : before;
        const list = slots.get(next);
        if (list) list.push(text);
        else slots.set(next, [text]);
      }
    }
    return { before, after, tail };
  }

  /** Maptext slots inside a depth-ordered KEEP_TOGETHER/filtered group. */
  private groupMaptextSlots(anchor: DrawOp, members: readonly DrawOp[], maptexts: readonly MaptextOp[]): [number, MaptextOp[]][] {
    const depth = (a: MaptextOp | DrawOp, b: MaptextOp | DrawOp) => compareDepth(a, b, true, this.drawSequence);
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

  private showSoftwareFallbackToast() {
    if (this.softwareFallbackNotified || !document.body) return;
    this.softwareFallbackNotified = true;
    const toast = document.createElement('div');
    toast.id = 'gpu-fallback-toast';
    toast.className = 'gpu-fallback-toast';
    toast.setAttribute('role', 'status');
    toast.setAttribute('aria-live', 'polite');
    const msg = document.createElement('span');
    msg.className = 'gpu-fallback-toast-text';
    const close = document.createElement('button');
    close.type = 'button';
    close.className = 'gpu-fallback-toast-close';
    const syncText = () => {
      msg.textContent = text('softwareCanvasWarning');
      close.textContent = text('inspClose');
      close.setAttribute('aria-label', text('inspClose'));
    };
    syncText();
    close.addEventListener('click', () => this.dismissSoftwareFallbackToast());
    toast.append(msg, close);
    const host = document.getElementById('stage') ?? document.body;
    host.append(toast);
    this.softwareFallbackToast = toast;
    this.softwareFallbackUnlisten = onLocaleChange(syncText);
  }

  private dismissSoftwareFallbackToast() {
    this.softwareFallbackUnlisten?.();
    this.softwareFallbackUnlisten = undefined;
    this.softwareFallbackToast?.remove();
    this.softwareFallbackToast = undefined;
  }

  private setFallback(reason?: CanvasFallbackReason, detail?: GPUFallback): false {
    this.gpuFallback = detail;
    if (this.canvasFallback !== reason) {
      if (reason) console.warn('GPU fallback:', reason, detail);
      this.canvasFallback = reason;
      this.devtools.setCanvasFallback(reason);
      if (reason === 'software_webgl' || reason === 'gpu_unavailable') {
        this.showSoftwareFallbackToast();
      } else if (!reason) {
        this.dismissSoftwareFallbackToast();
      }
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
    const groupTexts = new Map<number, MaptextOp[]>();
    for (let index = 0; index < this.ops.length; index++) {
      const op = this.ops[index];
      if (op.groupAnchor || op.target) indices.set(op, index);
      const list = planeOps.get(op.plane);
      if (list) list.push(op);
      else planeOps.set(op.plane, [op]);
      if (op.target) {
        const prev = spriteTargets.get(op.target);
        if (!prev || prev.id === op.id || op.alpha > 0 || prev.alpha <= 0) {
          spriteTargets.set(op.target, op);
        }
      }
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
      if (m.group !== undefined) {
        const gtexts = groupTexts.get(m.group);
        if (gtexts) gtexts.push(m); else groupTexts.set(m.group, [m]);
      }
      if (!planeOps.has(m.plane)) planeOps.set(m.plane, []);
      const key = `plane:${m.plane}`;
      localContents.set(key, (localContents.get(key) ?? 0) | 2);
    }
    for (const [name, op] of spriteTargets) localContents.set(`sprite:${name}`, op.screen ? 2 : 1);
    const maptextSlotsCache = new Map<number, {
      ops: readonly DrawOp[]; opsLen: number; texts: readonly MaptextOp[];
      result: ReturnType<Game['maptextSlots']>;
    }>();
    return { indices, planeTexts, groupTexts, maptextSlotsCache, ops: this.ops, texts: this.maptexts, masters: new Map(this.masters), targets, spriteTargets, groupAnchors, planeOps, bloomPlanes, localContents, checks, filterInputs };
  }

  private sceneIndex() {
    this.ensureLayout();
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
    const scene = this.sceneIndex();
    const key = `${this.presentationSize.width}x${this.presentationSize.height}|${this.canvas.width}x${this.canvas.height}|${this.masterAnimVersion}`;
    if (this.cachedPhysicalRelay?.scene === scene && this.cachedPhysicalRelay.key === key) {
      return this.cachedPhysicalRelay.op;
    }
    const { targets, checks, planeOps } = scene;
    const activePlate = selectActiveGameColorPlate(targets, checks, this.masters);
    let found: DrawOp | undefined;
    for (const op of checks) {
      const hud = pairedHudTarget(op.source);
      if (!hud || !targets.has(hud) || (activePlate !== undefined && targets.get(op.source!) !== activePlate) ||
          !op.abs || op.abs[0] || op.abs[1] || op.px || op.py ||
          op.transform || op.filters?.length || op.clip || op.grid || op.target || op.colors.length ||
          op.group !== undefined || op.blend > 1 || op.alpha !== 1) continue;
      const master = this.masters.get(op.plane);
      if (master?.rt || master?.tr || master?.filters?.length || master?.c || (master?.b ?? 0) > 1) continue;
      if (planeOps.get(op.plane)?.some(peer => peer.source === hud)) { found = op; break; }
    }
    this.cachedPhysicalRelay = { scene, key, op: found };
    return found;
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
    const x = os ? OVERSCAN : this.snapPixel(this.cameraOffset[0],0), y = os ? OVERSCAN : this.snapPixel(this.cameraOffset[1],1);
    node.local += os ? `|sightShade=${key}|os` : `|sightShade=${key}/${x}/${y}`;
    return { id, cells, x, y };
  }

  // Scene identity covers the plane graph, filter sources, and screen anchors.
  // Resource changes can make previously unavailable icon masks valid.
  private gpuPlan?: {
    scene: ReturnType<Game['indexScene']>; assets: number; reduced: boolean;
    synthIds: Map<string,number>; iconMasks: Map<string,number>;
    compiled: Map<readonly AppearanceFilter[], GPUPlaneFilter[]>;
    sanitized: Map<readonly AppearanceFilter[], readonly AppearanceFilter[]>;
    reducedFilters: Map<readonly AppearanceFilter[], AppearanceFilter[]>;
    maskedEmptyFilters: Set<readonly AppearanceFilter[]>;
    overscan?: { key:string; planes:Set<number> };
  };

  private drawGPUPipeline(now: number, timing?: SlowFrameStages): boolean {
    if (this.gpuDisabled) return this.setFallback(this.gpuDisabled);
    if (this.gpu?.deviceLost) return this.failedGPUFrame({ code: 'device_lost', detail: this.gpu.kind });
    this.ensureLayout(now);
    const w = this.canvas.width, h = this.canvas.height;
    const scene = this.sceneIndex();
    const { targets, spriteTargets, groupAnchors, planeOps, bloomPlanes, localContents, checks, filterInputs } = scene;
    const planes = this.gpuPlanesScratch;
    planes.clear();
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
    const assets = assetRevision();
    if (this.gpuPlan?.scene !== scene || this.gpuPlan.assets !== assets || this.gpuPlan.reduced !== reduceFilters) {
      this.gpuPlan = {scene, assets, reduced:reduceFilters, synthIds:new Map(), iconMasks:new Map(),
        compiled:new Map(), sanitized:new Map(), reducedFilters:new Map(), maskedEmptyFilters:new Set()};
    }
    const plan = this.gpuPlan;
    const {synthIds, iconMasks, sanitized: sanitizedFilters} = plan;
    let nextSynth = -1000000 - synthIds.size - iconMasks.size;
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
    let compiled = plan.compiled;
    const sanitizeOpFilters = (filters: readonly AppearanceFilter[]): AppearanceFilter[] => {
      const safe: AppearanceFilter[] = [];
      for (const f of filters) {
        if ((f.type === 'displace' || f.type === 'alpha' || f.type === 'layer') && f.render_source && synthFor(f.render_source) === undefined) {
          continue;
        }
        // Like Canvas and alpha/layer icon masks, trigger fetch and skip a pending sprite
        // displace icon while its runtime DMI downloads instead of falling back the whole
        // WebGL2 frame to software 2D Canvas (400-1500ms stalls when flying past new mobs).
        if (f.type === 'displace' && !f.render_source && f.icon && !icon(f.icon)) {
          continue;
        }
        const clone: AppearanceFilter = { ...f };
        for (const k of ['x', 'y', 'size', 'offset', 'radius', 'falloff', 'repeat', 'density', 'threshold', 'factor'] as const) {
          const val = (clone as Record<string, unknown>)[k];
          if (typeof val === 'number' && !Number.isFinite(val)) delete (clone as Record<string, unknown>)[k];
        }
        if (clone.type === 'outline') {
          clone.size = Math.min(16, Math.max(0, Math.ceil(CLAMP_NUM(clone.size, 0, 16, 1))));
          if (clone.size <= 0) continue;
        } else if (clone.type === 'drop_shadow') {
          clone.size = CLAMP_NUM(clone.size, 0, 32, 0);
          clone.x = CLAMP_NUM(clone.x, -16, 16, 1);
          clone.y = CLAMP_NUM(clone.y, -16, 16, -1);
          clone.offset = CLAMP_NUM(clone.offset, 0, 16, 0);
        } else if (clone.type === 'bloom') {
          clone.size = CLAMP_NUM(clone.size, 0, 64, 0);
          clone.offset = CLAMP_NUM(clone.offset, 0, 32, 0);
        } else if (clone.type === 'blur') {
          clone.size = CLAMP_NUM(clone.size, 0, 64, 1);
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
    const validate = (blend: number | undefined, filters?: readonly AppearanceFilter[], allowResilient = false, allowMissingRenderSource = false) => {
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
      if (!result.ok) {
        if (allowMissingRenderSource && result.reason.code === 'missing_resource') {
          let maskedEmpty = false;
          const kept: AppearanceFilter[] = [];
          for (const f of filters) {
            if ((f.type === 'alpha' || f.type === 'displace' || f.type === 'layer') &&
                f.render_source && synthFor(f.render_source) === undefined) {
              if (f.type === 'alpha' && !((f.flags ?? 0) & 1)) {
                maskedEmpty = true;
                kept.length = 0;
              }
              continue;
            }
            if (maskedEmpty) {
              const single = compileGPUFilters([f], synthFor, path => icon(path) ? iconMaskFor(path) : null);
              if (!single.ok) return single.reason;
              if (single.value.some(filterCanMaterialize)) {
                maskedEmpty = false;
                kept.push(f);
              }
              continue;
            }
            kept.push(f);
          }
          if (maskedEmpty) {
            compiled.set(filters, []);
            plan.maskedEmptyFilters.add(filters);
            return null;
          }
          const retry = compileGPUFilters(kept, synthFor, path => icon(path) ? iconMaskFor(path) : null);
          if (!retry.ok) return retry.reason;
          compiled.set(filters, retry.value);
          return null;
        }
        return result.reason;
      }
      compiled.set(filters, result.value);
      return null;
    };
    for (const [id, master] of this.masters) {
      let masterFilters = master.filters;
      if (reduceFilters && masterFilters?.length) {
        let kept = plan.reducedFilters.get(masterFilters);
        if (!kept) {
          kept = masterFilters.filter(f => !isCosmeticPlaneFilter(f.type));
          plan.reducedFilters.set(masterFilters, kept);
        }
        masterFilters = kept;
      }
      const reason = validate(master.b, masterFilters, false, true);
      if (reason) return this.failedGPUFrame({ ...reason, plane: id });
      const plane = planeFor(id);
      plane.color = master.c ? colorMatrix(master.c) ?? undefined : undefined;
      if (masterFilters?.length && plan.maskedEmptyFilters.has(masterFilters)) {
        plane.empty = true;
        plane.filters = undefined;
      } else {
        plane.filters = masterFilters?.length ? compiled.get(masterFilters) : undefined;
        if (!plane.empty && (planeOps.get(id)?.length ?? 0) === 0 && !scene.planeTexts.has(id)
            && !colorMatrixHasOffset(plane.color)
            && !plane.filters?.some(filterCanMaterialize)
            && !masterFilters?.some(f => (f.type === 'alpha' || f.type === 'displace') && !f.render_source && !!f.icon)) {
          plane.empty = true;
        }
      }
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

    const animNow = this.peekAnimClock(now);
    const framesSynced = this.lastAnimOps === this.ops && this.lastAnimGlobalAssets === assets && (
      (this.opFrameScannedAt === now && this.opFrameScannedAnimNow === animNow) ||
      (this.nextDmiFrameAt > -Infinity && animNow >= this.lastAnimScanNow && animNow < this.nextDmiFrameAt)
    );
    if (!framesSynced) {
      this.opFrameStamp++;
    }
    const sourceId = (name: string) => targets.has(name) ? `plane:${targets.get(name)}` : spriteTargets.has(name) ? `sprite:${name}` : `missing:${name}`;
    const spriteFrame = (op: DrawOp) => {
      const state = this.leafIcon(op, false)?.state;
      return state && state.f > 1 ? this.cachedOpFrame(op, state, animNow, now) : null;
    };
    const activeGamePlateId = selectActiveGameColorPlate(targets, checks, this.masters);
    let overscanPlanes = new Set<number>();
    const phaseX = this.phaseRelay ? this.cameraPhase[0] : 0;
    const phaseY = this.phaseRelay ? this.cameraPhase[1] : 0;
    const snapX = this.snapPixel(this.cameraOffset[0], 0);
    const snapY = this.snapPixel(this.cameraOffset[1], 1);
    const clampedPanX = Math.max(-OVERSCAN, Math.min(OVERSCAN, snapX + phaseX));
    const clampedPanY = Math.max(-OVERSCAN, Math.min(OVERSCAN, snapY + phaseY));
    if (this.settings.display.cameraSmoothing &&
        Math.abs(snapX) <= OVERSCAN && Math.abs(snapY) <= OVERSCAN) {
      // Only screen-anchored maptext prevents overscanning; world maptext renders
      // in world coordinates on the overscanned world plate via opBox(m, os).
      const textPlane = (id: number) => !!scene.planeTexts.get(id)?.some(t => t.screen);
      // Screen-anchored art (such as space/planet parallax) must remain locked
      // to viewport coordinates unless it is a uniform full-screen tile grid
      // backdrop (such as lighting_backdrop) whose margins stretch cleanly.
      const hasScreenAnchoredArt = (id: number) => (planeOps.get(id) ?? []).some(op => {
        if (!op.abs || op.source || op.target?.startsWith('*')) return false;
        const isFullGrid = !!op.grid && !op.abs[0] && !op.abs[1] && !op.px && !op.py &&
          op.grid[0] * TILE >= w - 4 && op.grid[1] * TILE >= h - 4 && !op.clip;
        return !isFullGrid;
      });
      const key = `${w}/${h}/${activeGamePlateId}/${this.masterAnimVersion}`;
      if (plan.overscan?.key !== key) plan.overscan = {
        key, planes:computeOverscanPlanes(targets, planeOps, checks, this.masters, activeGamePlateId, textPlane, hasScreenAnchoredArt),
      };
      overscanPlanes = plan.overscan.planes;
      for (const id of overscanPlanes) {
        const p = planeFor(id);
        p.width = w + 2 * OVERSCAN;
        p.height = h + 2 * OVERSCAN;
      }
    }
    const { nodes, textSurfaces } = this.renderNodes(scene, sourceId, spriteFrame, overscanPlanes, framesSynced ? this.frameIndices : undefined);
    if (reduceFilters) {
      for (const [id, master] of this.masters) {
        if (!master.filters?.some(f => isCosmeticPlaneFilter(f.type))) continue;
        const node = nodes.get(`plane:${id}`);
        if (node) node.local += '|rf=1';
      }
    }
    const quality = this.settings.quality;
    const dataInputs = this.gpuDataInputsScratch;
    dataInputs.clear();
    const gameColorInputs = this.gpuGameColorInputsScratch;
    gameColorInputs.clear();
    const inactiveGameInputs = this.gpuInactiveGameInputsScratch;
    inactiveGameInputs.clear();
    const mastersWithGameRelay = this.gpuMastersWithGameRelayScratch;
    mastersWithGameRelay.clear();
    let visibleGameRelay = false;
    const isActiveGamePlate = (id: number, target: string | undefined) =>
      isGameColorPlate(target, targets) && (activeGamePlateId === undefined || id === activeGamePlateId);
    const isInactiveGamePlate = (id: number, target: string | undefined) =>
      activeGamePlateId !== undefined && id !== activeGamePlateId && isGameColorPlate(target, targets);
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
        const gameColor = !!(flags & 1) && !textSurfaces.has(key) && isActiveGamePlate(id, plane.target) && !((localContents.get(key) ?? 0) & 2);
        if (gameColor) protectInput(key, gameColorInputs);
        else if (isInactiveGamePlate(id, plane.target)) protectInput(key, inactiveGameInputs);
      }
      for (const [id, plane] of planes) {
        const key = `plane:${id}`;
        const flags = contents.get(key) ?? 0;
        const gameColor = !!(flags & 1) && !textSurfaces.has(key) && isActiveGamePlate(id, plane.target) && !((localContents.get(key) ?? 0) & 2);
        const inactiveGame = isInactiveGamePlate(id, plane.target);
        const inactiveOnly = inactiveGameInputs.has(key) && !gameColorInputs.has(key);
        // Internal `*` render targets feeding only a game plate (e.g. space parallax,
        // lighting backdrop, clickcatcher) stay at logical world resolution instead of
        // rendering 900+ screen tiles at full display HiDPI only to be downsampled back.
        const internalGameInput = !!plane.target?.startsWith('*') && (gameColorInputs.has(key) || inactiveGameInputs.has(key)) && !textSurfaces.has(key);
        plane.world = !textSurfaces.has(key) && !inactiveGame && !inactiveOnly && (gameColor || flags === 1);
        plane.overlay = textSurfaces.has(key) || (!gameColor && !inactiveGame && !internalGameInput && !!(flags & 2));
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
            || !isGameColorPlate(op.source, targets)) continue;
        const srcId = targets.get(op.source);
        if (srcId === undefined || (activeGamePlateId !== undefined && srcId !== activeGamePlateId)) continue;
        const src = planes.get(srcId);
        if (!src?.world) continue;
        const master = planes.get(op.plane)!;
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
      const hasBloomPlanes = bloomPlanes.size > 0;
      const visBit = visibleGameRelay ? 128 : 0;
      for (const [id, plane] of planes) {
        const key = `plane:${id}`;
        const node = nodes.get(key);
        if (node) {
          const postBits = (plane.world ? 1 : 0) | (plane.overlay ? 2 : 0) | (plane.lighting ? 4 : 0)
            | (plane.overlay && hasBloomPlanes ? 8 : 0) | (dataInputs.has(key) ? 16 : 0)
            | (gameColorInputs.has(key) ? 32 : 0) | (mastersWithGameRelay.has(id) ? 64 : 0) | visBit;
          node.local += `|post=${postBits}`;
        }
      }
    }
    const shade = this.sightShadePlane(targets, checks, nodes, overscanPlanes, true);
    const curView = this.view;
    const sightShadeVal = curView?.sightShade;
    if (sightShadeVal !== this.lastSightShadeStr) { this.lastSightShadeStr = sightShadeVal; this.sightShadeStrId++; }
    const sightOpaqueVal = curView?.sightOpaque;
    if (sightOpaqueVal !== this.lastSightOpaqueStr) { this.lastSightOpaqueStr = sightOpaqueVal; this.sightOpaqueStrId++; }
    const sightSolidVal = curView?.sightSolidOpaque ?? curView?.sightTurfOpaque;
    if (sightSolidVal !== this.lastSightSolidStr) { this.lastSightSolidStr = sightSolidVal; this.sightSolidStrId++; }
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
      const [egx, egy] = eyeId === undefined ? ZERO_OFFSET : this.pose(eyeId, now);
      const [esx, esy] = curView.eyeStep ?? [0, 0];
      // Quantize fog eye coordinates to 1/32 tile (1px, matching TILE and snapPixel) so
      // stationary frames still hit the fog visibility cache while moving shadows glide smoothly.
      fogEyeX = Math.round((curView.rx + 0.5 + (esx + egx) / TILE) * 32) / 32;
      fogEyeY = Math.round((curView.ry + 0.5 + (esy + egy) / TILE) * 32) / 32;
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
    const frameLights = this.resolveFrameLights(curView ?? undefined, now);
    if (quality.smoothLighting || quality.gi2d || quality.volumetric) {
      const solidWallKey = String(this.sightSolidStrId);
      const wallKey = `${this.sightSolidStrId}:${frameLights.key}`;
      const cameraKey = `${snapX},${snapY}`;
      // Only relays consuming the graded world or specular/lighting planes depend on walls & cameraKey.
      // Exclude dynamic point-light keys (`frameLights.key`) from `plane.lighting` / specular passes
      // because PostPass.Lighting only consumes the static wall grid, keeping LIGHTING_PLANE cached.
      const dustRelays = new Set<number>();
      const worldOverlays = new Set<number>();
      const beamsActive = quality.dustDensity > 0 && hasBeams(quality, frameLights.lights);
      const dustTick = beamsActive ? Math.floor(now / 66) : -1;
      for (const op of checks) {
        if (!op.source || op.alpha === 0) continue;
        const srcId = targets.get(op.source);
        if (srcId === undefined) continue;
        const srcPlane = planes.get(srcId);
        const dstPlane = planes.get(op.plane);
        if (!srcPlane || !dstPlane || srcPlane.empty || srcPlane.alpha === 0 || dstPlane.empty || dstPlane.alpha === 0) continue;
        if (dstPlane.overlay && (srcPlane.world || srcPlane.lighting)) {
          if (activeGamePlateId !== undefined && !mastersWithGameRelay.has(op.plane) && !gameColorInputs.has(`plane:${srcId}`)) continue;
          worldOverlays.add(op.plane);
          const key = `plane:${op.plane}`;
          if (beamsActive && srcPlane.world && !dataInputs.has(key) && !gameColorInputs.has(key) &&
              (!visibleGameRelay || mastersWithGameRelay.has(op.plane))) {
            dustRelays.add(op.plane);
          }
        }
      }
      for (const [id, plane] of planes) {
        if (plane.alpha === 0 || plane.empty) continue;
        const key = `plane:${id}`;
        const activeFloorInput = activeGamePlateId === undefined || gameColorInputs.has(key);
        const isSpecular = activeFloorInput && this.masters.get(id)?.filters?.some(f =>
          f.type === 'alpha' && f.render_source?.includes('RENDER_PLANE_SPECULAR_MASK'));
        const isActiveLighting = activeFloorInput && !!plane.lighting;
        const isWorldConsumer = worldOverlays.has(id) || mastersWithGameRelay.has(id);
        if (!isActiveLighting && !isSpecular && !isWorldConsumer) continue;
        const node = nodes.get(key);
        if (node && dustRelays.has(id)) node.local += `|dust=${dustTick}`;
        if (node) node.local += `|walls=${isWorldConsumer ? wallKey : solidWallKey}/${overscanPlanes.has(id) ? 'os' : cameraKey}`;
      }
    }
    if (overscanPlanes.size || (fogPlateId !== undefined && (gpuFogActive || xrayRootOps.length > 0))) {
      const cx = snapX, cy = snapY;
      for (const op of checks) {
        if (!op.source) continue;
        const srcId = targets.get(op.source);
        if (srcId === undefined) continue;
        const dstPlane = planes.get(op.plane);
        if (dstPlane?.alpha === 0 || dstPlane?.empty) continue;
        const dstKey = `plane:${op.plane}`;
        if (inactiveGameInputs.has(dstKey) && !gameColorInputs.has(dstKey)) continue;
        const node = nodes.get(dstKey);
        if (!node) continue;
        const srcPlane = planes.get(srcId);
        if (op.alpha !== 0 && !srcPlane?.empty && srcPlane?.alpha !== 0) {
          if (overscanPlanes.has(srcId) && !overscanPlanes.has(op.plane)) {
            const px = op === this.phaseRelay ? Math.max(-OVERSCAN, Math.min(OVERSCAN, cx + this.cameraPhase[0])) : cx;
            const py = op === this.phaseRelay ? Math.max(-OVERSCAN, Math.min(OVERSCAN, cy + this.cameraPhase[1])) : cy;
            node.local += `|pan=${px},${py}`;
          } else if (!overscanPlanes.has(srcId) && overscanPlanes.has(op.plane)) {
            node.local += `|unpan=${clampedPanX},${clampedPanY}`;
          }
        }
        if (curView && srcId === fogPlateId && !overscanPlanes.has(op.plane)) {
          if (gpuFogActive) {
            const padKey = overscanPlanes.has(srcId) ? 'os' : `${cx},${cy}`;
            node.local += `|fog=${fogMode}:${fogEyeX.toFixed(4)},${fogEyeY.toFixed(4)}:${this.sightShadeStrId}:${this.sightOpaqueStrId}:${this.sightSolidStrId}:${padKey}`;
          }
          if (xrayRootOps.length) {
            const xrPhase = op === this.phaseRelay ? this.cameraPhase : undefined;
            node.local += `|xray=${sightFlags}:${this.sightShadeStrId}:${xrPhase?.join(',') ?? ''}:${this.positionKeyInto(xrayRootOps, EMPTY_MAPTEXTS, false, this.posKeyScratch)}`;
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
    const physicalMotion = this.rasterScale.some(s => s > 1);
    const adaptiveFast = this.gpuAdaptiveFast;
    const reconstruct = reconstructsWorldPixels(quality);
    const scaled = quality.resolutionScale !== 'auto-integer';
    const presW = this.presentationSize.width, presH = this.presentationSize.height;
    for (const [id, plane] of planes) {
      plane.hiDpi = quality.hidpiMaptext && textSurfaces.has(`plane:${id}`) && !plane.world && !overscanPlanes.has(id);
      const node = nodes.get(`plane:${id}`);
      if (!node) continue;
      const dataPlane = !!plane.lighting || isDataPlaneTarget(plane.target);
      const usesPhysical = !!plane.hiDpi || !!plane.displayBacking;
      const usesMotion = !usesPhysical && physicalMotion && !adaptiveFast && !dataPlane && !reconstruct
        && (quality.resolutionScale === 'auto-integer' || quality.resolutionScale === '100%')
        && (plane.width === undefined || (!!(plane.width && plane.height) && plane.width >= w && plane.height >= h));
      const usesScaled = !usesPhysical && !usesMotion && scaled && plane.width === undefined && plane.height === undefined
        && (!!plane.overlay || (!adaptiveFast && !reconstruct && !dataPlane && (!plane.target?.startsWith('*') || !!plane.world)));
      const backingFlags = (plane.displayBacking ? 1 : 0) | (plane.hiDpi ? 2 : 0)
        | (adaptiveFast ? 4 : 0) | (physicalMotion ? 8 : 0);
      if (usesPhysical || usesMotion || usesScaled) {
        node.local += `|bk=${backingFlags}:${presW}x${presH}`;
      } else if (backingFlags) {
        node.local += `|bk=${backingFlags}`;
      }
    }
    for (const [name] of synthIds) {
      const hiDpi = quality.hidpiMaptext && textSurfaces.has(`sprite:${name}`);
      const node = nodes.get(`sprite:${name}`);
      if (node && hiDpi) node.local += `|bk=2:${presW}x${presH}`;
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
        this.planeSpriteCache.clear();
      }
      const textures = this.gpuTextures!;
      const walking = this.walking(now);
      textures.beginFrame(this.atlasPrefetch.burstUploads(now, walking));
      const spriteImages = this.gpuSpriteImagesScratch;
      spriteImages.clear();
      const synthOffsets = this.gpuSynthOffsetsScratch;
      synthOffsets.clear();
      const checkedBatches = this.gpuCheckedBatchesScratch;
      checkedBatches.clear();
      const deferred = deferredUploadRevision();
      const rawRev = rawPixelsRevision();
      const v = curView;
      const stepMap = v ? viewStepMap(v) : undefined;
      const hasSteps = !!stepMap && stepMap.size > 0;
      const hasGlides = this.glides.size > 0;
      const vEyeId = v ? (v.eyeId ?? v.mobId) : undefined;
      const vEyeMount = v?.eyeMount;
      const camX = this.cameraOffset[0], camY = this.cameraOffset[1];
      const rScaleX = this.rasterScale[0], rScaleY = this.rasterScale[1];
      const snapCamX = snapTexel(camX, rScaleX), snapCamY = snapTexel(camY, rScaleY);
      const originTileX = v ? v.rx - v.cx : 0, originTileY = v ? v.ry - v.cy : 0;
      const boxScratch = this.boxScratch;
      const fillOpBox = (op: Pick<DrawOp, 'id' | 'tx' | 'ty' | 'px' | 'py' | 'abs'>, os: boolean, out: [number, number]): void => {
        if (op.abs) {
          out[0] = op.abs[0] + op.px + (os ? OVERSCAN : 0);
          out[1] = op.abs[1] + op.py + (os ? OVERSCAN : 0);
          return;
        }
        const baseX = (op.tx + originTileX) * TILE + op.px;
        const baseY = (op.ty + originTileY) * TILE + op.py;
        const id = op.id;
        const glide = hasGlides ? this.glides.get(id) : undefined;
        if (!glide && id !== vEyeId && id !== vEyeMount && (!hasSteps || !stepMap!.has(id))) {
          if (os) {
            out[0] = baseX + OVERSCAN;
            out[1] = baseY + OVERSCAN;
          } else {
            out[0] = baseX + snapCamX;
            out[1] = baseY + snapCamY;
          }
          return;
        }
        const [gx, gy] = glide ? glideAt(glide, this.frameNow) : ZERO_OFFSET;
        const rx = relativeTexel(v!, id, gx, camX, 0, rScaleX);
        const ry = relativeTexel(v!, id, gy, camY, 1, rScaleY);
        if (os) {
          out[0] = baseX + OVERSCAN + rx - snapCamX;
          out[1] = baseY + OVERSCAN + ry - snapCamY;
        } else {
          out[0] = baseX + rx;
          out[1] = baseY + ry;
        }
      };

      const pushSpritesOp = (dest: GPUPlaneOperation[], list: readonly GPUSprite[]) => {
        if (!list.length) return;
        const prev = dest[dest.length - 1];
        if (prev?.type === 'sprites') {
          (prev.sprites as GPUSprite[]).push(...list);
          checkedBatches.delete(prev);
        } else dest.push({ type: 'sprites', sprites: list });
      };

      const resolveLeafColorEntry = (colors: Color[], img: HTMLImageElement) => {
        let color = this.leafColors.get(colors);
        if (!color) {
          const matrices = colors.map(colorMatrix).filter((m): m is Matrix => m !== null);
          const matrix = matrices.length === 1 ? matrices[0] : undefined;
          color = { matrix, needsRaw: colors.some(Array.isArray), finite: !matrix || finiteVector(matrix) };
          this.leafColors.set(colors, color);
        }
        if (color.needsRaw && !walking && !this.atlasPrefetch.hasPending()) requestRawPixels(img);
        return color;
      };
      const resolveLeafColor = (colors: Color[], img: HTMLImageElement): Matrix | undefined =>
        colors.length ? resolveLeafColorEntry(colors, img).matrix : undefined;

      const stableFrame = ++this.stableSpriteFrame;
      const resolveStableSprite = (
        op: DrawOp,
        x: number,
        y: number,
        os: boolean,
        cachePlane?: number,
      ): { sprite: GPUSprite; old: CachedStableSprite; deferred?: false } | { deferred: true } | null => {
        const holder = op as CachedDrawOp;
        const old = holder[STABLE_SPRITE_SYM];
        const sameAssets = !!old && (
          (old.globalAssets === assets && old.deferredRev === deferred && old.rawRev === rawRev)
          || (old.asset === assetRevision(op.icon) && old.raw === !!rawPixels.get(old.image))
        );
        if (sameAssets && old.colors === op.colors) {
          old.globalAssets = assets;
          old.deferredRev = deferred;
          old.rawRev = rawRev;
          const animFrame = old.state.f > 1 ? this.cachedOpFrame(op, old.state, animNow, now) : old.spriteFrame;
          const pinned = animFrame === old.spriteFrame && (
            old.pinToken !== null ? textures.touchPinToken(old.pinToken) : textures.pin(old.sprite.image, old.sprite.uv)
          );
          if (pinned) {
            let sprite: GPUSprite;
            const canMutate = old.frame !== stableFrame
              && (old.cachePlane === undefined || old.cachePlane === cachePlane);
            if (canMutate) {
              sprite = old.sprite;
              if (sprite.x !== x) sprite.x = x;
              if (sprite.y !== y) sprite.y = y;
              if (sprite.alpha !== op.alpha) sprite.alpha = op.alpha;
              if (sprite.transform !== op.transform) {
                sprite.transform = op.transform;
                old.transformFinite = finiteVector(op.transform);
              }
              old.os = os;
              old.frame = stableFrame;
              if (cachePlane !== undefined) old.cachePlane = cachePlane;
            } else if (cachePlane === undefined && old.sprite.x === x && old.sprite.y === y
                && old.sprite.alpha === op.alpha && old.sprite.transform === op.transform) {
              // Exact coordinate, alpha & transform match on a non-cached read: reuse without cloning.
              sprite = old.sprite;
            } else if (old.frame !== stableFrame && cachePlane !== undefined) {
              const transformFinite = old.sprite.transform === op.transform ? old.transformFinite : finiteVector(op.transform);
              sprite = { ...old.sprite, x, y, alpha: op.alpha, transform: op.transform };
              const nextOld: CachedStableSprite = { ...old, os, frame: stableFrame, cachePlane, sprite, transformFinite };
              holder[STABLE_SPRITE_SYM] = nextOld;
              return { sprite, old: nextOld };
            } else {
              // Never mutate a GPUSprite already queued on another plane in this frame.
              if (old.sprite.transform !== op.transform) old.transformFinite = finiteVector(op.transform);
              sprite = { ...old.sprite, x, y, alpha: op.alpha, transform: op.transform };
            }
            return { sprite, old };
          }
          const raw = rawPixels.get(old.image);
          const region = textures.frame(
            old.image, raw,
            (animFrame % old.cols) * old.sprite.width,
            Math.floor(animFrame / old.cols) * old.sprite.height,
            old.sprite.width, old.sprite.height, NO_COLORS, op.icon,
          );
          if (!region) return { deferred: true };
          const pinToken = textures.getPinToken(region.image, region.uv);
          const canMutate = old.frame !== stableFrame
            && (old.cachePlane === undefined || old.cachePlane === cachePlane);
          if (canMutate) {
            const sprite = old.sprite;
            sprite.image = region.image;
            sprite.uv = region.uv;
            if (sprite.x !== x) sprite.x = x;
            if (sprite.y !== y) sprite.y = y;
            if (sprite.alpha !== op.alpha) sprite.alpha = op.alpha;
            if (sprite.transform !== op.transform) {
              sprite.transform = op.transform;
              old.transformFinite = finiteVector(op.transform);
            }
            old.os = os;
            old.spriteFrame = animFrame;
            old.frame = stableFrame;
            old.pinToken = pinToken;
            if (cachePlane !== undefined) old.cachePlane = cachePlane;
            return { sprite, old };
          }
          const transformFinite = old.sprite.transform === op.transform ? old.transformFinite : finiteVector(op.transform);
          const sprite: GPUSprite = { ...old.sprite, image: region.image, uv: region.uv, x, y, alpha: op.alpha, transform: op.transform };
          if (old.frame !== stableFrame && cachePlane !== undefined) {
            const nextOld: CachedStableSprite = { ...old, spriteFrame: animFrame, os, frame: stableFrame, pinToken, cachePlane, sprite, transformFinite };
            holder[STABLE_SPRITE_SYM] = nextOld;
            return { sprite, old: nextOld };
          }
          if (old.transformFinite !== transformFinite) old.transformFinite = transformFinite;
          return { sprite, old };
        }
        const leaf = this.leafIcon(op, true);
        if (!leaf) return null;
        let spriteMatrix: Matrix | undefined;
        let matrixFinite = true;
        if (op.colors.length === 1) {
          const colorEntry = resolveLeafColorEntry(op.colors, leaf.icon.img);
          spriteMatrix = colorEntry.matrix;
          matrixFinite = colorEntry.finite;
          if (!spriteMatrix) return null;
        }
        const { img, meta } = leaf.icon;
        const animFrame = this.cachedOpFrame(op, leaf.state, animNow, now);
        const raw = rawPixels.get(img);
        const region = textures.frame(img, raw, (animFrame % meta.cols) * meta.w, Math.floor(animFrame / meta.cols) * meta.h,
          meta.w, meta.h, NO_COLORS, op.icon);
        if (!region) return { deferred: true };
        const transformFinite = finiteVector(op.transform);
        const sprite: GPUSprite = { ...region, x, y, width: meta.w, height: meta.h, alpha: op.alpha, blend: op.blend, transform: op.transform, matrix: spriteMatrix };
        const pinToken = textures.getPinToken(region.image, region.uv);
        const nextOld: CachedStableSprite = {
          asset: assetRevision(op.icon), globalAssets: assets, deferredRev: deferred, rawRev,
          raw: !!raw, image: img, state: leaf.state, cols: meta.cols, spriteFrame: animFrame,
          os, frame: stableFrame, colors: op.colors, sprite, pinToken, matrixFinite, transformFinite, cachePlane,
        };
        Object.defineProperty(holder, STABLE_SPRITE_SYM, {
          value: nextOld, configurable: true, writable: true, enumerable: false,
        });
        return { sprite, old: nextOld };
      };

      const appendStableWorldSprite = (dest: GPUPlaneOperation[], op: DrawOp, x: number, y: number, os: boolean): boolean => {
        if (op.abs || op.screen || op.source || op.filters?.length || op.grid ||
            op.group !== undefined || op.clip || op.pCorners || op.colors.length > 1 ||
            !Number.isFinite(x) || !Number.isFinite(y)) return false;
        const resolved = resolveStableSprite(op, x, y, os);
        if (!resolved || resolved.deferred) return false;
        const { sprite, old } = resolved;
        let batch = dest[dest.length - 1];
        if (batch?.type !== 'sprites') {
          batch = { type: 'sprites', sprites: [] };
          dest.push(batch);
          checkedBatches.add(batch);
        }
        if (!Number.isFinite(sprite.alpha) || !old.matrixFinite || !old.transformFinite) checkedBatches.delete(batch);
        (batch.sprites as GPUSprite[]).push(sprite);
        return true;
      };

      const opBox = (op: Pick<DrawOp, 'id' | 'tx' | 'ty' | 'px' | 'py' | 'abs'>, os: boolean): [number, number] => {
        const out: [number, number] = [0, 0];
        fillOpBox(op, os, out);
        return out;
      };

      const appendLeafSprites = (dest: GPUPlaneOperation[], op: DrawOp, ox: number, oy: number, os = false, allowStable = true): void => {
        fillOpBox(op, os, boxScratch);
        const rx = boxScratch[0], ry = boxScratch[1];
        if (allowStable && !ox && !oy && this.stableSpriteCommands && appendStableWorldSprite(dest, op, rx, ry, os)) return;
        if (op.source && targets.has(op.source)) return; // handled by relay caller
        let region: { image: GPUSurface; uv: [number, number, number, number] }, sw: number, sh: number;
        let offX = 0, offY = 0, pivotW = 0, pivotH = 0;
        let spriteMatrix: Matrix | undefined;
        let spriteMatrixFinite = true;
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
          const rawMatrices = RESOLVE_COLOR_MATRICES(op.colors);
          let matrices: readonly (readonly number[])[] = rawMatrices;
          if (rawMatrices.length > 1) {
            const collapsed: (readonly number[])[] = [];
            for (let mi = 0; mi < rawMatrices.length; mi++) {
              let cur = rawMatrices[mi];
              while (mi + 1 < rawMatrices.length) {
                const merged = composeColorMatricesIfSafe(cur, rawMatrices[mi + 1]);
                if (!merged) break;
                cur = merged;
                mi++;
              }
              collapsed.push(cur);
            }
            matrices = collapsed;
          }
          if (matrices.length === 0) {
            region = source.region;
          } else if (matrices.length === 1) {
            if (op.colors.some(Array.isArray) && !walking && !this.atlasPrefetch.hasPending()) {
              const targetOp = spriteTargets.get(op.source);
              const targetIc = targetOp ? icon(targetOp.icon) : null;
              if (targetIc) requestRawPixels(targetIc.img);
            }
            region = source.region;
            spriteMatrix = matrices[0] as Matrix;
            spriteMatrixFinite = finiteVector(spriteMatrix);
          } else {
            region = { image: textures.tintRegion(source.region, sw, sh, matrices), uv: [0, 0, 1, 1] };
          }
        } else {
          const leaf = this.leafIcon(op, true);
          if (!leaf) return;
          const ic = leaf.icon;
          const { w: iw, h: ih, cols } = ic.meta, frame = this.cachedOpFrame(op, leaf.state, animNow, now);
          sw = iw; sh = ih; pivotW = iw; pivotH = ih;
          if (op.colors.length) {
            const colorEntry = resolveLeafColorEntry(op.colors, ic.img);
            spriteMatrix = colorEntry.matrix;
            spriteMatrixFinite = colorEntry.finite;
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
            || !Number.isFinite(op.alpha) || !finiteVector(op.transform) || !spriteMatrixFinite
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
        fillOpBox(op, os, boxScratch);
        const rx = boxScratch[0], ry = boxScratch[1];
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
        const anchorGroupTexts = anchor.group !== undefined ? scene.groupTexts.get(anchor.group) : undefined;
        if (anchorGroupTexts) for (const m of anchorGroupTexts) {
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

      const matrixCommutesWithDisplace = (m: readonly number[]): boolean =>
        Math.abs(m[16]) <= 1e-5 && Math.abs(m[17]) <= 1e-5 && Math.abs(m[18]) <= 1e-5 && Math.abs(m[19]) <= 1e-5
        && Math.abs(m[12]) <= 1e-5 && Math.abs(m[13]) <= 1e-5 && Math.abs(m[14]) <= 1e-5 && Math.abs(m[15] - 1) <= 1e-5;

      /** CPU-bake static-icon `displace` / `layer` filter chains directly into GLTextures'
       * 2048x2048 dynamic shelf atlas so custom-height clothing & material-layered overlays
       * become plain batched atlas quads with zero offscreen FBOs or RenderPasses. */
      const tryBakeStaticIconFilterSprite = (
        op: DrawOp,
        rawFilters: readonly AppearanceFilter[] | undefined,
        ox: number,
        oy: number,
        os: boolean,
        blendOverride?: number,
        alphaOverride?: number,
      ): GPUSprite | null => {
        if (!rawFilters?.length || rawFilters.length > 8) return null;
        if (op.source || op.grid || op.pCorners || op.clip || op.transform) return null;
        const leaf = this.leafIcon(op, false);
        if (!leaf) return null;
        const ic = leaf.icon;
        const sw = ic.meta.w, sh = ic.meta.h;
        if (sw <= 0 || sh <= 0 || sw > 96 || sh > 96) return null;
        let hasLayer = false;
        let pad = 0;
        const specs: CpuBakedFilter[] = [];
        let fKey = '';
        for (let i = 0; i < rawFilters.length; i++) {
          const f = rawFilters[i];
          if (f.render_source || !f.icon) return null;
          if (!icon(f.icon)) return null;
          if (f.type === 'displace') {
            const sz = Number(f.size ?? 32);
            const fx = Number(f.x ?? 0), fy = Number(f.y ?? 0), fl = Number(f.flags ?? 0);
            if (!Number.isFinite(sz) || !Number.isFinite(fx) || !Number.isFinite(fy) || Math.abs(sz) > 32) return null;
            pad = Math.max(pad, Math.ceil(Math.abs(sz)));
            specs.push({ type: 'displace', icon: f.icon, x: fx, y: fy, size: sz, flags: fl });
            fKey += `d:${f.icon}@${assetRevision(f.icon)},${fx},${fy},${sz},${fl};`;
          } else if (f.type === 'layer') {
            if (f.transform) return null;
            const blend = f.blend_mode ?? 0;
            if (!Number.isInteger(blend) || blend < 0 || blend > 5) return null;
            const fx = Number(f.x ?? 0), fy = Number(f.y ?? 0), fl = Number(f.flags ?? 0);
            if (!Number.isFinite(fx) || !Number.isFinite(fy)) return null;
            let lMat: readonly number[] | undefined;
            if (f.color !== undefined) {
              const col = typeof f.color === 'number'
                ? '#' + (Math.round(f.color) & 0xffffff).toString(16).padStart(6, '0')
                : f.color;
              const m = colorMatrix(col);
              if (!m) return null;
              lMat = m;
            }
            hasLayer = true;
            specs.push({ type: 'layer', icon: f.icon, x: fx, y: fy, blend, underlay: !!(fl & 2), matrix: lMat });
            fKey += `l:${f.icon}@${assetRevision(f.icon)},${fx},${fy},${blend},${fl & 2},${lMat ? lMat.join(',') : ''};`;
          } else {
            return null;
          }
        }
        const outW = sw + pad * 2, outH = sh + pad * 2;
        if (outW > 128 || outH > 128) return null;

        let passThroughMatrix: readonly number[] | undefined;
        let baseMatrices: readonly (readonly number[])[] = [];
        let colorKey = '';
        if (op.colors.length) {
          const ce = resolveLeafColorEntry(op.colors, ic.img);
          if (!ce.finite) return null;
          if (!hasLayer && ce.matrix && matrixCommutesWithDisplace(ce.matrix)) {
            passThroughMatrix = ce.matrix;
          } else {
            baseMatrices = RESOLVE_COLOR_MATRICES(op.colors);
            colorKey = colorListKey(op.colors);
          }
        }
        const frame = this.cachedOpFrame(op, leaf.state, animNow, now);
        const cols = ic.meta.cols;
        const sx = (frame % cols) * sw, sy = Math.floor(frame / cols) * sh;
        const baked = textures.bakedFilterFrame(
          ic.img, rawPixels.get(ic.img), sx, sy, sw, sh, pad, baseMatrices, specs, `${colorKey}|${fKey}`,
        );
        if (!baked) return null;
        fillOpBox(op, os, boxScratch);
        return {
          image: baked.image,
          uv: baked.uv,
          x: boxScratch[0] - pad - ox,
          y: boxScratch[1] - pad - oy,
          width: outW,
          height: outH,
          alpha: alphaOverride ?? op.alpha,
          blend: blendOverride ?? op.blend,
          matrix: passThroughMatrix,
        };
      };

      const buildRelayOrLeafOps = (op: DrawOp, ox: number, oy: number, out: GPUPlaneOperation[], os = false, allowStable = true) => {
        if (op.filters?.length) {
          const bakedSprite = tryBakeStaticIconFilterSprite(op, safeFiltersFor(op.filters), ox, oy, os);
          if (bakedSprite) {
            pushSpritesOp(out, [bakedSprite]);
            return;
          }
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
          let fx: number, fy: number, fw: number, fh: number;
          if (!op.pCorners && !op.transform && offX === 0 && offY === 0) {
            // Translation-invariant local bounds so HiDPI subpixel gliding never busts `of:` groupCache keys.
            fx = rx - pad;
            fy = ry - pad;
            fw = Math.max(1, Math.ceil(ew) + 2 * pad);
            fh = Math.max(1, Math.ceil(eh) + 2 * pad);
          } else {
            const b = op.pCorners ? measureOpBounds(op, os) : this.transformedBoundsYUp(op.transform, rx + offX, ry + offY, ew, eh, pad, pivotWorld?.[0], pivotWorld?.[1]);
            if (!b) return;
            [fx, fy, fw, fh] = b;
          }
          const gpuFilters = compiled.get(op.filters);
          const innerOps: GPUPlaneOperation[] = [];
          if (op.source && (targets.has(op.source) || (synthIds.has(op.source) && planes.has(synthIds.get(op.source)!)))) {
            const isPlaneTarget = targets.has(op.source);
            const srcId = targets.get(op.source) ?? synthIds.get(op.source)!;
            const srcPlane = planes.get(srcId);
            const colors = RESOLVE_COLOR_MATRICES(op.colors);
            const unpanX = isPlaneTarget && !overscanPlanes.has(srcId) && os ? OVERSCAN - clampedPanX : 0;
            const unpanY = isPlaneTarget && !overscanPlanes.has(srcId) && os ? OVERSCAN - clampedPanY : 0;
            innerOps.push({
              type: 'relay',
              source: srcId,
              width: isPlaneTarget ? undefined : srcPlane?.width,
              height: isPlaneTarget ? undefined : srcPlane?.height,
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
          let filterCacheKey: string | undefined;
          const singleBatch = innerOps.length === 1 ? innerOps[0] : undefined;
          const singleSprite = singleBatch?.type === 'sprites' && singleBatch.sprites.length === 1 ? singleBatch.sprites[0] : undefined;
          if (gpuFilters?.length && singleSprite && !op.source && !op.grid && !op.pCorners && !op.clip
              && !singleSprite.corners && !singleSprite.pivot && !singleSprite.clip
              && gpuFilters.every(f => !('source' in f))) {
            const frame = this.leafIcon(op, false);
            const fIdx = frame ? this.cachedOpFrame(op, frame.state, animNow, now) : -1;
            filterCacheKey = `of:${op.icon}\x1f${assetRevision(op.icon)}\x1f${fIdx}\x1f${fw},${fh},${singleSprite.x},${singleSprite.y},${singleSprite.width},${singleSprite.height},${singleSprite.alpha},${singleSprite.blend}\x1f${transformKey(singleSprite.transform)}\x1f${colorListKey(op.colors)}\x1f${gpuFilterListKey(gpuFilters, assetRevision)}`;
          }
          out.push({
            type: 'group',
            x: fx - ox,
            y: fy - oy,
            width: fw,
            height: fh,
            operations: innerOps,
            filters: gpuFilters,
            cacheKey: filterCacheKey,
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
            const isPlaneTarget = targets.has(op.source);
            const [rx, ry] = opBox(op, os);
            const off = isPlaneTarget ? undefined : synthOffsets.get(op.source);
            const offX = off?.[0] ?? 0, offY = off?.[1] ?? 0;
            const ic = icon(op.icon);
            const srcPlane = planes.get(srcId)!;
            const srcOs = overscanPlanes.has(srcId);
            const centerW = ic?.meta.w ?? srcPlane.width ?? w, centerH = ic?.meta.h ?? srcPlane.height ?? h;
            const enhance = (worldEffects(quality) || protectPresentation(quality)) && !!planeFor(op.plane).overlay
              && !!srcPlane.world && !srcPlane.empty && srcPlane.alpha !== 0 && op.alpha !== 0
              && ((!visibleGameRelay && !mastersWithGameRelay.has(op.plane)) || isActiveGamePlate(srcId, op.source))
              && op.blend <= 1 && !dataInputs.has(`plane:${op.plane}`) && !gameColorInputs.has(`plane:${op.plane}`);
            const light = enhance && (quality.gi2d || quality.bloom !== 'off')
              ? planeOps.get(srcId)?.find(input => input.blend === 4 && input.source && planes.get(targets.get(input.source)!)?.lighting)
              : undefined;
            const phase = op === this.phaseRelay ? this.cameraPhase : undefined;
            let relayX = rx - ox + offX, relayY = ry - oy + offY;
            let relayW: number | undefined, relayH: number | undefined;
            let uv: [number, number, number, number] | undefined;
            if (isPlaneTarget) {
              if (srcOs && os) {
                relayX = -ox; relayY = -oy;
                relayW = w + 2 * OVERSCAN; relayH = h + 2 * OVERSCAN;
              } else if (srcOs && !os) {
                const panX = Math.max(-OVERSCAN, Math.min(OVERSCAN, this.snapPixel(this.cameraOffset[0],0) + (phase?.[0] ?? 0)));
                const panY = Math.max(-OVERSCAN, Math.min(OVERSCAN, this.snapPixel(this.cameraOffset[1],1) + (phase?.[1] ?? 0)));
                const osW = w + 2 * OVERSCAN, osH = h + 2 * OVERSCAN;
                relayX = -ox; relayY = -oy;
                relayW = w; relayH = h;
                uv = [(OVERSCAN - panX) / osW, (OVERSCAN - panY) / osH, (OVERSCAN - panX + w) / osW, (OVERSCAN - panY + h) / osH];
              } else if (!srcOs && os) {
                relayX = (op.abs ? op.abs[0] + op.px : 0) + OVERSCAN - clampedPanX - ox + offX;
                relayY = (op.abs ? op.abs[1] + op.py : 0) + OVERSCAN - clampedPanY - oy + offY;
                relayW = srcPlane.width ?? w;
                relayH = srcPlane.height ?? h;
              } else if (phase) {
                const u = -phase[0] / w, v = -phase[1] / h;
                uv = [u, v, 1 + u, 1 + v];
              }
            } else {
              relayW = srcPlane.width;
              relayH = srcPlane.height;
            }
            let fog: GPUFogSpec | undefined;
            if (gpuFogActive && curView && srcId === fogPlateId && !os && this.fogGridSurface) {
              fog = {
                grid: this.fogGridSurface,
                gridPixels: this.fogGridPixels,
                gridVersion: this.fogGridKey,
                eyeX: fogEyeX,
                eyeY: fogEyeY,
                padPx: srcOs ? OVERSCAN : this.snapPixel(this.cameraOffset[0],0),
                padY: srcOs ? OVERSCAN : this.snapPixel(this.cameraOffset[1],1),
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
              colors: RESOLVE_COLOR_MATRICES(op.colors),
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

      const planeTargetIds = new Set(targets.values());
      // Anchor local spatial group filters (icon or sprite-target mask/displace/layer)
      // to the atom's icon center rather than the expanded group bounding box center,
      // while leaving full-screen plane render_source filters untouched and never
      // mutating plan.compiled.
      const shiftGroupFilters = (filters: readonly GPUPlaneFilter[], dx: number, dy: number): readonly GPUPlaneFilter[] => {
        if (!filters.length || (dx === 0 && dy === 0)) return filters;
        let shifted: GPUPlaneFilter[] | null = null;
        for (let i = 0; i < filters.length; i++) {
          const f = filters[i];
          if (f.type === 'mask' || f.type === 'layer') {
            if (planeTargetIds.has(f.source)) continue;
            if (!shifted) shifted = filters.slice();
            shifted[i] = { ...f, x: (f.x ?? 0) + dx, y: (f.y ?? 0) + dy };
          } else if (f.type === 'displace') {
            if (f.icon === undefined && planeTargetIds.has(f.source)) continue;
            if (!shifted) shifted = filters.slice();
            shifted[i] = { ...f, x: f.x + dx, y: f.y + dy };
          }
        }
        return shifted ?? filters;
      };

      const buildGroupOperation = (anchor: DrawOp, members: readonly DrawOp[], ox: number, oy: number, os = false, excludeSource?: string, allowStable = true): GPUPlaneOperation | null => {
        // Compute tight unpadded content bounds first.
        let left = Infinity, bottom = Infinity, right = -Infinity, top = -Infinity;
        const expand = (b: [number, number, number, number] | null) => {
          if (!b) return;
          left = Math.min(left, b[0]); bottom = Math.min(bottom, b[1]);
          right = Math.max(right, b[0] + b[2]); top = Math.max(top, b[1] + b[3]);
        };
        const groupMts = anchor.group !== undefined ? scene.groupTexts.get(anchor.group) : undefined;
        if (groupMts) for (const m of groupMts) {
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
        // Translation-invariant local bounds: keep member offsets and group dimensions integer-stable
        // across HiDPI fractional glide frames, placing subpixel position on the outer group op's x/y.
        const cx = left, cy = bottom;
        const cw = Math.max(1, Math.ceil(right - left)), ch = Math.max(1, Math.ceil(top - bottom));

        // Build inner content operations relative to [cx, cy].
        const innerOps: GPUPlaneOperation[] = [];
        const pending = groupMts?.length ? this.groupMaptextSlots(anchor, members, groupMts) : [];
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
              if (nested) {
                if (nested.type === 'sprites') pushSpritesOp(innerOps, nested.sprites);
                else innerOps.push(nested);
              }
            }
            i = run.end;
            continue;
          }
          i++;
          if (op.target?.startsWith('*') || (excludeSource && op.source === excludeSource)) continue;
          buildRelayOrLeafOps(op, cx, cy, innerOps, os, allowStable);
        }
        emitUpTo(members.length);

        const contentFilters: readonly GPUPlaneFilter[] = anchor.colors.length || anchor.alpha < 1
          ? [
              ...(anchor.colors.length ? RESOLVE_COLOR_MATRICES(anchor.colors).map((matrix): GPUPlaneFilter => ({ type: 'color', matrix })) : EMPTY_GPU_FILTERS),
              ...(anchor.alpha < 1 ? [{ type: 'color' as const, matrix: ALPHA_MATRIX_GPU(anchor.alpha) }] : EMPTY_GPU_FILTERS),
            ]
          : EMPTY_GPU_FILTERS;

        const rawAnchorFilters = (anchor.filters && compiled.get(anchor.filters)) ?? EMPTY_GPU_FILTERS;
        const pad = rawAnchorFilters.length ? this.filterPadding(safeFiltersFor(anchor.filters) ?? []) : 0;
        let originX = cx + cw / 2, originY = cy + ch / 2;
        const meta = icon(anchor.icon);
        if (meta) {
          fillOpBox(anchor, os, boxScratch);
          originX = boxScratch[0] + meta.meta.w / 2;
          originY = boxScratch[1] + meta.meta.h / 2;
        }
        let fx: number, fy: number, fw: number, fh: number;
        if (!anchor.transform) {
          fx = cx - pad; fy = cy - pad; fw = Math.max(1, cw + 2 * pad); fh = Math.max(1, ch + 2 * pad);
        } else {
          [fx, fy, fw, fh] = this.transformedBoundsYUp(anchor.transform, cx, cy, cw, ch, pad, originX, originY);
        }
        // Both [fx, fy, fw, fh] and [originX, originY] are BYOND Y-up coordinates,
        // matching GLCompositor / WebGPUCompositor / GLPlaneGraph filter x/y.
        const filterDx = meta ? originX + (anchor.transform?.[2] ?? 0) - (fx + fw / 2) : 0;
        const filterDy = meta ? originY + (anchor.transform?.[5] ?? 0) - (fy + fh / 2) : 0;
        const anchorFilters = shiftGroupFilters(rawAnchorFilters, filterDx, filterDy);

        // Fast path: single-leaf filtered overlay group (e.g. TG13 custom-height displace or material
        // layer filter opened by sprites.ts openGroup) -> CPU-bake directly into GLTextures dynamic
        // shelf atlas and emit a plain atlas sprite (0 FBOs, 0 RenderPasses, merges into parent batch!).
        const leaf = members.length === 1 ? members[0] : undefined;
        if (rawAnchorFilters.length && !anchor.transform && !contentFilters.length
            && leaf && !leaf.groupAnchor && !leaf.target && !leaf.source && !leaf.clip && !leaf.filters?.length
            && !anchor.clip && !groupMts?.length) {
          const bakedSprite = tryBakeStaticIconFilterSprite(
            leaf, safeFiltersFor(anchor.filters), ox, oy, os, anchor.blend, leaf.alpha,
          );
          if (bakedSprite) {
            const batchOp: GPUPlaneOperation = { type: 'sprites', sprites: [bakedSprite] };
            checkedBatches.add(batchOp);
            return batchOp;
          }
        }

        // A filtered icon or small static KEEP_TOGETHER group can keep its local pixels
        // as it glides across a plane. Apply its filters inside the padded surface once,
        // then position the cached result at the current frame's origin.
        const batch = innerOps.length === 1 ? innerOps[0] : undefined;
        const sprite = batch?.type === 'sprites' && batch.sprites.length === 1 ? batch.sprites[0] : undefined;
        const staticLeafBatch = batch?.type === 'sprites' && batch.sprites.length > 0 && batch.sprites.length <= 64
          && !groupMts?.length
          && batch.sprites.every(s => !s.corners && !s.pivot && !s.clip)
          && (
            (batch.sprites.length === members.length
              && members.every(m => !m.groupAnchor && !m.target && !m.source && !m.clip && !m.filters?.length && !m.grid && !m.pCorners))
            || members.every(m => !m.target && !m.source && !m.clip && !m.grid && !m.pCorners)
          );
        const leafBatchKeyStr = (): string => {
          const sprites = (batch as Extract<GPUPlaneOperation, { type: 'sprites' }>).sprites;
          const len = sprites.length;
          if (len === 1 && members.length === 1 && !members[0].groupAnchor && !members[0].filters?.length) {
            const m = members[0];
            const sp = sprites[0];
            const fr = this.leafIcon(m, false);
            const fIdx = fr ? this.cachedOpFrame(m, fr.state, animNow, now) : -1;
            return `${m.icon}\x1f${assetRevision(m.icon)}\x1f${fIdx}\x1f${sp.x},${sp.y},${sp.width},${sp.height},${sp.alpha},${sp.blend}\x1f${transformKey(sp.transform)}\x1f${colorListKey(m.colors)}`;
          }
          // Works uniformly whether inner sprites came directly from leaves OR from CPU-baked static-icon filter overlays!
          let s = '';
          for (let idx = 0; idx < len; idx++) {
            if (idx > 0) s += '\x1e';
            const sp = sprites[idx];
            const uv = sp.uv;
            const uvKey = uv ? `${uv[0]},${uv[1]},${uv[2]},${uv[3]}` : '';
            const matKey = sp.matrix ? sp.matrix.join(',') : '';
            s += `${textures.surfaceId(sp.image)}:${uvKey}\x1f${sp.x},${sp.y},${sp.width},${sp.height},${sp.alpha},${sp.blend}\x1f${transformKey(sp.transform)}\x1f${matKey}`;
          }
          return s;
        };
        if (anchorFilters.length && !anchor.transform && !contentFilters.length &&
            leaf && sprite && !leaf.groupAnchor && !leaf.target && !leaf.source && !leaf.clip &&
            !leaf.filters?.length && !sprite.corners && !sprite.pivot && !sprite.clip &&
            !groupMts?.length &&
            anchorFilters.every(filter => !('source' in filter))) {
          const x = sprite.x + cx - fx, y = sprite.y + cy - fy;
          const frame = this.leafIcon(leaf, false);
          const fIdx = frame ? this.cachedOpFrame(leaf, frame.state, animNow, now) : -1;
          const key = `gl:${leaf.icon}\x1f${assetRevision(leaf.icon)}\x1f${fIdx}\x1f${fw},${fh},${x},${y},${sprite.width},${sprite.height},${sprite.alpha},${sprite.blend}\x1f${transformKey(sprite.transform)}\x1f${colorListKey(leaf.colors)}\x1f${gpuFilterListKey(anchorFilters, assetRevision)}\x1f${filterDx},${filterDy}`;
          return {
            type: 'group', x: fx - ox, y: fy - oy, width: fw, height: fh,
            operations: [{ type: 'sprites', sprites: [{ ...sprite, x, y }] }],
            filters: anchorFilters, cacheKey: key,
            clip: shiftSurfaceClip(this.clipRect(anchor, os ? OVERSCAN : undefined), ox, oy),
            alpha: 1, blend: anchor.blend,
          };
        }

        if (!anchorFilters.length) {
          const contentCacheKey = (contentFilters.length || (batch?.type === 'sprites' && batch.sprites.length > 1)) && staticLeafBatch
            ? `gc:${cw},${ch}\x1f${colorListKey(anchor.colors)}\x1f${anchor.alpha < 1 ? anchor.alpha : 1}\x1f${leafBatchKeyStr()}`
            : undefined;
          return {
            type: 'group',
            x: cx - ox,
            y: cy - oy,
            width: cw,
            height: ch,
            operations: innerOps,
            filters: contentFilters,
            cacheKey: contentCacheKey,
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
        const outerCacheKey = staticLeafBatch && anchorFilters.every(filter => !('source' in filter))
          ? `gf:${fw},${fh},${cw},${ch},${cx - fx},${cy - fy}\x1f${anchor.transform ? `${transformKey(anchor.transform)}:${originX - fx},${originY - fy}` : ''}\x1f${colorListKey(anchor.colors)}\x1f${anchor.alpha < 1 ? anchor.alpha : 1}\x1f${gpuFilterListKey(anchorFilters, assetRevision)}\x1f${filterDx},${filterDy}\x1f${leafBatchKeyStr()}`
          : undefined;
        return {
          type: 'group',
          x: fx - ox,
          y: fy - oy,
          width: fw,
          height: fh,
          operations: [transformedInner],
          filters: anchorFilters,
          cacheKey: outerCacheKey,
          clip: shiftSurfaceClip(this.clipRect(anchor, os ? OVERSCAN : undefined), ox, oy),
          alpha: 1,
          blend: anchor.blend,
        };
      };

      const spriteSource = (name: string): { region: GLTextureRegion; width: number; height: number } | null => {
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
                empty: ops.length === 0,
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
                empty: synthOps.length === 0 && !filters?.some(filterCanMaterialize),
                revision: revisions.get(`sprite:${name}`),
              });
            }
          }
          return null;
        }
        const ic = icon(op.icon), state = ic && (ic.meta.states[op.state] ?? ic.meta.states['']);
        if (!ic || !state) { spriteImages.set(name, null); return null; }
        if (op.colors.some(Array.isArray) && !walking && !this.atlasPrefetch.hasPending()) requestRawPixels(ic.img);
        const { w: sw, h: sh, cols } = ic.meta, frame = this.cachedOpFrame(op, state, animNow, now);
        const region = textures.frame(ic.img, rawPixels.get(ic.img), (frame % cols) * sw, Math.floor(frame / cols) * sh, sw, sh, op.colors, op.icon);
        if (!region) return null;
        const resolved = !op.transform && op.alpha === 1
          ? { region, width: sw, height: sh }
          : { region: { image: textures.slate(region, sw, sh, op.alpha, op.transform), uv: [0, 0, 1, 1] as [number, number, number, number] }, width: sw, height: sh };
        spriteImages.set(name, resolved);
        return resolved;
      };

      gpu.beginFrame?.(this.devtools?.isTelemetryOpen);
      this.gpuGraph!.walls = undefined;
      this.gpuGraph!.lighting = curView ? {
        lights: frameLights.lights, lightsKey: frameLights.key, origin: [(curView.cx-curView.rx-1)*TILE, (curView.cy-curView.ry-1)*TILE],
        z: curView.cz, solid: curView.sightSolidOpaque ?? curView.sightTurfOpaque,
        transform: [w,h,this.snapPixel(this.cameraOffset[0],0),this.snapPixel(this.cameraOffset[1],1)]
      } : undefined;
      this.gpuGraph!.physicalMotion = this.rasterScale.some(s => s > 1);
      this.gpuGraph!.setAdaptiveFast(this.gpuAdaptiveFast);
      this.gpuGraph!.setRapidMotion(walking || this.cameraGliding(now));
      if ((gpuFogActive || quality.smoothLighting || quality.gi2d || quality.volumetric) && curView) {
        const cols = 2 * curView.rx + 1, rows = 2 * curView.ry + 1;
        const nextFogKey = `${cols}x${rows}:${curView.sightShade}:${curView.sightOpaque}:${curView.sightSolidOpaque ?? curView.sightTurfOpaque ?? ''}`;
        if (!this.fogGridSurface || this.fogGridSurface.width !== cols || this.fogGridSurface.height !== rows) {
          if (this.fogGridSurface) gpu.destroy(this.fogGridSurface);
          this.fogGridSurface = gpu.create(cols, rows);
          this.fogGridPixels = undefined;
          this.fogGridKey = '';
        }
        if (this.fogGridKey !== nextFogKey) {
          const gridPixels = buildFogGrid(curView.sightOpaque ? curView : {...curView, sightOpaque:curView.sightSolidOpaque ?? curView.sightTurfOpaque});
          if (gridPixels) {
            gpu.upload(this.fogGridSurface, gridPixels);
            this.fogGridPixels = gridPixels;
            this.fogGridKey = nextFogKey;
          }
        }
        if ((curView.sightSolidOpaque || curView.sightTurfOpaque) && this.fogGridKey === nextFogKey) {
          const transform = [w,h,this.snapPixel(this.cameraOffset[0],0),this.snapPixel(this.cameraOffset[1],1)] as const;
          this.gpuGraph!.walls = {grid:this.fogGridSurface, transform, version: `${nextFogKey}|t=${transform.join(',')}`};
        }
      }
      try {
        // Upload filter inputs before ordinary sprites. While a cold mask is
        // deferred, draw its plane without that filter instead of blanking it.
        const deferredMasks = this.gpuDeferredMasksScratch;
        deferredMasks.clear();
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
            empty: ops.length === 0,
            revision: revisions.get(`icon:${iconPath}`),
          });
        }
        for (const [input, original] of compiled) {
          // Deferred uploads are frame-local. Never splice a cached descriptor.
          if (!original.some(f => (f.type === 'displace' && f.icon) || ('source' in f && deferredMasks.has(f.source!)))) continue;
          if (compiled === plan.compiled) compiled = new Map(compiled);
          const filters = original.slice();
          compiled.set(input, filters);
          for (const plane of planes.values()) if (plane.filters === original) plane.filters = filters;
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
        const needSplitHud = protectPresentation(quality) && (
          quality.sharpening > 0
          || quality.atmosphere
          || quality.resolutionScale === 'auto-integer'
          || this.presentationSize.width > w
          || this.presentationSize.height > h
        );
        const emitMtsInto = (dest: GPUPlaneOperation[], list: readonly MaptextOp[] | undefined, os: boolean) => {
          if (!list?.length) return;
          const sprites: GPUSprite[] = [];
          for (let i = 0; i < list.length; i++) {
            const sp = makeMaptextSprite(list[i], 0, 0, true, os);
            if (sp) sprites.push(sp);
          }
          pushSpritesOp(dest, sprites);
        };
        const emitDynamicRange = (
          dest: GPUPlaneOperation[],
          ops: readonly DrawOp[],
          start: number,
          end: number,
          os: boolean,
          before: ReadonlyMap<DrawOp, MaptextOp[]>,
          after: ReadonlyMap<DrawOp, MaptextOp[]>,
        ) => {
          const dynOut = this.gpuDynOutScratch;
          dynOut.length = 0;
          for (let opIndex = start; opIndex < end;) {
            const op = ops[opIndex];
            emitMtsInto(dynOut, before.get(op), os);
            if (op.groupAnchor && op.group !== undefined) {
              const run = this.groupRun(ops, opIndex, groupAnchors);
              if (!op.target?.startsWith('*')) {
                const groupOp = buildGroupOperation(op, run.members, 0, 0, os);
                if (groupOp) dynOut.push(groupOp);
              }
              opIndex = run.end;
              continue;
            }
            opIndex++;
            if (op.target?.startsWith('*')) {
              emitMtsInto(dynOut, after.get(op), os);
              continue;
            }
            buildRelayOrLeafOps(op, 0, 0, dynOut, os);
            emitMtsInto(dynOut, after.get(op), os);
          }
          for (let d = 0; d < dynOut.length; d++) dest.push(dynOut[d]);
          dynOut.length = 0;
        };
        for (const [id, ops] of planeOps) {
          const plane = planeFor(id);
          if (plane.empty || plane.alpha === 0) continue;
          const os = overscanPlanes.has(id);
          const requireHud = needSplitHud && !!plane.gameRelay;
          if (this.gpuGraph!.hasCached(plane, this.presentationSize, requireHud) && !requireHud) {
            plane.operationsElided = true;
            // Keep visible elided planes' GPU textures and dynamic atlas slots warm
            // so active pages/entries are never evicted while the plane is cached.
            const elidedCache = this.planeSpriteCache.get(id);
            if (elidedCache && elidedCache.textures === textures) {
              textures.touchPinTokens(elidedCache.pinTokens);
              const segs = elidedCache.segments;
              for (let s = 0; s < segs.length; s++) {
                const seg = segs[s];
                if (seg.kind !== 'static-batch') continue;
                const dslots = seg.dynamicSlots;
                for (let j = 0; j < dslots.length; j++) {
                  const slot = dslots[j];
                  if (slot.animated && slot.pinToken) textures.touchPinToken(slot.pinToken);
                }
              }
            }
            continue;
          }
          const outOps = plane.operations as GPUPlaneOperation[];
          outOps.length = 0;
          const planeAnimRev = this.animationRevisions.get(id) ?? 0;
          const planeLayoutRev = this.gpuLayout?.planes.get(id)?.revision ?? -1;
          const allowPlaneCache = this.stableSpriteCommands && shade?.id !== id && !(xrayRootOps.length && !os);
          let reusedPlane = false;
          const exactCamDelta = (rScaleX === 1 || rScaleX === 2 || rScaleX === 4 || rScaleX === 0.5 || rScaleX === 0.25)
            && (rScaleY === 1 || rScaleY === 2 || rScaleY === 4 || rScaleY === 0.5 || rScaleY === 0.25);
          const planeBoundAnims = this.boundAnimPlanes.get(id) ?? 0;
          if (allowPlaneCache) {
            const cached = this.planeSpriteCache.get(id);
            const commonMatch = !!cached && cached.textures === textures
              && cached.opsLen === ops.length && cached.os === os
              && cached.assets === assets && cached.deferredRev === deferred && cached.rawRev === rawRev
              && (!this.particlePlanes.has(id) || cached.animationRev === planeAnimRev);
            let glidesCompatible = cached ? cached.glideIdsVersion === this.glideIdsVersion : false;
            if (cached && !glidesCompatible) {
              glidesCompatible = true;
              const staticIds = cached.staticWorldIds;
              if (staticIds && hasGlides) {
                for (const gid of this.glides.keys()) {
                  if (staticIds.has(gid)) { glidesCompatible = false; break; }
                }
              }
            }
            const geomMatch = commonMatch && (cached.cameraDependent
              ? (
                  (cached.scene === scene && cached.view === curView)
                  || (
                    planeLayoutRev >= 0
                    && cached.layoutRev === planeLayoutRev
                    && cached.canvasW === w && cached.canvasH === h
                    && !!cached.view === !!curView
                    && cached.eyeId === vEyeId
                    && cached.eyeMount === vEyeMount
                    && !cached.hasSteps && !hasSteps
                    && !cached.hasMaptexts
                    && cached.boundAnimCount === 0 && planeBoundAnims === 0
                  )
                )
                && (os || (cached.scaleX === rScaleX && cached.scaleY === rScaleY))
                && glidesCompatible
              : cached.layoutRev === planeLayoutRev && cached.canvasW === w && cached.canvasH === h);
            if (geomMatch && textures.touchPinTokens(cached.pinTokens)) {
              if (cached.pendingRawImages && !walking && !this.atlasPrefetch.hasPending()) {
                for (let ri = 0; ri < cached.pendingRawImages.length; ri++) requestRawPixels(cached.pendingRawImages[ri]);
                cached.pendingRawImages = null;
              }
              const opsChanged = cached.ops !== ops;
              const animChanged = cached.animationRev !== planeAnimRev || opsChanged;
              const dOriginX = (originTileX - cached.originTileX) * TILE;
              const dOriginY = (originTileY - cached.originTileY) * TILE;
              const originShifted = dOriginX !== 0 || dOriginY !== 0;
              const dCamX = (!os ? snapCamX - cached.snapCamX : 0) + dOriginX;
              const dCamY = (!os ? snapCamY - cached.snapCamY : 0) + dOriginY;
              const camShifted = dCamX !== 0 || dCamY !== 0;
              const finiteCam = !camShifted || (Number.isFinite(snapCamX) && Number.isFinite(snapCamY) && Number.isFinite(dOriginX) && Number.isFinite(dOriginY));
              const { before, after, tail } = cached.maptextSlots;
              let ok = true;
              const segs = cached.segments;
              for (let s = 0; s < segs.length; s++) {
                const seg = segs[s];
                if (seg.kind === 'static-batch') {
                  let batchChecked = seg.staticChecked && (seg.isAbs || finiteCam);
                  if (camShifted && !seg.isAbs) {
                    const list = seg.batch.sprites;
                    const baseXY = seg.baseXY;
                    if (baseXY) {
                      if (originShifted) {
                        for (let i = 0; i < list.length; i++) {
                          const bx = baseXY[i * 2] + dOriginX;
                          const by = baseXY[i * 2 + 1] + dOriginY;
                          baseXY[i * 2] = bx;
                          baseXY[i * 2 + 1] = by;
                          const sp = list[i];
                          sp.x = bx + snapCamX;
                          sp.y = by + snapCamY;
                        }
                      } else {
                        for (let i = 0; i < list.length; i++) {
                          const sp = list[i];
                          sp.x = baseXY[i * 2] + snapCamX;
                          sp.y = baseXY[i * 2 + 1] + snapCamY;
                        }
                      }
                    } else {
                      for (let i = 0; i < list.length; i++) {
                        const sp = list[i];
                        sp.x += dCamX;
                        sp.y += dCamY;
                      }
                    }
                  }
                  const dslots = seg.dynamicSlots;
                  for (let j = 0; j < dslots.length; j++) {
                    const slot = dslots[j];
                    if (opsChanged) {
                      const nextOp = ops[slot.opIndex];
                      if (!nextOp || slot.boundAnim !== this.boundAnimOps.has(nextOp)) {
                        ok = false;
                        break;
                      }
                      slot.op = nextOp;
                    }
                    const op = slot.op;
                    const sprite = slot.sprite;
                    if (animChanged && slot.boundAnim) {
                      if (op.filters?.length || op.colors.length > 1 || op.clip
                          || op.source || op.grid || op.pCorners) {
                        ok = false;
                        break;
                      }
                      if (op.colors !== slot.colors) {
                        if (op.colors.length === 0) {
                          sprite.matrix = undefined;
                          slot.matrixFinite = true;
                          slot.colors = op.colors;
                        } else {
                          const colorEntry = resolveLeafColorEntry(op.colors, slot.image);
                          if (!colorEntry.matrix) { ok = false; break; }
                          sprite.matrix = colorEntry.matrix;
                          slot.matrixFinite = colorEntry.finite;
                          slot.colors = op.colors;
                        }
                      }
                      if (sprite.transform !== op.transform) {
                        sprite.transform = op.transform;
                        slot.transformFinite = finiteVector(op.transform);
                      }
                    }
                    if (slot.gliding || (animChanged && slot.boundAnim)) {
                      fillOpBox(op, os, boxScratch);
                      sprite.x = boxScratch[0];
                      sprite.y = boxScratch[1];
                      sprite.alpha = op.alpha;
                      if (seg.baseXY && !slot.gliding && !seg.isAbs) {
                        seg.baseXY[slot.batchIdx * 2] = boxScratch[0] - snapCamX;
                        seg.baseXY[slot.batchIdx * 2 + 1] = boxScratch[1] - snapCamY;
                      }
                    }
                    if (slot.animated) {
                      const animFrame = this.cachedOpFrame(op, slot.state, animNow, now);
                      if (animFrame !== slot.spriteFrame) {
                        const raw = rawPixels.get(slot.image);
                        const region = textures.frame(
                          slot.image, raw,
                          (animFrame % slot.cols) * slot.width,
                          Math.floor(animFrame / slot.cols) * slot.height,
                          slot.width, slot.height, NO_COLORS, op.icon,
                        );
                        if (!region) { ok = false; break; }
                        sprite.image = region.image;
                        sprite.uv = region.uv;
                        slot.spriteFrame = animFrame;
                        slot.pinToken = textures.getPinToken(region.image, region.uv);
                      } else if (slot.pinToken ? !textures.touchPinToken(slot.pinToken) : !textures.pin(sprite.image, sprite.uv)) {
                        ok = false;
                        break;
                      }
                    }
                    if (batchChecked && (!Number.isFinite(sprite.x) || !Number.isFinite(sprite.y)
                        || !Number.isFinite(sprite.alpha) || !slot.matrixFinite || !slot.transformFinite)) {
                      batchChecked = false;
                    }
                  }
                  if (!ok) break;
                  outOps.push(seg.batch);
                  if (batchChecked) checkedBatches.add(seg.batch);
                } else {
                  emitDynamicRange(outOps, ops, seg.startOpIndex, seg.endOpIndex, os, before, after);
                }
              }
              if (ok) {
                if (tail.length) {
                  const tailOut: GPUPlaneOperation[] = [];
                  emitMtsInto(tailOut, tail, os);
                  for (let t = 0; t < tailOut.length; t++) outOps.push(tailOut[t]);
                }
                cached.scene = scene;
                cached.view = curView;
                cached.ops = ops;
                cached.camX = camX;
                cached.camY = camY;
                cached.snapCamX = snapCamX;
                cached.snapCamY = snapCamY;
                cached.originTileX = originTileX;
                cached.originTileY = originTileY;
                cached.glideIdsVersion = this.glideIdsVersion;
                cached.animationRev = planeAnimRev;
                this.planeSpriteCacheHits++;
                reusedPlane = true;
              } else {
                outOps.length = 0;
                this.planeSpriteCache.delete(id);
              }
            }
          }
          if (reusedPlane) continue;

          const mtSlots = this.cachedMaptextSlots(scene, id, ops);
          const { before, after, tail } = mtSlots;
          if (allowPlaneCache) {
            const segments: PlaneCacheSegment[] = [];
            const pinTokenSet = new Set<TexturePinToken>();
            let staticWorldIds: Set<number> | null = null;
            let pendingRawSet: Set<HTMLImageElement> | null = null;
            let currentStaticSeg: Extract<PlaneCacheSegment, { kind: 'static-batch' }> | null = null;
            let currentBaseXY: number[] | null = null;
            let currentDynRange: Extract<PlaneCacheSegment, { kind: 'dynamic-range' }> | null = null;
            let dynOut: GPUPlaneOperation[] | null = null;
            let canSaveCache = true;
            let hasStaticSeg = false;
            let cameraDependent = before.size > 0 || after.size > 0 || tail.length > 0;
            const flushStaticSeg = () => {
              if (!currentStaticSeg) return;
              if (currentBaseXY) {
                currentStaticSeg.baseXY = new Float64Array(currentBaseXY);
                currentBaseXY = null;
              }
              segments.push(currentStaticSeg);
              outOps.push(currentStaticSeg.batch);
              let batchChecked = currentStaticSeg.staticChecked;
              if (batchChecked) {
                const dslots = currentStaticSeg.dynamicSlots;
                for (let j = 0; j < dslots.length; j++) {
                  const s = dslots[j].sprite;
                  if (!Number.isFinite(s.x) || !Number.isFinite(s.y) || !Number.isFinite(s.alpha)
                      || !dslots[j].matrixFinite || !dslots[j].transformFinite) {
                    batchChecked = false;
                    break;
                  }
                }
              }
              if (batchChecked) checkedBatches.add(currentStaticSeg.batch);
              hasStaticSeg = true;
              currentStaticSeg = null;
            };
            const flushDynRange = () => {
              if (!currentDynRange) return;
              segments.push(currentDynRange);
              if (dynOut) {
                for (let d = 0; d < dynOut.length; d++) outOps.push(dynOut[d]);
              }
              currentDynRange = null;
              dynOut = null;
            };
            for (let opIndex = 0; opIndex < ops.length;) {
              const op = ops[opIndex];
              if (!op.abs) cameraDependent = true;
              const hasBeforeMt = before.size > 0 && before.has(op);
              const hasAfterMt = after.size > 0 && after.has(op);
              if (!hasBeforeMt && !hasAfterMt && !op.groupAnchor && !op.target?.startsWith('*')
                  && (!os || !op.abs) && !op.source && !op.filters?.length && !op.grid
                  && op.group === undefined && !op.clip && !op.pCorners && op.colors.length <= 1) {
                fillOpBox(op, os, boxScratch);
                const rx = boxScratch[0], ry = boxScratch[1];
                if (Number.isFinite(rx) && Number.isFinite(ry)) {
                  const resolved = resolveStableSprite(op, rx, ry, os, id);
                  if (resolved && !resolved.deferred) {
                    const { sprite, old } = resolved;
                    const isAbs = !!op.abs;
                    flushDynRange();
                    if (currentStaticSeg && currentStaticSeg.isAbs !== isAbs) flushStaticSeg();
                    if (!currentStaticSeg) {
                      currentStaticSeg = {
                        kind: 'static-batch',
                        batch: { type: 'sprites', sprites: [] },
                        isAbs,
                        baseXY: null,
                        staticChecked: true,
                        dynamicSlots: [],
                      };
                      currentBaseXY = (!os && !isAbs && !exactCamDelta) ? [] : null;
                    }
                    const batchIdx = (currentStaticSeg.batch.sprites as GPUSprite[]).length;
                    (currentStaticSeg.batch.sprites as GPUSprite[]).push(sprite);
                    if (currentBaseXY) {
                      currentBaseXY.push(rx - snapCamX, ry - snapCamY);
                    }
                    if (op.colors.length === 1 && (walking || this.atlasPrefetch.hasPending())) {
                      const ce = this.leafColors.get(op.colors);
                      if (ce?.needsRaw && !rawPixels.has(old.image)) {
                        (pendingRawSet ??= new Set()).add(old.image);
                      }
                    }
                    const isAnimated = old.state.f > 1;
                    const isGliding = !op.abs && ((hasGlides && this.glides.has(op.id)) || op.id === vEyeId || op.id === vEyeMount
                      || (hasSteps && stepMap!.has(op.id)));
                    const isBoundAnim = this.boundAnimOps.has(op);
                    if (isAnimated || isGliding || isBoundAnim) {
                      if (!isGliding && !op.abs) (staticWorldIds ??= new Set()).add(op.id);
                      currentStaticSeg.dynamicSlots.push({
                        opIndex, batchIdx, op, sprite, animated: isAnimated, gliding: isGliding, boundAnim: isBoundAnim,
                        image: old.image, state: old.state, cols: old.cols,
                        width: sprite.width, height: sprite.height,
                        spriteFrame: old.spriteFrame, colors: op.colors,
                        matrixFinite: old.matrixFinite, transformFinite: old.transformFinite, pinToken: old.pinToken,
                      });
                      if (!isAnimated) {
                        if (old.pinToken) pinTokenSet.add(old.pinToken);
                        else canSaveCache = false;
                      }
                    } else {
                      if (!op.abs) (staticWorldIds ??= new Set()).add(op.id);
                      if (!Number.isFinite(sprite.alpha) || !old.matrixFinite || !old.transformFinite) {
                        currentStaticSeg.staticChecked = false;
                      }
                      if (old.pinToken) pinTokenSet.add(old.pinToken);
                      else canSaveCache = false;
                    }
                    opIndex++;
                    continue;
                  }
                  if (resolved?.deferred) {
                    canSaveCache = false;
                    opIndex++;
                    continue;
                  }
                  // If icon itself isn't loaded yet, nothing is emitted (assets bump invalidates cache when it arrives).
                  if (!this.leafIcon(op, false)) {
                    opIndex++;
                    continue;
                  }
                }
              }
              if (!hasBeforeMt && !hasAfterMt && !op.groupAnchor && op.target?.startsWith('*')) {
                opIndex++;
                continue;
              }
              cameraDependent = true;
              flushStaticSeg();
              if (!currentDynRange) {
                currentDynRange = { kind: 'dynamic-range', startOpIndex: opIndex, endOpIndex: opIndex };
                dynOut = [];
              }
              emitMtsInto(dynOut!, before.get(op), os);
              if (op.groupAnchor && op.group !== undefined) {
                const run = this.groupRun(ops, opIndex, groupAnchors);
                if (!op.target?.startsWith('*')) {
                  const groupOp = buildGroupOperation(op, run.members, 0, 0, os);
                  if (groupOp) dynOut!.push(groupOp);
                }
                opIndex = run.end;
                currentDynRange.endOpIndex = opIndex;
                continue;
              }
              opIndex++;
              currentDynRange.endOpIndex = opIndex;
              if (op.target?.startsWith('*')) {
                emitMtsInto(dynOut!, after.get(op), os);
                continue;
              }
              buildRelayOrLeafOps(op, 0, 0, dynOut!, os);
              emitMtsInto(dynOut!, after.get(op), os);
            }
            flushStaticSeg();
            flushDynRange();
            if (tail.length) {
              const tailOut: GPUPlaneOperation[] = [];
              emitMtsInto(tailOut, tail, os);
              for (let t = 0; t < tailOut.length; t++) outOps.push(tailOut[t]);
            }
            if (canSaveCache && hasStaticSeg) {
              this.planeSpriteCache.set(id, {
                scene, view: curView, layoutRev: planeLayoutRev, ops, cameraDependent,
                canvasW: w, canvasH: h, textures, opsLen: ops.length, os,
                camX, camY, snapCamX, snapCamY, originTileX, originTileY,
                eyeId: vEyeId, eyeMount: vEyeMount, hasSteps,
                hasMaptexts: before.size > 0 || after.size > 0 || tail.length > 0,
                boundAnimCount: planeBoundAnims,
                staticWorldIds,
                scaleX: rScaleX, scaleY: rScaleY,
                assets, deferredRev: deferred, rawRev,
                glideIdsVersion: this.glideIdsVersion, animationRev: planeAnimRev,
                segments, pinTokens: Array.from(pinTokenSet),
                pendingRawImages: pendingRawSet ? Array.from(pendingRawSet) : null,
                maptextSlots: mtSlots,
              });
              this.planeSpriteCacheBuilds++;
            } else {
              this.planeSpriteCache.delete(id);
            }
            continue;
          }

          this.planeSpriteCache.delete(id);
          const emitMts = (list: readonly MaptextOp[] | undefined) => emitMtsInto(outOps, list, os);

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
        if (this.planeSpriteCache.size > planeOps.size + 16) {
          for (const id of this.planeSpriteCache.keys()) if (!planeOps.has(id)) this.planeSpriteCache.delete(id);
        }

        for (const [name, id] of synthIds) {
          const plane = planes.get(id);
          if (plane) plane.hiDpi = quality.hidpiMaptext && textSurfaces.has(`sprite:${name}`);
        }
        if (gpu.focusedLighting) {
          const [ox, oy] = this.rasterViewOrigin();
          this.gpuGraph!.worldOrigin = [ox, oy, curView?.cz ?? 0];
        }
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
        spriteImages.clear();
        synthOffsets.clear();
        checkedBatches.clear();
        this.gpuDeferredMasksScratch.clear();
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
    } finally {
      planes.clear();
      dataInputs.clear();
      gameColorInputs.clear();
      inactiveGameInputs.clear();
      mastersWithGameRelay.clear();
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

  private displace(ctx: CanvasRenderingContext2D, filter: AppearanceFilter, resolve?: (name: string) => HTMLCanvasElement | null, scale: SurfaceScale = UNIT_SCALE, anchorShift?: readonly [number, number]) {
    const map = filter.render_source ? resolve?.(filter.render_source) : filter.icon && this.iconMaskCanvas(filter.icon);
    if (map) {
      const localShift = anchorShift && (!filter.render_source || !this.sceneIndex().targets.has(filter.render_source)) ? anchorShift : undefined;
      try {
        displaceCanvas(ctx, this.canvasFilterSource(map, scale), (filter.x ?? 0) * scale[0] + (localShift?.[0] ?? 0),
          (filter.y ?? 0) * scale[1] + (localShift?.[1] ?? 0), (filter.size ?? 32) * Math.max(...scale), filter.flags);
      }
      catch (error) { this.warnTaintedGroup(error); }
    }
  }

  /** Apply an appearance's sprite filters in order on a local surface.
   * `anchorCenter` (when provided) is the atom icon's center in surface-local
   * logical Y-down coordinates so local spatial filters align to the atom
   * rather than the expanded group bounding box center. */
  private applySpriteFilters(ctx: CanvasRenderingContext2D, width: number, height: number, filters: readonly AppearanceFilter[], resolveMask?: (name: string) => HTMLCanvasElement | null, scale: SurfaceScale = UNIT_SCALE, anchorCenter?: readonly [number, number]): void {
    const density = Math.max(...scale);
    // Physical BYOND (Y-up) offset from surface center to atom icon center.
    const anchorShift: readonly [number, number] | undefined = anchorCenter
      ? [anchorCenter[0] * scale[0] - width / 2, height / 2 - anchorCenter[1] * scale[1]]
      : undefined;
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
        this.displace(ctx, filter, resolveMask, scale, anchorShift);
      } else if (filter.type === 'alpha' && (filter.render_source || filter.icon)) {
        const input = filter.render_source ? (resolveMask?.(filter.render_source) ?? null) : this.iconMaskCanvas(filter.icon!);
        if (!input) continue;
        const mask = this.canvasFilterSource(input, scale);
        const localShift = anchorShift && (!filter.render_source || !this.sceneIndex().targets.has(filter.render_source)) ? anchorShift : undefined;
        const [mx, my] = alphaMaskOffset(
          width,
          height,
          mask.width,
          mask.height,
          (filter.x ?? 0) * scale[0] + (localShift?.[0] ?? 0),
          (filter.y ?? 0) * scale[1] + (localShift?.[1] ?? 0),
        );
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
        applyColorMatrices(data.data, colors, true);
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
    const anchorCenter: [number, number] | undefined = iconMeta
      ? [originX + (anchor.transform?.[2] ?? 0) - fx, originY - (anchor.transform?.[5] ?? 0) - fy]
      : undefined;
    this.applySpriteFilters(sctx, surface.width, surface.height, anchor.filters ?? [], resolveMask, finalDensity, anchorCenter);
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
    this.ensureLayout(now);
    const animNow = this.peekAnimClock(now);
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
      return state && state.f > 1 ? opFrameIndex(state, op, animNow, true, !!state.movement && !op.screen && this.isAtomMoving(op.id, now)) : null;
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
        const frame = opFrameIndex(state, op, animNow, true, !!state.movement && !op.screen && this.isAtomMoving(op.id, now));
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
        applyAppearanceColors(data.data, op.colors);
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
          applyAppearanceColors(data.data, op.colors);
          t.putImageData(data, 0, 0);
          if (key !== null) this.pipelineTinted.set(key, tinted, tinted.width * tinted.height * 4);
        }
        return { image: tinted, sw, sh };
      }
      return this.iconFrame(op, now, true, animNow);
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
      const panX = this.snapPixel(this.cameraOffset[0],0), panY = this.snapPixel(this.cameraOffset[1],1);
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
            sprites.push({ op, ic, frame: opFrameIndex(state, op, animNow, true, !!state.movement && !op.screen && this.isAtomMoving(op.id, now)), x, y });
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
      const { before, after, tail } = this.cachedMaptextSlots(scene, plane, planeOps);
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
          applyColorMatrices(data.data, colors, true);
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

function isSafeReplayId(id: string): boolean {
  return id.length > 0 && id.length <= 128 && !id.startsWith('.') && !id.includes('..') && /^[A-Za-z0-9._-]+$/.test(id);
}

function isValidReplaySourceUrl(raw: string): boolean {
  const rel = /^\/(?:[A-Za-z0-9._-]+\/)*api\/replays\/([A-Za-z0-9._-]+)\/file$/.exec(raw);
  if (rel) return isSafeReplayId(rel[1]);
  try {
    const parsed = new URL(raw);
    if ((parsed.protocol !== 'http:' && parsed.protocol !== 'https:') || parsed.username || parsed.password || parsed.search || parsed.hash) {
      return false;
    }
    const m = /^(?:\/[A-Za-z0-9._-]+)*\/api\/replays\/([A-Za-z0-9._-]+)\/file$/.exec(parsed.pathname);
    return Boolean(m && isSafeReplayId(m[1]));
  } catch {
    return false;
  }
}

function deriveReplayAssetBase(source: File | string, explicitAssetBase?: string | null): string {
  const explicit = (explicitAssetBase ?? '').trim();
  if (explicit) {
    try {
      const parsed = new URL(explicit);
      if ((parsed.protocol === 'http:' || parsed.protocol === 'https:') && !parsed.username && !parsed.password) {
        const cleanPath = parsed.pathname === '/' ? '' : parsed.pathname.replace(/\/+$/, '');
        return `${parsed.origin}${cleanPath}`;
      }
    } catch {
      /* fall through */
    }
  }
  if (typeof source === 'string' && /^https?:\/\//i.test(source)) {
    try {
      const parsed = new URL(source);
      if ((parsed.protocol === 'http:' || parsed.protocol === 'https:') && !parsed.username && !parsed.password) {
        const stripped = parsed.pathname.replace(/\/api\/replays\/[A-Za-z0-9._-]+\/file$/, '');
        const cleanPath = stripped === '/' ? '' : stripped.replace(/\/+$/, '');
        return `${parsed.origin}${cleanPath}`;
      }
    } catch {
      /* ignore */
    }
  }
  return '';
}

async function openPlayback(source:File|string, explicitLocale?:string | null, initialExportOpen=false, explicitAssetBase?:string | null) {
  const locale = normalizeLocale(explicitLocale || qs.get('locale') || document.documentElement.lang || navigator.language, 'zh-Hans');
  const resolvedAssetBase = deriveReplayAssetBase(source, explicitAssetBase);
  setServerBase(resolvedAssetBase || null);
  const close=()=>{
    setServerBase(null);
    if (window.parent !== window) window.parent.postMessage('replay-close',location.origin);
    else location.href = location.pathname;
  };
  const fail=(error:unknown)=>{
    const notice=document.createElement('button');
    notice.style.cssText='position:fixed;inset:30%;z-index:2147483647;background:var(--bg-2);color:var(--fg);border-radius:6px;border:1px solid var(--win-edge,var(--edge));border-left:3px solid var(--bad,#d13438);padding:16px;font:500 13px/1.5 var(--font,system-ui);box-shadow:var(--shadow,0 8px 24px rgb(0 0 0 / .45));cursor:pointer';
    notice.textContent=String(error)+' · '+replayText(locale, 'returnToLauncher');
    notice.onclick=close;
    document.body.append(notice);
  };
  try {
    const archive=typeof source==='string' ? await streamReplay(source) : await decodeReplay(new Uint8Array(await source.arrayBuffer()));
    const replayTitle=replayText(locale, 'replayTitle');
    autologin(locale);
    enterReplay(replayTitle);
    const game=new Game(replayTitle,locale,undefined,true);
    if (archive.flags & FLAG_POV_SINGLE_VIEW) {
      const {assets}=await archive.segment(0);
      if (assets) await restoreClip(assets,game.replayAudio);
    }
    let exportActive = false;
    let player!: ReplayPlayer;
    const videoFormats = detectVideoFormats();
    const dockStatContainer = document.getElementById('stat-pane');
    const dockChatContainer = document.getElementById('chat-pane');
    const hud=replayHUD(document,command=>{
      if (command.action==='close') {hud.dispose();close();}
      if (exportActive) return;
      void player.control(command).catch(fail);
    }, locale, {
      rate: (archive.flags & FLAG_POV_SINGLE_VIEW)
        ? archive.header.record_hz
        : Math.min(1000, 10 / archive.header.tick_lag),
      roundId: archive.header.game_round_id ?? archive.header.round_id,
      formats: videoFormats.map(f => ({ id: f.id, label: f.label, ext: f.ext })),
      videoFormatLabel: videoFormats[0]?.label ?? null,
      initialOpen: initialExportOpen || qs.get('export') === '1',
      exportVideo: async (opts) => {
        exportActive = true;
        try {
          const result = await exportReplayClipVideo({
            player,
            getCanvas: () => game.getOutputCanvas(),
            setRenderHook: (fn) => { game.onFrameRendered = fn; },
            forceRedraw: () => game.forceRedraw(),
            options: opts,
          });
          const filename = formatClipFilename(archive.header.game_round_id ?? archive.header.round_id, opts.startTick, opts.endTick, result.ext);
          triggerBlobDownload(result.blob, filename);
          return { filename, size: result.blob.size };
        } finally {
          exportActive = false;
        }
      },
      exportDmrec: async (opts) => {
        exportActive = true;
        try {
          const bytes = await exportReplayClipDmrec(archive, opts);
          const blob = new Blob([bytes as Uint8Array<ArrayBuffer>], { type: 'application/octet-stream' });
          const filename = formatClipFilename(archive.header.game_round_id ?? archive.header.round_id, opts.startTick, opts.endTick, 'dmrec');
          triggerBlobDownload(blob, filename);
          return { filename, size: blob.size };
        } finally {
          exportActive = false;
        }
      },
    }, {
      statContainer: dockStatContainer,
      chatContainer: dockChatContainer,
      toggleSidebar: () => document.getElementById('side-toggle')?.click(),
      isSidebarCollapsed: () => document.getElementById('side')?.classList.contains('collapsed') ?? false,
    });
    player=new ReplayPlayer(archive,m=>{
      // When replay chat/stat panels are docked in the sidebar, skip duplicating
      // hidden #out / #stat-pane DOM nodes on every 4x playback tick.
      if (dockChatContainer && m.t === 'output' && !m.control) return;
      if (dockStatContainer && m.t === 'statpanels') return;
      game.onMessage(m);
    },state=>{
      game.replayRate=state.playing ? state.speed : 0;
      hud.update(state);
    },()=>game.resetPlayback());
    await player.seek(player.state.first);
    let previous=performance.now();
    const frame=(now:number)=>{
      if (!exportActive) {
        void player.advance(now-previous).catch(error=>{player.state.playing=false;fail(error);});
      }
      previous=now;
      requestAnimationFrame(frame);
    };
    requestAnimationFrame(frame);
  } catch (error) { fail(error); }
}

const replayParam = qs.get('replay');
if (replayParam==='1' && window.parent!==window) {
  const receive=(e:MessageEvent)=>{
    if (e.origin!==location.origin || e.source!==window.parent) return;
    const source=e.data?.source;
    if (!(source instanceof File) && !(typeof source==='string' && isValidReplaySourceUrl(source))) return;
    window.removeEventListener('message',receive);
    void openPlayback(
      source,
      typeof e.data?.locale === 'string' ? e.data.locale : undefined,
      e.data?.export === true,
      typeof e.data?.assetBase === 'string' ? e.data.assetBase : undefined,
    );
  };
  window.addEventListener('message',receive);
  window.parent.postMessage('replay-ready',location.origin);
} else if (replayParam && isSafeReplayId(replayParam) && replayParam !== '1') {
  void openPlayback(serverPath(`/api/replays/${encodeURIComponent(replayParam)}/file`));
} else await startAuth(() => {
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
