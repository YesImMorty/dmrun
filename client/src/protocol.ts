import type { Color } from './color.js';
import type { Transform } from './transform.js';
import type { AnimSlice, AnimTrack } from './animate.js';
import type { ParticleSpec } from './particles.js';
import type { SoundCue } from './sound.js';
import type { MapCursorSpec } from './map-cursor.js';
import type { Skin } from './skin.js';

export interface AppearanceFilter {
  type?: string;
  x?: number;
  y?: number;
  flags?: number;
  size?: number;
  offset?: number;
  icon?: string;
  render_source?: string;
  blend_mode?: number;
  transform?: Transform;
  color?: Color;
  space?: number;
  /** Bloom: per-channel color cutoff (a color, not a matrix). */
  threshold?: Color | number;
  /** Bloom: opacity of the added light, 0..255 (default 255). */
  alpha?: number;
  repeat?: number;
  radius?: number;
  falloff?: number;
  density?: number;
  factor?: number;
  /** Active `animate(filter, ...)` tracks for this filter. */
  an?: AnimTrack[];
}

/** An appearance: icon/state plus overlays (o) and underlays (u). See server/src/appearance.rs. */
export interface App {
  density?: boolean | number;
  i?: string; // icon
  s?: string; // icon_state
  d?: number; // Explicit direction. Omitted children inherit, roots default to SOUTH.
  l?: number; // layer (negative = float: same as what it is drawn on)
  p?: number; // plane
  x?: number; // pixel_x
  y?: number; // pixel_y
  step?: [number, number]; // physical step_x/y already included in x/y
  w?: number; // pixel_w
  z?: number; // pixel_z
  a?: number; // alpha
  c?: Color; // color or color matrix
  f?: number; // appearance_flags
  b?: number; // blend_mode
  rs?: string; // render_source
  rt?: string; // render_target
  tr?: Transform; // affine transform
  filters?: AppearanceFilter[];
  m?: number; // mouse_opacity when not 1 (0 = click-through, 2 = whole tile)
  mt?: string; // maptext (HTML)
  an?: AnimTrack[];
  as?: AnimSlice;
  particles?: ParticleSpec;
  surface?: true; // world object eligible for a previously visible surface snapshot
  oid?: number; // visual-contents object that owns this particle stream
  vi?: number; // click ID for visual contents (0 is click-through)
  ti?: number; // turf tracking ID for visual contents (independent of VIS_INHERIT_ID click target)
  va?: [number, number]; // physical tile+step anchor for turf-projected visual contents (excludes pixel_x/y/w/z)
  gs?: number; // glide_size for movable visual contents inside turfs (-1 = NO_STEPS, 0 = auto)
  dp?: number; // 1 when atom.mouse_drag_pointer is active
  mw?: number; mh?: number; mx?: number; my?: number; // maptext box, when not 32x32 at 0,0
  o?: App[];
  u?: App[];
}

/** Glide is pixels per tick, 0 for automatic speed, or -1 for NO_STEPS.
 * client.images rows include their loc's ID, visual offset (independent of the
 * image's animation), mouse opacity, and effective plane. Older senders omit
 * the latter fields. */
export type Atom = [id: number, x: number, y: number, rank: number, name: string, app: App, glide?: number, loc?: number, anchorX?: number, anchorY?: number, locMouse?: number, locPlane?: number];

/** Compact pose update for an unchanged world appearance: [id, x, y, step_x, step_y, dir, glide]. */
export type PoseDelta = [id: number, x: number, y: number, sx: number, sy: number, dir: number, glide: number];

/** A HUD object: [id, screen_loc, name, appearance]. */
export type ScreenObj = [id: number, loc: string, name: string, app: App];

/** Confirmed movement branch for this connection and this exact view, when subscribed. */
export interface ViewMoveTrace {
  seq: number;
  path: 'pixel-in-cell' | 'pixel-cross' | 'grid' | 'other';
  dx: number;
  dy: number;
}

export interface TransportSample {
  seq: number;
  generatedMs: number;
  enqueuedMs: number;
  writeStartMs: number;
  encodedMs: number;
  flushedMs: number;
}

interface TransportView {
  transportCapture?: number;
  ackSeq?: number;
  sightSolidOpaque?: string;
  lights?: VisibleLight[];
  eyeStepFrac?: [number, number];
  stepSize?: number;
  transportSeq?: number;
}

export type VisibleLight = [x: number, y: number, radius: number, bulb: number,
  r: number, g: number, b: number, direction: number, coneHalf: number];

export interface ViewMsg extends TransportView {
  t: 'view';
  /** The client's controlled mob, which may differ from its eye. */
  mobId?: number;
  eyeId?: number;
  eyeStep?: [number, number];
  /** Client camera pixel offset (`[client.pixel_x + client.pixel_w, client.pixel_y + client.pixel_z]`). */
  eyePixel?: [number, number];
  /** Active `animate(client, ...)` timelines on client camera pixel offsets. */
  clientAnim?: AnimTrack[];
  moveTrace?: ViewMoveTrace;
  /** Eye glide even when the eye has no public map sprite. */
  eyeGlide?: number;
  /** Visible ridden vehicle sharing the controlled eye’s world position. */
  eyeMount?: number;
  /** Terrain and lighting used only to draw the moving edge. */
  edgeGuard?: number[];
  /** Previously published edge tiles to drop after an occlusion change. */
  edgeForget?: [number, number][];
  /** Hex bits for geometrically occluded viewport cells, bottom row first. */
  sightShade?: string;
  /** Hex bits for sight-blocking opaque cells (walls/closed airlocks), bottom row first. */
  sightOpaque?: string;
  /** Hex bits for solid turf-only sight-blocking opaque cells (walls only), bottom row first. */
  sightTurfOpaque?: string;
  /** Optional bottom-up open-space mask for positional audio. */
  vacuum?: string;
  /** BYOND mob.sight flags active on the viewer (SEE_MOBS=4, SEE_OBJS=8, SEE_TURFS=16, SEE_THRU=512). */
  sightFlags?: number;
  cz?: number;
  /** Start of the server tick that produced the animation samples. */
  wt?: number;
  ac?: 1;
  cx: number;
  cy: number;
  rx: number;
  ry: number;
  /** world.tick_lag in deciseconds (glide_size is pixels per tick). */
  tl?: number;
  /** BYOND world.map_format (0 = TOPDOWN_MAP, 1 = ISOMETRIC_MAP, 2 = SIDE_MAP). */
  mf?: number;
  atoms: Atom[];
  screen: ScreenObj[];
  pipeline?: boolean;
}

export interface ViewDelta extends TransportView {
  t: 'view_delta';
  mobId?: number;
  eyeId?: number;
  eyeStep?: [number, number];
  eyePixel?: [number, number];
  clientAnim?: AnimTrack[];
  moveTrace?: ViewMoveTrace;
  /** Eye glide even when the eye has no public map sprite. */
  eyeGlide?: number;
  /** Visible ridden vehicle sharing the controlled eye’s world position. */
  eyeMount?: number;
  edgeGuard?: number[];
  edgeForget?: [number, number][];
  /** Hex bits for geometrically occluded viewport cells, bottom row first. */
  sightShade?: string;
  /** Hex bits for sight-blocking opaque cells (walls/closed airlocks), bottom row first. */
  sightOpaque?: string;
  /** Hex bits for solid turf-only sight-blocking opaque cells (walls only), bottom row first. */
  sightTurfOpaque?: string;
  /** Optional bottom-up open-space mask for positional audio. */
  vacuum?: string;
  /** BYOND mob.sight flags active on the viewer (SEE_MOBS=4, SEE_OBJS=8, SEE_TURFS=16, SEE_THRU=512). */
  sightFlags?: number;
  cz?: number;
  /** Start of the server tick that produced the animation samples. */
  wt?: number;
  ac?: 1;
  cx: number; cy: number; rx: number; ry: number; tl?: number; mf?: number; pipeline?: boolean;
  atom_runs?: (number | [number, number])[] | null;
  screen_runs?: (number | [number, number])[] | null;
  atoms: Atom[]; atom_order: number[];
  poses?: PoseDelta[];
  screen: ScreenObj[]; screen_order: number[];
}

export interface ServerStatsMsg {
  t: 'stats';
  ticks: number;
  wt: number;
  tick_ms: number;
  avg_tick_ms: number;
  budget_ms: number;
  objs: number;
  tasks: number;
  spawns: number;
  appearances: number;
  icons: number;
  clients: number;
  vm: {
    enabled: boolean;
    compiled: number;
    fallback: number;
    calls: number;
    field_ic_hits: number;
    field_ic_misses: number;
    call_ic_hits: number;
    call_ic_misses: number;
  };
}

export interface InspectReplyMsg {
  t: 'inspect_reply';
  id: number;
  error?: string;
  type?: string;
  kind?: string;
  name?: string;
  coords?: [number, number, number] | null;
  loc?: number | null;
  contents?: number;
  overlays?: number;
  underlays?: number;
  icon?: string;
  state?: string;
  dir?: number;
  layer?: number;
  plane?: number;
  alpha?: number;
  refcount?: number | null;
  appearance?: App | null;
  vars?: [string, string][];
}

export interface ContextItem {
  id: number; name: string; icon: string | null; state: string | null;
  verbs: { holder: number; proc: string; name: string; cat: string }[];
}

export interface RebootMsg {
  t: 'reboot';
  warm?: boolean;
  previous_boot?: number;
  retry_after_ms?: number;
  jitter_ms?: number;
}

export type ServerMsg =
  | { t: 'movement_transport'; capture: number; samples: TransportSample[] }
  | { t: 'popup_mode'; enabled: boolean }
  | { t: 'context_menu'; request: number; x: number; y: number; items: ContextItem[] }
  | ViewMsg
  | ViewDelta
  | { t: 'token'; key: string; token: string }
  | { t: 'bridge_login' }
  | { t: 'bridge_entered' }
  | { t: 'skin'; skin: Skin }
  | { t: 'cache_scope' | 'world_cache_scope'; id: string }
  | { t: 'font_resource'; file: string; name: string }
  | { t: 'denied'; reason: string; message?: string }
  | { t: 'reload_assets'; paths: string[]; rev: number }
  | { t: 'reload_skin'; rev: number }
  | { t: 'reload_client'; rev: number; resume?: string }
  | RebootMsg
  | { t: 'replaced' }
  | { t: 'msg'; text: string }
  | { t: 'verbs'; list: string[] }
  | { t: 'browse'; options: string; html: string }
  | { t: 'output'; control: string; text: string; single?: boolean }
  | { t: 'winset'; control: string; params: string }
  | ({ t: 'sound' } & SoundCue)
  | { t: 'preload'; file: string; keep_time?: number }
  | { t: 'winget'; id: number; controls: string[]; props: string[] }
  | { t: 'measure'; id: number; text: string; style: string; width: number }
  | { t: 'locale'; locale: 'zh-Hans' | 'en' }
  | { t: 'pong'; id: number; ts: number }
  | { t: 'map_cursor'; cursor: MapCursorSpec | string | null }
  | { t: 'clock'; wt: number; tl: number }
  | { t: 'map_format'; format: number }
  | { t: 'flick'; id: number; kind: 'state' | 'icon'; value: string; icon?: string | null }
  | { t: 'statpanels'; active: string | null; panels: { name: string; lines: [string, string, number?][] }[] }
  | { t: 'link'; url: string }
  | { t: 'soundquery'; id: number }
  | { t: 'render_icon'; id: number; app: App }
  | { t: 'ftp' | 'run'; url: string; name: string }
  | { t: 'winclone'; src: string; id: string }
  | {
      t: 'byond_ad';
      type?: 'byond_ad';
      action: 'show' | 'progress' | 'hide';
      url?: string;
      duration_secs?: number;
      remaining_secs?: number;
      skip_mode?: boolean;
      timeout_secs?: number;
      resources_done?: boolean;
      loaded?: number;
      total?: number;
      reason?: string;
      member_checked?: boolean;
      is_member?: boolean;
    }
  | ServerStatsMsg
  | InspectReplyMsg
    | {
      t: 'prompt';
      id: number;
      kind: string;
      message: string;
      title: string;
      choices: string[];
      labels?: string[];
      cancelable?: boolean;
      default: string | null;
      upload_token?: string;
      max_bytes?: number;
    };

// ── DMRB v1 Binary View Protocol Decoder ─────────────────────────────────────
// Wire specification: `crates/dmrun-protocol/src/binary_view.rs` (38-byte LE header).

const DMRB_VERSION = 1;
const DMRB_HEADER_LEN = 38;

const DMRB_FLAG_FULL = 1 << 0;
const DMRB_FLAG_DELTA = 1 << 1;
const DMRB_FLAG_HAS_POSES = 1 << 2;
const DMRB_FLAG_HAS_ORDER_RUNS = 1 << 3;
const DMRB_FLAG_COMPRESSED_DEFLATE = 1 << 4;
const DMRB_FLAG_PIPELINE = 1 << 5;
const DMRB_FLAG_HAS_EXTRAS = 1 << 6;
const DMRB_FLAG_HAS_SCREEN = 1 << 7;

const DMRB_APP_SLOTS = 1024;
const DMRB_LAYER_SLOTS = 2048;

const DMRB_MAX_BODY_BYTES = 16 << 20;
const DMRB_MAX_STRINGS = 131_072;
const DMRB_MAX_DEFS = 8192;
const DMRB_MAX_ROWS = 262_144;
const DMRB_MAX_LAYERS_PER_APP = 2048;
const DMRB_MAX_APP_DEPTH = 16;

// Core 12-slot appearance presence bits (`u16`).
const APP_ICON = 1 << 0;
const APP_STATE = 1 << 1;
const APP_DIR = 1 << 2;
const APP_LAYER = 1 << 3;
const APP_PLANE = 1 << 4;
const APP_PIXEL_X_INT = 1 << 5;
const APP_PIXEL_Y_INT = 1 << 6;
const APP_ALPHA_U8 = 1 << 7;
const APP_COLOR = 1 << 8;
const APP_FLAGS = 1 << 9;
const APP_BLEND = 1 << 10;
const APP_LAYERS = 1 << 11;
const APP_HAS_EXT = 1 << 12;

// Extended appearance presence bits (`u16`).
const EXT_STEP = 1 << 0;
const EXT_PIXEL_X_F32 = 1 << 1;
const EXT_PIXEL_Y_F32 = 1 << 2;
const EXT_PIXEL_W = 1 << 3;
const EXT_PIXEL_Z = 1 << 4;
const EXT_ALPHA_F32 = 1 << 5;
const EXT_RENDER_SOURCE = 1 << 6;
const EXT_RENDER_TARGET = 1 << 7;
const EXT_TRANSFORM = 1 << 8;
const EXT_MOUSE_OPACITY = 1 << 9;
const EXT_MAPTEXT = 1 << 10;
const EXT_MAPTEXT_BOX = 1 << 11;
const EXT_SURFACE = 1 << 12;
const EXT_OID = 1 << 13;
const EXT_VI = 1 << 14;
const EXT_COMPLEX = 1 << 15;

// Complex tail sub-mask (`u8`).
const COMPLEX_FILTERS = 1 << 0;
const COMPLEX_ANIM_TRACKS = 1 << 1;
const COMPLEX_ANIM_SLICE = 1 << 2;
const COMPLEX_PARTICLES = 1 << 3;
const COMPLEX_EXTRA = 1 << 4;

// Atom row bitmask (`u8`).
const ATOM_RANK_MASK = 0x03;
const ATOM_HAS_NAME = 1 << 2;
const ATOM_APP_MODE_SHIFT = 3;
const ATOM_APP_MODE_MASK = 0x03 << ATOM_APP_MODE_SHIFT;
const ATOM_HAS_GLIDE = 1 << 5;
const ATOM_IS_IMAGE = 1 << 6;
const ATOM_COORD_WIDE = 1 << 7;

// Screen row bitmask (`u8`).
const SCREEN_HAS_LOC = 1 << 0;
const SCREEN_HAS_NAME = 1 << 1;
const SCREEN_APP_MODE_SHIFT = 2;
const SCREEN_APP_MODE_MASK = 0x03 << SCREEN_APP_MODE_SHIFT;

// Pose delta bitmask (`u8`).
const POSE_DIR_MASK = 0x0f;
const POSE_HAS_STEP = 1 << 4;
const POSE_HAS_GLIDE = 1 << 5;
const POSE_COORD_WIDE = 1 << 6;
const POSE_DIR_WIDE = 1 << 7;

// Extras bitmask (`u16`).
const EXTRA_MOB_ID = 1 << 0;
const EXTRA_EYE_ID = 1 << 1;
const EXTRA_EYE_MOUNT = 1 << 2;
const EXTRA_EYE_STEP = 1 << 3;
const EXTRA_EYE_GLIDE = 1 << 4;
const EXTRA_SIGHT_FLAGS = 1 << 5;
const EXTRA_SIGHT_SHADE = 1 << 6;
const EXTRA_SIGHT_OPAQUE = 1 << 7;
const EXTRA_EDGE_GUARD = 1 << 8;
const EXTRA_EDGE_FORGET = 1 << 9;
const EXTRA_MOVE_TRACE = 1 << 10;
const EXTRA_CZ_PRESENT = 1 << 11;
const EXTRA_AC_PRESENT = 1 << 12;
const EXTRA_EYE_PIXEL = 1 << 13;
const EXTRA_CLIENT_ANIM = 1 << 14;
const EXTRA_SIGHT_TURF_OPAQUE = 1 << 15;
const DMRB_MAX_CLIENT_ANIM_BYTES = 65536;

const HEX_DIGITS = '0123456789abcdef';
const MOVE_TRACE_PATHS: readonly ViewMoveTrace['path'][] = ['pixel-in-cell', 'pixel-cross', 'grid', 'other'];

/** Returns `true` when `bytes` begins with the 4-byte `DMRB` binary view magic.
 * Unambiguous even alongside raw-DEFLATE length-prefixed WebSocket frames because
 * `0x444D5242` (~1.14 GiB) exceeds the 64 MiB frame cap. */
export function isDmrbFrame(bytes: Uint8Array): boolean {
  return bytes.byteLength >= 4
    && bytes[0] === 0x44
    && bytes[1] === 0x4d
    && bytes[2] === 0x52
    && bytes[3] === 0x42;
}

/** Returns `true` when a `DMRB` v1 packet carries an independently raw-DEFLATE-compressed body. */
export function dmrbNeedsInflate(bytes: Uint8Array): boolean {
  return bytes.byteLength >= DMRB_HEADER_LEN
    && isDmrbFrame(bytes)
    && (bytes[5] & DMRB_FLAG_COMPRESSED_DEFLATE) !== 0;
}

interface DmrbHeader {
  seq: number;
  flags: number;
  isDelta: boolean;
  pipeline: boolean;
  eyeX: number;
  eyeY: number;
  eyeZ: number;
  rx: number;
  ry: number;
  wt: number | undefined;
  tl: number | undefined;
}

function parseDmrbHeader(bytes: Uint8Array): DmrbHeader {
  if (bytes.byteLength < DMRB_HEADER_LEN) {
    throw new Error(`DMRB packet too short (${bytes.byteLength} < ${DMRB_HEADER_LEN})`);
  }
  if (!isDmrbFrame(bytes)) throw new Error('Invalid DMRB magic');
  const version = bytes[4];
  if (version !== DMRB_VERSION) {
    throw new Error(`Unsupported DMRB version ${version} (expected ${DMRB_VERSION})`);
  }
  const flags = bytes[5];
  const isFull = (flags & DMRB_FLAG_FULL) !== 0;
  const isDelta = (flags & DMRB_FLAG_DELTA) !== 0;
  if (isFull === isDelta) {
    throw new Error(`DMRB flags must set exactly one of FULL or DELTA (got 0x${flags.toString(16)})`);
  }
  const dv = new DataView(bytes.buffer, bytes.byteOffset, DMRB_HEADER_LEN);
  const seq = dv.getUint32(6, true);
  const eyeX = dv.getInt32(10, true);
  const eyeY = dv.getInt32(14, true);
  const eyeZ = dv.getInt32(18, true);
  const viewW = dv.getUint16(22, true);
  const viewH = dv.getUint16(24, true);
  const iconW = dv.getUint16(26, true);
  const iconH = dv.getUint16(28, true);
  if (viewW === 0 || viewH === 0 || iconW === 0 || iconH === 0) {
    throw new Error('DMRB view/icon dimensions must be positive');
  }
  const wtRaw = dv.getFloat32(30, true);
  const tlRaw = dv.getFloat32(34, true);
  return {
    seq,
    flags,
    isDelta,
    pipeline: (flags & DMRB_FLAG_PIPELINE) !== 0,
    eyeX,
    eyeY,
    eyeZ,
    rx: (viewW - 1) >>> 1,
    ry: (viewH - 1) >>> 1,
    wt: Number.isFinite(wtRaw) ? wtRaw : undefined,
    tl: Number.isFinite(tlRaw) && tlRaw > 0 ? tlRaw : undefined,
  };
}

class DmrbCursor {
  pos = 0;
  readonly len: number;
  readonly dv: DataView;

  constructor(readonly bytes: Uint8Array) {
    this.len = bytes.byteLength;
    this.dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  }

  readU8(): number {
    if (this.pos >= this.len) throw new Error('Unexpected EOF reading DMRB u8');
    return this.bytes[this.pos++];
  }

  readI8(): number {
    return (this.readU8() << 24) >> 24;
  }

  readU16(): number {
    if (this.pos + 2 > this.len) throw new Error('Unexpected EOF reading DMRB u16');
    const v = this.dv.getUint16(this.pos, true);
    this.pos += 2;
    return v;
  }

  readI16(): number {
    if (this.pos + 2 > this.len) throw new Error('Unexpected EOF reading DMRB i16');
    const v = this.dv.getInt16(this.pos, true);
    this.pos += 2;
    return v;
  }

  readF32(): number {
    if (this.pos + 4 > this.len) throw new Error('Unexpected EOF reading DMRB f32');
    const v = this.dv.getFloat32(this.pos, true);
    this.pos += 4;
    return v;
  }

  readVarU32(): number {
    let result = 0;
    let shift = 0;
    for (let i = 0; i < 5; i++) {
      if (this.pos >= this.len) throw new Error('Unexpected EOF reading DMRB varint u32');
      const b = this.bytes[this.pos++];
      if (shift === 28 && (b & 0xf0) !== 0) throw new Error('DMRB varint u32 overflow');
      result = (result | ((b & 0x7f) << shift)) >>> 0;
      if ((b & 0x80) === 0) return result;
      shift += 7;
    }
    throw new Error('Unterminated DMRB varint u32');
  }

  readVarI32(): number {
    const v = this.readVarU32();
    return ((v >>> 1) ^ -(v & 1)) | 0;
  }

  readSlice(len: number): Uint8Array {
    if (len < 0 || this.pos + len > this.len) {
      throw new Error(`Unexpected EOF reading ${len} DMRB bytes`);
    }
    const slice = this.bytes.subarray(this.pos, this.pos + len);
    this.pos += len;
    return slice;
  }
}

function bitmaskToHex(nibbles: number, data: Uint8Array): string {
  let out = '';
  for (let i = 0; i < nibbles; i++) {
    const byte = data[i >>> 1] ?? 0;
    const nib = (i & 1) === 0 ? (byte & 0x0f) : (byte >>> 4);
    out += HEX_DIGITS[nib];
  }
  return out;
}

function hexByte(v: number): string {
  return HEX_DIGITS[v >>> 4] + HEX_DIGITS[v & 0x0f];
}

/** Stateful per-connection decoder for `DMRB` v1 binary view packets (`?view=bin`).
 * Produces fully resolved `ViewMsg` / `ViewDelta` structures identical to JSON views
 * (without `ac: 1`, since appearance slots, layer slots, and RLE orders are resolved here). */
export class DmrbDecoder {
  private readonly appSlots: (App | undefined)[] = new Array(DMRB_APP_SLOTS);
  private readonly layerSlots: (App | undefined)[] = new Array(DMRB_LAYER_SLOTS);
  private atomOrder: number[] = [];
  private screenOrder: number[] = [];
  private readonly utf8 = new TextDecoder('utf-8', { fatal: true });

  reset(): void {
    this.appSlots.fill(undefined);
    this.layerSlots.fill(undefined);
    this.atomOrder = [];
    this.screenOrder = [];
  }

  /** Synchronously decode an uncompressed `DMRB` v1 frame (used inside persistent
   * `?compress=deflate` WebSocket streams or small raw binary frames). */
  decode(bytes: Uint8Array, inflate?: (data: Uint8Array, size: number) => Uint8Array): ViewMsg | ViewDelta {
    const header = parseDmrbHeader(bytes);
    if ((header.flags & DMRB_FLAG_COMPRESSED_DEFLATE) !== 0) {
      if (!inflate) throw new Error('DMRB frame has FLAG_COMPRESSED_DEFLATE; use decodeAsync');
      if (bytes.length < DMRB_HEADER_LEN + 4) throw new Error('Truncated compressed DMRB header');
      const size = new DataView(bytes.buffer, bytes.byteOffset + DMRB_HEADER_LEN, 4).getUint32(0, true);
      if (size > DMRB_MAX_BODY_BYTES) throw new Error('Oversized DMRB body');
      const body = inflate(bytes.subarray(DMRB_HEADER_LEN + 4), size);
      if (body.length !== size) throw new Error('DMRB inflated length mismatch');
      return this.decodeBody(header, body);
    }
    const body = bytes.subarray(DMRB_HEADER_LEN);
    if (body.byteLength > DMRB_MAX_BODY_BYTES) {
      throw new Error(`DMRB body length ${body.byteLength} exceeds limit`);
    }
    return this.decodeBody(header, body);
  }

  /** Decode any `DMRB` v1 frame, decompressing standalone `FLAG_COMPRESSED_DEFLATE`
   * bodies via `inflate` when present. */
  async decodeAsync(
    bytes: Uint8Array,
    inflate: (compressed: Uint8Array, expectedLen: number) => Promise<Uint8Array>,
  ): Promise<ViewMsg | ViewDelta> {
    const header = parseDmrbHeader(bytes);
    if ((header.flags & DMRB_FLAG_COMPRESSED_DEFLATE) === 0) {
      const body = bytes.subarray(DMRB_HEADER_LEN);
      if (body.byteLength > DMRB_MAX_BODY_BYTES) {
        throw new Error(`DMRB body length ${body.byteLength} exceeds limit`);
      }
      return this.decodeBody(header, body);
    }
    if (bytes.byteLength < DMRB_HEADER_LEN + 4) {
      throw new Error('Truncated compressed DMRB header');
    }
    const dv = new DataView(bytes.buffer, bytes.byteOffset + DMRB_HEADER_LEN, 4);
    const expectedLen = dv.getUint32(0, true);
    if (expectedLen > DMRB_MAX_BODY_BYTES) {
      throw new Error(`DMRB inflated body length ${expectedLen} exceeds limit`);
    }
    const body = await inflate(bytes.subarray(DMRB_HEADER_LEN + 4), expectedLen);
    if (body.byteLength !== expectedLen) {
      throw new Error(`DMRB inflated length mismatch: expected ${expectedLen}, got ${body.byteLength}`);
    }
    return this.decodeBody(header, body);
  }

  private decodeBody(header: DmrbHeader, body: Uint8Array): ViewMsg | ViewDelta {
    if (!header.isDelta) {
      this.appSlots.fill(undefined);
      this.layerSlots.fill(undefined);
    }

    const cur = new DmrbCursor(body);

    // Section 1: Frame-local deduplicated UTF-8 string pool.
    const poolCount = cur.readVarU32();
    if (poolCount > DMRB_MAX_STRINGS) {
      throw new Error(`DMRB string pool count ${poolCount} exceeds limit`);
    }
    const pool: string[] = new Array(poolCount);
    for (let i = 0; i < poolCount; i++) {
      const slen = cur.readVarU32();
      pool[i] = this.utf8.decode(cur.readSlice(slen));
    }

    // Section 2: Layer table definitions.
    const layerDefCount = cur.readVarU32();
    if (layerDefCount > DMRB_MAX_DEFS) {
      throw new Error(`DMRB layer_def_count ${layerDefCount} exceeds limit`);
    }
    for (let i = 0; i < layerDefCount; i++) {
      const slot = cur.readU16();
      if (slot >= DMRB_LAYER_SLOTS) throw new Error(`DMRB layer def slot ${slot} out of range`);
      this.layerSlots[slot] = this.readApp(cur, pool, 0);
    }

    // Section 3: Appearance table definitions.
    const appDefCount = cur.readVarU32();
    if (appDefCount > DMRB_MAX_DEFS) {
      throw new Error(`DMRB app_def_count ${appDefCount} exceeds limit`);
    }
    for (let i = 0; i < appDefCount; i++) {
      const slot = cur.readU16();
      if (slot >= DMRB_APP_SLOTS) throw new Error(`DMRB app def slot ${slot} out of range`);
      this.appSlots[slot] = this.readApp(cur, pool, 0);
    }

    // Section 4: Sparse bitmask-packed atom rows.
    const atomCount = cur.readVarU32();
    if (atomCount > DMRB_MAX_ROWS) {
      throw new Error(`DMRB atom_count ${atomCount} exceeds limit`);
    }
    const atoms: Atom[] = new Array(atomCount);
    for (let i = 0; i < atomCount; i++) {
      const mask = cur.readU8();
      const rank = mask & ATOM_RANK_MASK;
      const id = cur.readVarU32();
      let x: number;
      let y: number;
      if ((mask & ATOM_COORD_WIDE) === 0) {
        x = (header.eyeX + cur.readI8()) | 0;
        y = (header.eyeY + cur.readI8()) | 0;
      } else {
        x = cur.readVarI32();
        y = cur.readVarI32();
      }
      const name = (mask & ATOM_HAS_NAME) !== 0 ? this.resolveStr(pool, cur.readVarU32()) : '';
      const app = this.readAppRef(cur, pool, (mask & ATOM_APP_MODE_MASK) >>> ATOM_APP_MODE_SHIFT);
      const glide = (mask & ATOM_HAS_GLIDE) !== 0 ? cur.readF32() : undefined;
      if ((mask & ATOM_IS_IMAGE) !== 0) {
        const loc = cur.readVarU32();
        const anchorX = cur.readF32();
        const anchorY = cur.readF32();
        const mp = cur.readU8();
        const locMouse = mp & 0x7f;
        if ((mp & 0x80) !== 0) {
          const locPlane = cur.readF32();
          atoms[i] = [id, x, y, rank, name, app, glide ?? 0, loc, anchorX, anchorY, locMouse, locPlane];
        } else {
          atoms[i] = [id, x, y, rank, name, app, glide ?? 0, loc, anchorX, anchorY, locMouse];
        }
      } else if (glide !== undefined) {
        atoms[i] = [id, x, y, rank, name, app, glide];
      } else {
        atoms[i] = [id, x, y, rank, name, app];
      }
    }

    // Section 5: Compact pose deltas (iff FLAG_HAS_POSES).
    let poses: PoseDelta[] | undefined;
    if ((header.flags & DMRB_FLAG_HAS_POSES) !== 0) {
      const poseCount = cur.readVarU32();
      if (poseCount > DMRB_MAX_ROWS) {
        throw new Error(`DMRB pose_count ${poseCount} exceeds limit`);
      }
      poses = new Array(poseCount);
      for (let i = 0; i < poseCount; i++) {
        const pf = cur.readU8();
        const id = cur.readVarU32();
        let x: number;
        let y: number;
        if ((pf & POSE_COORD_WIDE) === 0) {
          x = (header.eyeX + cur.readI8()) | 0;
          y = (header.eyeY + cur.readI8()) | 0;
        } else {
          x = cur.readVarI32();
          y = cur.readVarI32();
        }
        const sx = (pf & POSE_HAS_STEP) !== 0 ? cur.readI16() : 0;
        const sy = (pf & POSE_HAS_STEP) !== 0 ? cur.readI16() : 0;
        const glide = (pf & POSE_HAS_GLIDE) !== 0 ? cur.readF32() : 0;
        const dir = (pf & POSE_DIR_WIDE) !== 0 ? cur.readVarI32() : (pf & POSE_DIR_MASK);
        poses[i] = [id, x, y, sx, sy, dir, glide];
      }
    }

    // Section 6: Atom order (iff DELTA).
    const useRuns = (header.flags & DMRB_FLAG_HAS_ORDER_RUNS) !== 0;
    if (header.isDelta) {
      this.atomOrder = this.readOrder(cur, this.atomOrder, useRuns);
    } else {
      this.atomOrder = atoms.map(row => row[0]);
    }

    // Section 7: Screen HUD rows & order (iff FLAG_HAS_SCREEN).
    let screen: ScreenObj[] = [];
    if ((header.flags & DMRB_FLAG_HAS_SCREEN) !== 0) {
      const screenCount = cur.readVarU32();
      if (screenCount > DMRB_MAX_ROWS) {
        throw new Error(`DMRB screen_count ${screenCount} exceeds limit`);
      }
      screen = new Array(screenCount);
      for (let i = 0; i < screenCount; i++) {
        const sm = cur.readU8();
        const id = cur.readVarU32();
        const loc = (sm & SCREEN_HAS_LOC) !== 0 ? this.resolveStr(pool, cur.readVarU32()) : '';
        const name = (sm & SCREEN_HAS_NAME) !== 0 ? this.resolveStr(pool, cur.readVarU32()) : '';
        const app = this.readAppRef(cur, pool, (sm & SCREEN_APP_MODE_MASK) >>> SCREEN_APP_MODE_SHIFT);
        screen[i] = [id, loc, name, app];
      }
      if (header.isDelta) {
        this.screenOrder = this.readOrder(cur, this.screenOrder, useRuns);
      } else {
        this.screenOrder = screen.map(row => row[0]);
      }
    } else if (!header.isDelta) {
      this.screenOrder = [];
    }

    // Section 8: Extras (iff FLAG_HAS_EXTRAS).
    const msg: ViewMsg | ViewDelta = header.isDelta
      ? {
          t: 'view_delta',
          cx: header.eyeX,
          cy: header.eyeY,
          rx: header.rx,
          ry: header.ry,
          pipeline: header.pipeline,
          atoms,
          atom_order: this.atomOrder,
          screen,
          screen_order: this.screenOrder,
          ...(header.wt !== undefined && { wt: header.wt }),
          ...(header.tl !== undefined && { tl: header.tl }),
          ...(poses && poses.length > 0 && { poses }),
        }
      : {
          t: 'view',
          cx: header.eyeX,
          cy: header.eyeY,
          rx: header.rx,
          ry: header.ry,
          pipeline: header.pipeline,
          atoms,
          screen,
          ...(header.wt !== undefined && { wt: header.wt }),
          ...(header.tl !== undefined && { tl: header.tl }),
        };

    if ((header.flags & DMRB_FLAG_HAS_EXTRAS) !== 0) {
      const em = cur.readU16();
      if ((em & EXTRA_MOB_ID) !== 0) msg.mobId = cur.readVarU32();
      if ((em & EXTRA_EYE_ID) !== 0) msg.eyeId = cur.readVarU32();
      if ((em & EXTRA_EYE_MOUNT) !== 0) msg.eyeMount = cur.readVarU32();
      if ((em & EXTRA_EYE_STEP) !== 0) msg.eyeStep = [cur.readVarI32(), cur.readVarI32()];
      if ((em & EXTRA_EYE_GLIDE) !== 0) msg.eyeGlide = cur.readF32();
      if ((em & EXTRA_SIGHT_FLAGS) !== 0) msg.sightFlags = cur.readVarI32();
      if ((em & EXTRA_SIGHT_SHADE) !== 0) {
        const nibbles = cur.readVarU32();
        const blen = cur.readVarU32();
        if (blen > 8192) throw new Error(`DMRB sightShade length ${blen} exceeds limit`);
        msg.sightShade = bitmaskToHex(nibbles, cur.readSlice(blen));
      }
      if ((em & EXTRA_SIGHT_OPAQUE) !== 0) {
        const nibbles = cur.readVarU32();
        const blen = cur.readVarU32();
        if (blen > 8192) throw new Error(`DMRB sightOpaque length ${blen} exceeds limit`);
        msg.sightOpaque = bitmaskToHex(nibbles, cur.readSlice(blen));
      }
      if ((em & EXTRA_EDGE_GUARD) !== 0) {
        const count = cur.readVarU32();
        if (count > DMRB_MAX_ROWS) throw new Error(`DMRB edgeGuard count ${count} exceeds limit`);
        const eg: number[] = new Array(count);
        for (let i = 0; i < count; i++) eg[i] = cur.readVarU32();
        msg.edgeGuard = eg;
      }
      if ((em & EXTRA_EDGE_FORGET) !== 0) {
        const count = cur.readVarU32();
        if (count > DMRB_MAX_ROWS) throw new Error(`DMRB edgeForget count ${count} exceeds limit`);
        const ef: [number, number][] = new Array(count);
        for (let i = 0; i < count; i++) ef[i] = [cur.readVarI32(), cur.readVarI32()];
        msg.edgeForget = ef;
      }
      if ((em & EXTRA_MOVE_TRACE) !== 0) {
        const seq = cur.readVarU32();
        const tag = cur.readU8();
        let path: ViewMoveTrace['path'];
        if (tag <= 3) {
          path = MOVE_TRACE_PATHS[tag];
        } else if (tag === 4) {
          const plen = cur.readVarU32();
          if (plen > 256) throw new Error('DMRB moveTrace path too long');
          const raw = this.utf8.decode(cur.readSlice(plen));
          path = (raw === 'pixel-in-cell' || raw === 'pixel-cross' || raw === 'grid' || raw === 'other')
            ? raw
            : 'other';
        } else {
          throw new Error(`Unknown DMRB moveTrace path tag ${tag}`);
        }
        const dx = cur.readVarI32();
        const dy = cur.readVarI32();
        msg.moveTrace = { seq, path, dx, dy };
      }
      if ((em & EXTRA_CZ_PRESENT) !== 0) msg.cz = header.eyeZ;
      // EXTRA_AC_PRESENT is a metadata flag only; appearances/orders are already resolved.
      void EXTRA_AC_PRESENT;
      if ((em & EXTRA_EYE_PIXEL) !== 0) {
        const px = cur.readF32();
        const py = cur.readF32();
        if (!Number.isFinite(px) || !Number.isFinite(py)) {
          throw new Error('Non-finite eyePixel in DMRB extras');
        }
        if (px !== 0 || py !== 0) msg.eyePixel = [px, py];
      }
      if ((em & EXTRA_CLIENT_ANIM) !== 0) {
        const blen = cur.readVarU32();
        if (blen > DMRB_MAX_CLIENT_ANIM_BYTES) throw new Error(`DMRB clientAnim length ${blen} exceeds limit`);
        if (blen > 0) {
          const parsed = JSON.parse(this.utf8.decode(cur.readSlice(blen))) as AnimTrack[];
          if (Array.isArray(parsed) && parsed.length > 0) msg.clientAnim = parsed;
        }
      }
      if ((em & EXTRA_SIGHT_TURF_OPAQUE) !== 0) {
        const nibbles = cur.readVarU32();
        const blen = cur.readVarU32();
        if (blen > 8192) throw new Error(`DMRB sightTurfOpaque length ${blen} exceeds limit`);
        msg.sightTurfOpaque = bitmaskToHex(nibbles, cur.readSlice(blen));
      }
    }

    if (cur.pos < body.length && body[cur.pos] === 0xe2) {
      cur.readU8();
      const mask = cur.readU16();
      if (mask & ~15) throw new Error('Unsupported DMRB EXT2 mask');
      if (mask & 1) msg.ackSeq = cur.readVarU32();
      if (mask & 2) {
        const nibbles = cur.readVarU32(), bytes = cur.readVarU32();
        if (bytes > 8192 || bytes !== Math.ceil(nibbles / 2)) throw new Error('Invalid DMRB solid grid');
        msg.sightSolidOpaque = bitmaskToHex(nibbles, cur.readSlice(bytes));
      }
      if (mask & 4) {
        const count = cur.readVarU32();
        if (count > 64) throw new Error('Too many DMRB lights');
        msg.lights = [];
        for (let i = 0; i < count; i++) {
          const x = cur.readF32(), y = cur.readF32(), radius = cur.readF32(), bulb = cur.readF32();
          if (![x,y,radius,bulb].every(Number.isFinite)) throw new Error('Invalid DMRB light');
          const r = cur.readU8(), g = cur.readU8(), b = cur.readU8();
          cur.readU8(); // reserved
          msg.lights.push([x,y,radius,bulb,r,g,b,cur.readI16(),cur.readU16()]);
        }
      }
      if (mask & 8) msg.eyeStepFrac = [cur.readVarI32() / 16, cur.readVarI32() / 16];
    }

    if (cur.pos !== body.byteLength) {
      throw new Error(`Trailing ${body.byteLength - cur.pos} unread bytes in DMRB packet`);
    }

    return msg;
  }

  private resolveStr(pool: string[], idx: number): string {
    if (idx === 0) return '';
    if (idx > pool.length) {
      throw new Error(`DMRB string pool index ${idx} out of bounds (len ${pool.length})`);
    }
    return pool[idx - 1];
  }

  private readAppRef(cur: DmrbCursor, pool: string[], mode: number): App {
    if (mode === 0) {
      const slot = cur.readU16();
      if (slot >= DMRB_APP_SLOTS) throw new Error(`DMRB appearance slot ${slot} out of range`);
      const app = this.appSlots[slot];
      if (!app) throw new Error(`Unknown DMRB appearance slot ${slot}`);
      return app;
    }
    if (mode === 1) {
      const slot = cur.readU16();
      if (slot >= DMRB_APP_SLOTS) throw new Error(`DMRB appearance slot ${slot} out of range`);
      const app = this.readApp(cur, pool, 0);
      this.appSlots[slot] = app;
      return app;
    }
    if (mode === 2) {
      return this.readApp(cur, pool, 0);
    }
    throw new Error(`Invalid DMRB appearance ref mode ${mode}`);
  }

  private readLayerList(cur: DmrbCursor, pool: string[], depth: number): App[] {
    const len = cur.readVarU32();
    if (len > DMRB_MAX_LAYERS_PER_APP) {
      throw new Error(`DMRB layer list length ${len} exceeds limit`);
    }
    const items: App[] = new Array(len);
    for (let i = 0; i < len; i++) {
      const tag = cur.readU8();
      if (tag === 0) {
        const slot = cur.readU16();
        if (slot >= DMRB_LAYER_SLOTS) throw new Error(`DMRB layer slot ${slot} out of range`);
        const layer = this.layerSlots[slot];
        if (!layer) throw new Error(`Unknown DMRB layer slot ${slot}`);
        items[i] = layer;
      } else if (tag === 1) {
        const slot = cur.readU16();
        if (slot >= DMRB_LAYER_SLOTS) throw new Error(`DMRB layer slot ${slot} out of range`);
        const inner = this.readApp(cur, pool, depth);
        this.layerSlots[slot] = inner;
        items[i] = inner;
      } else if (tag === 2) {
        items[i] = this.readApp(cur, pool, depth);
      } else {
        throw new Error(`Unknown DMRB layer ref tag ${tag}`);
      }
    }
    return items;
  }

  private readApp(cur: DmrbCursor, pool: string[], depth: number): App {
    if (depth > DMRB_MAX_APP_DEPTH) {
      throw new Error(`DMRB appearance nesting depth exceeded ${DMRB_MAX_APP_DEPTH}`);
    }
    const core = cur.readU16();
    const app: App = {};

    if ((core & APP_ICON) !== 0) app.i = this.resolveStr(pool, cur.readVarU32());
    if ((core & APP_STATE) !== 0) app.s = this.resolveStr(pool, cur.readVarU32());
    if ((core & APP_DIR) !== 0) app.d = cur.readVarI32();
    if ((core & APP_LAYER) !== 0) app.l = cur.readF32();
    if ((core & APP_PLANE) !== 0) app.p = cur.readF32();
    if ((core & APP_PIXEL_X_INT) !== 0) app.x = cur.readVarI32();
    if ((core & APP_PIXEL_Y_INT) !== 0) app.y = cur.readVarI32();
    if ((core & APP_ALPHA_U8) !== 0) app.a = cur.readU8();
    if ((core & APP_COLOR) !== 0) {
      const tag = cur.readU8();
      if (tag === 0) {
        const rgb = cur.readSlice(3);
        app.c = '#' + hexByte(rgb[0]) + hexByte(rgb[1]) + hexByte(rgb[2]);
      } else if (tag === 1) {
        app.c = this.resolveStr(pool, cur.readVarU32());
      } else if (tag === 2) {
        const mlen = cur.readVarU32();
        if (mlen > 32) throw new Error(`DMRB color matrix length ${mlen} exceeds limit`);
        const m: number[] = new Array(mlen);
        for (let i = 0; i < mlen; i++) m[i] = cur.readF32();
        app.c = m;
      } else {
        throw new Error(`Unknown DMRB ColorSpec tag ${tag}`);
      }
    }
    if ((core & APP_FLAGS) !== 0) app.f = cur.readVarU32();
    if ((core & APP_BLEND) !== 0) app.b = cur.readVarU32();
    if ((core & APP_LAYERS) !== 0) {
      const sub = cur.readU8();
      const hasO = (sub & 1) !== 0;
      const hasU = (sub & 2) !== 0;
      const uBeforeO = (sub & 4) !== 0;
      if (uBeforeO) {
        if (hasU) app.u = this.readLayerList(cur, pool, depth + 1);
        if (hasO) app.o = this.readLayerList(cur, pool, depth + 1);
      } else {
        if (hasO) app.o = this.readLayerList(cur, pool, depth + 1);
        if (hasU) app.u = this.readLayerList(cur, pool, depth + 1);
      }
    }

    if ((core & APP_HAS_EXT) !== 0) {
      const ext = cur.readU16();
      if ((ext & EXT_STEP) !== 0) app.step = [cur.readVarI32(), cur.readVarI32()];
      if ((ext & EXT_PIXEL_X_F32) !== 0) app.x = cur.readF32();
      if ((ext & EXT_PIXEL_Y_F32) !== 0) app.y = cur.readF32();
      if ((ext & EXT_PIXEL_W) !== 0) app.w = cur.readF32();
      if ((ext & EXT_PIXEL_Z) !== 0) app.z = cur.readF32();
      if ((ext & EXT_ALPHA_F32) !== 0) app.a = cur.readF32();
      if ((ext & EXT_RENDER_SOURCE) !== 0) app.rs = this.resolveStr(pool, cur.readVarU32());
      if ((ext & EXT_RENDER_TARGET) !== 0) app.rt = this.resolveStr(pool, cur.readVarU32());
      if ((ext & EXT_TRANSFORM) !== 0) {
        app.tr = [
          cur.readF32(), cur.readF32(), cur.readF32(),
          cur.readF32(), cur.readF32(), cur.readF32(),
        ];
      }
      if ((ext & EXT_MOUSE_OPACITY) !== 0) app.m = cur.readF32();
      if ((ext & EXT_MAPTEXT) !== 0) app.mt = this.resolveStr(pool, cur.readVarU32());
      if ((ext & EXT_MAPTEXT_BOX) !== 0) {
        const bmask = cur.readU8();
        if ((bmask & 1) !== 0) app.mw = cur.readF32();
        if ((bmask & 2) !== 0) app.mh = cur.readF32();
        if ((bmask & 4) !== 0) app.mx = cur.readF32();
        if ((bmask & 8) !== 0) app.my = cur.readF32();
      }
      if ((ext & EXT_SURFACE) !== 0) app.surface = true;
      if ((ext & EXT_OID) !== 0) app.oid = cur.readVarU32();
      if ((ext & EXT_VI) !== 0) app.vi = cur.readVarU32();
      if ((ext & EXT_COMPLEX) !== 0) {
        const cm = cur.readU8();
        if ((cm & COMPLEX_FILTERS) !== 0) {
          app.filters = JSON.parse(this.resolveStr(pool, cur.readVarU32())) as AppearanceFilter[];
        }
        if ((cm & COMPLEX_ANIM_TRACKS) !== 0) {
          app.an = JSON.parse(this.resolveStr(pool, cur.readVarU32())) as AnimTrack[];
        }
        if ((cm & COMPLEX_ANIM_SLICE) !== 0) {
          app.as = JSON.parse(this.resolveStr(pool, cur.readVarU32())) as AnimSlice;
        }
        if ((cm & COMPLEX_PARTICLES) !== 0) {
          app.particles = JSON.parse(this.resolveStr(pool, cur.readVarU32())) as ParticleSpec;
        }
        if ((cm & COMPLEX_EXTRA) !== 0) {
          const extra = JSON.parse(this.resolveStr(pool, cur.readVarU32())) as Record<string, unknown>;
          if (extra && typeof extra === 'object' && !Array.isArray(extra)) {
            const target = app as Record<string, unknown>;
            for (const [k, v] of Object.entries(extra)) {
              if (k !== '__proto__' && k !== 'constructor' && k !== 'prototype') target[k] = v;
            }
          }
        }
      }
    }

    return app;
  }

  private readOrder(cur: DmrbCursor, previous: number[], useRuns: boolean): number[] {
    if (useRuns) {
      const mode = cur.readU8();
      if (mode === 0) return previous;
      if (mode === 1) {
        const count = cur.readVarU32();
        if (count > DMRB_MAX_ROWS) throw new Error(`DMRB order run op count ${count} exceeds limit`);
        const next: number[] = [];
        for (let i = 0; i < count; i++) {
          const raw = cur.readVarU32();
          if ((raw & 1) === 0) {
            const start = raw >>> 1;
            const len = cur.readVarU32();
            if (len === 0 || start + len > previous.length || next.length + len > DMRB_MAX_ROWS) {
              throw new Error(`Invalid DMRB order copy range (${start}, ${len}) for prev len ${previous.length}`);
            }
            for (let j = 0; j < len; j++) next.push(previous[start + j]);
          } else {
            if (next.length >= DMRB_MAX_ROWS) throw new Error('DMRB order length exceeds limit');
            next.push(raw >>> 1);
          }
        }
        return next;
      }
      if (mode === 2) {
        const count = cur.readVarU32();
        if (count > DMRB_MAX_ROWS) throw new Error(`DMRB order id count ${count} exceeds limit`);
        const ids: number[] = new Array(count);
        for (let i = 0; i < count; i++) ids[i] = cur.readVarU32();
        return ids;
      }
      throw new Error(`Unknown DMRB order_mode ${mode}`);
    }
    const count = cur.readVarU32();
    if (count > DMRB_MAX_ROWS) throw new Error(`DMRB order id count ${count} exceeds limit`);
    const ids: number[] = new Array(count);
    for (let i = 0; i < count; i++) ids[i] = cur.readVarU32();
    return ids;
  }
}
