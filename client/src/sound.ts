import { acousticSector, type AcousticPulse } from './acoustic-hud.js';
import { spatialAcoustics } from './acoustics.js';
export { acousticDepth } from './acoustics.js';
import type { ViewMsg } from './protocol.js';
// BYOND /sound playback with WebAudio: `player << sound(...)` arrives as a
// cue with the sound's vars. Channels follow BYOND: a cue on a channel
// replaces what plays there (or queues after it with `wait`); channel 0 takes
// any free channel; a cue without a file stops its channel, or every sound on
// channel 0. SOUND_UPDATE changes a playing sound instead of starting one.

import type { TrackerVoice } from './tracker.js';
import { decodeMidiToAudioBuffer, isMidiBytes, isMidiPath, MIDI_DEFAULT_SAMPLE_RATE, probeMidiDuration } from './midi.js';
import { resourceKey } from './server-path.js';

export interface SoundCue {
  file: string;
  category?: AcousticPulse['category'] | 'ui' | 'music';
  volume?: number;
  channel?: number;
  repeat?: number;
  wait?: number;
  /** 0: normal; -100..100: a rate multiplier (negative plays backwards, unsupported); otherwise Hz. */
  frequency?: number;
  /** -100 (left) .. 100 (right), for non-positional sounds. */
  pan?: number;
  status?: number;
  /** Position relative to the listener: x right, y up, z ahead. */
  x?: number;
  y?: number;
  z?: number;
  /** Distance within which the sound is at full volume. */
  falloff?: number;
  /** Start position in seconds. */
  offset?: number;
}

const SOUND_MUTE = 1, SOUND_PAUSED = 2, SOUND_UPDATE = 16;

/** BYOND's tracker music formats; browsers cannot decodeAudioData() these. */
const TRACKER_EXT = new Set(['mod', 'xm', 's3m', 'it', 'oxm']);
const AUDIO_EXT = new Set(['ogg', 'wav', 'mp3', 'flac', 'm4a', 'aac', 'opus', 'webm', 'mid', 'midi', ...TRACKER_EXT]);
const MAX_PREFETCHED_AUDIO = 16;

function fileExtension(file: string): string {
  const path = file.split(/[?#]/, 1)[0];
  const dot = path.lastIndexOf('.');
  return dot > Math.max(path.lastIndexOf('/'), path.lastIndexOf('\\')) ? path.slice(dot + 1).toLowerCase() : '';
}

function isTracker(file: string): boolean {
  return TRACKER_EXT.has(fileExtension(file));
}

export function isAudioFile(file: string): boolean {
  return AUDIO_EXT.has(fileExtension(file));
}

function createFetchTimeoutSignal(ms: number): { signal?: AbortSignal; clear: () => void } {
  if (typeof AbortSignal !== 'undefined' && typeof AbortSignal.timeout === 'function') {
    return { signal: AbortSignal.timeout(ms), clear: () => {} };
  }
  if (typeof AbortController === 'undefined') {
    return { signal: undefined, clear: () => {} };
  }
  const controller = new AbortController();
  const timer = setTimeout(() => {
    try {
      controller.abort(new DOMException('The operation timed out.', 'TimeoutError'));
    } catch {
      controller.abort();
    }
  }, ms);
  return { signal: controller.signal, clear: () => clearTimeout(timer) };
}

export type BackgroundAudio = 'off' | 'duck' | 'mute';
export interface MixerSettings {
  master: number; music: number; sfx: number; ambience: number; muted: boolean;
  background: BackgroundAudio; airAbsorption: boolean; smoothGain: boolean;
}
export type SoundBus = 'music' | 'sfx' | 'ambience';
type MixerStorage = Pick<Storage, 'getItem' | 'setItem'>;
const MIXER_KEY = 'dmrun-settings.audio';
const GAIN_FADE = .015;
const STALL_POLL_MS = 1000;
const STALL_THRESHOLD_MS = 2000;
const STALL_RECOVER_COOLDOWN_MS = 5000;
const DEVICE_CHANGE_DEBOUNCE_MS = 350;
const DEVICE_CHANGE_VERIFY_MS = 600;
const MAX_EPHEMERAL_VOICES = 28;
const BURST_COALESCE_MS = 35;
const POSITIONAL_ROUTE_THROTTLE_MS = 100;

function unit(value: number | undefined): number {
  return typeof value === 'number' && Number.isFinite(value) ? Math.max(0, Math.min(1, value)) : 1;
}

export function normalizeMixerSettings(value: Partial<MixerSettings>): MixerSettings {
  return {
    master: unit(value.master), music: unit(value.music), sfx: unit(value.sfx), ambience: unit(value.ambience),
    muted: value.muted === true,
    background: value.background === 'off' || value.background === 'mute' ? value.background : 'duck',
    airAbsorption: value.airAbsorption !== false, smoothGain: value.smoothGain !== false,
  };
}

export function loadMixerSettings(storage?: MixerStorage): MixerSettings {
  try {
    const raw = (storage ?? localStorage).getItem(MIXER_KEY);
    return normalizeMixerSettings(raw ? JSON.parse(raw) ?? {} : {});
  } catch { return normalizeMixerSettings({}); }
}

export function saveMixerSettings(value: Partial<MixerSettings>, storage?: MixerStorage): MixerSettings {
  const settings = normalizeMixerSettings(value);
  try { (storage ?? localStorage).setItem(MIXER_KEY, JSON.stringify(settings)); } catch { /* storage unavailable */ }
  return settings;
}

/** Values for the four gain nodes, independent of a cue's volume and status. */
export function mixerGains(settings: MixerSettings, hidden = false): Record<'master' | SoundBus, number> {
  const backgroundGain = !hidden || settings.background === 'off' ? 1 : settings.background === 'mute' ? 0 : .25;
  return { master: settings.muted ? 0 : settings.master * backgroundGain, music: settings.music, sfx: settings.sfx, ambience: settings.ambience };
}

/** Roll off highs beyond the near field while preserving the panner's own falloff. */
export function airAbsorptionCutoff(cue: SoundCue, sampleRate: number): number | null {
  const distance = Math.hypot(cue.x ?? 0, cue.y ?? 0, cue.z ?? 0);
  const near = Math.max(3, cue.falloff ?? 1);
  if (!(distance > near)) return null;
  const ceiling = Math.min(22000, sampleRate * .48);
  const floor = Math.min(3500, ceiling);
  return floor + (ceiling - floor) * Math.exp(-(distance - near) / 13);
}

const DEFAULT_MUSIC_CHANNELS = new Set([1, 1024, 1021, 1019, 1006]); // Lobby, jukebox and boss music.
const DEFAULT_AMBIENCE_CHANNELS = new Set([1018, 1017, 1012]); // tg/Nova ambience, area buzz and weather.

/** Use known DM channels and resource conventions without treating all loops as ambience. */
export function classifySound(
  cue: SoundCue,
  musicChannels: ReadonlySet<number> = DEFAULT_MUSIC_CHANNELS,
  ambienceChannels: ReadonlySet<number> = DEFAULT_AMBIENCE_CHANNELS,
): SoundBus {
  const channel = cue.channel ?? 0;
  if (isTracker(cue.file ?? '') || musicChannels.has(channel) || /music|lobby/i.test(cue.file ?? '')) return 'music';
  if (ambienceChannels.has(channel) || /ambi(?:ence|ent)/i.test((cue.file ?? '').split(/[?#]/, 1)[0])) return 'ambience';
  return 'sfx';
}

export interface SoundDiagnostic {
  file: string;
  channel: number;
  phase: 'tracker-start' | 'tracker-playback';
  error: unknown;
}

/** Convert a started voice to a bounded, anonymous HUD cue. */
export function acousticPulse(cue: SoundCue, bus: SoundBus, gain: number, diffusion: number): AcousticPulse | undefined {
  if (bus !== 'sfx' || !cue.file || !Number.isFinite(gain) || gain < .03 ||
      (cue.status ?? 0) & (SOUND_MUTE | SOUND_PAUSED) || cue.category === 'music' || cue.category === 'ui' ||
      /(?:^|[\\/_.-])(?:ui|interface|buttons?|music|lobby)(?:[\\/_.-]|$)/i.test(cue.file)) return;
  const sector = acousticSector(cue.x ?? 0,cue.z ?? 0);
  if (sector === undefined) return;
  const category = cue.category ?? (/alarm|siren/i.test(cue.file) ? 'alarm' : /footstep|steps?[/_]/i.test(cue.file)
    ? 'footstep' : /impact|crash|smash/i.test(cue.file) ? 'impact' : 'sfx');
  return {sector, category, intensity:Math.min(1,Math.round(gain*16)/16 || 1/16), diffusion,
    duration_ms:category === 'alarm' ? 900 : category === 'footstep' ? 350 : 600};
}

export interface SoundPlayerOptions {
  onAcousticPulse?: (pulse: AcousticPulse) => void;
  musicChannels?: ReadonlySet<number>;
  ambienceChannels?: ReadonlySet<number>;
  onDiagnostic?: (diagnostic: SoundDiagnostic) => void;
}

interface Playing {
  channel: number;
  /** Decoded buffer for WebAudio sources; null for streaming tracker voices. */
  buffer: AudioBuffer | null;
  /** Exactly one of source (decoded audio) or tracker (streaming tracker) is set while active. */
  source: AudioBufferSourceNode | null;
  tracker: TrackerVoice | null;
  gain: GainNode;
  panner: PannerNode | StereoPannerNode;
  bus?: SoundBus;
  spatial?: ReturnType<typeof spatialAcoustics>;
  started?: boolean;
  lowpass?: BiquadFilterNode;
  cue: SoundCue;
  queue: SoundCue[];
  /** Media position in seconds at context time `mark`. */
  position: number;
  mark: number;
  /** True when paused via SOUND_PAUSED. */
  paused: boolean;
  /** Media length at rate 1. */
  duration: number;
  /** Sample rate used by frequency > 100 Hz (buffer rate, or the worklet's). */
  sampleRate: number;
  /** Current playback rate (query and SOUND_UPDATE). */
  rate: number;
  /** Start token that made this entry; queued successors reuse it. */
  id: number;
  /** True when spawned via BYOND channel 0 (ephemeral auto-allocated channel). */
  ephemeral?: boolean;
}

/** A start whose file/worklet is still loading; it can accept wait cues. */
interface PendingStart {
  id: number;
  cue: SoundCue;
  queue: SoundCue[];
  ephemeral?: boolean;
}

/** Known length of a media file at rate 1, and the rate its frequency uses. */
interface KnownDuration {
  seconds: number;
  sampleRate: number;
}

/** What client.SoundQuery() reports for one playing sound. */
export interface SoundState { file: string; channel: number; repeat: number; status: number; offset: number; len: number; wait: number }

let cachedAudioAccept: string | undefined;

/**
 * Build the HTTP `Accept` header for WebAudio sound fetches so DMRun servers
 * can serve cached Ogg Opus (~42% smaller than high-bitrate OGG, ~93% smaller
 * than WAV) to Opus-capable browsers and compact Ogg Vorbis as fallback.
 */
export function audioAcceptHeader(canPlay?: (mime: string) => string): string {
  if (!canPlay && cachedAudioAccept !== undefined) return cachedAudioAccept;
  let probe = canPlay;
  if (!probe) {
    if (typeof Audio === 'function') {
      try {
        const el = new Audio();
        probe = (mime) => el.canPlayType(mime);
      } catch {
        probe = undefined;
      }
    }
  }
  const has = (mime: string) => {
    try {
      const res = probe?.(mime) ?? '';
      return res === 'probably' || res === 'maybe';
    } catch {
      return false;
    }
  };
  let header: string;
  if (has('audio/ogg; codecs="opus"')) {
    header = 'audio/ogg;codecs=opus, audio/ogg;codecs=vorbis;q=0.9, audio/*;q=0.8';
  } else if (has('audio/ogg; codecs="vorbis"')) {
    header = 'audio/ogg;codecs=vorbis, audio/*;q=0.8';
  } else {
    header = 'audio/*;q=0.8';
  }
  if (!canPlay) cachedAudioAccept = header;
  return header;
}

export class SoundPlayer {
  private view?: ViewMsg;
  private strength = 1;
  private listenerInSpace = false;
  private listenerInSpaceView?: ViewMsg;
  private lastPositionalRouteAt = -Infinity;

  /** Compute whether the listener is standing on a legacy space turf only on demand
   * when `view.vacuum` is omitted and positional voices need spatial routing. */
  private resolveListenerInSpace(view: ViewMsg | undefined): boolean {
    if (!view || view.vacuum !== undefined) {
      this.listenerInSpaceView = view;
      return this.listenerInSpace = false;
    }
    if (this.listenerInSpaceView === view) return this.listenerInSpace;
    const prev = this.listenerInSpaceView;
    if (prev && prev.atoms === view.atoms && prev.cx === view.cx && prev.cy === view.cy) {
      this.listenerInSpaceView = view;
      return this.listenerInSpace;
    }
    let inSpace = false;
    const atoms = view.atoms;
    const cx = view.cx, cy = view.cy;
    for (let i = 0; i < atoms.length; i++) {
      const a = atoms[i];
      if (!a[3] && a[1] === cx && a[2] === cy) {
        inSpace = /^space$/i.test(a[4]) || /\/space\.dmi$/i.test(a[5].i ?? '');
        break;
      }
    }
    this.listenerInSpaceView = view;
    return this.listenerInSpace = inSpace;
  }

  setView(view: ViewMsg | undefined, strength = 1) {
    const old = this.view;
    const oldStrength = this.strength;
    this.view = view;
    this.strength = strength;
    let hasPositional = false;
    for (const p of this.channels.values()) {
      if (p.cue.x || p.cue.z) { hasPositional = true; break; }
    }
    if (!hasPositional) return;

    const oldInSpace = this.listenerInSpace;
    const inSpace = this.resolveListenerInSpace(view);
    const oldZ = (old as { cz?: number } | undefined)?.cz;
    const newZ = (view as { cz?: number } | undefined)?.cz;
    const movedTiles = Math.abs((view?.cx ?? 0) - (old?.cx ?? 0))
      + Math.abs((view?.cy ?? 0) - (old?.cy ?? 0))
      + (newZ !== oldZ ? 1 : 0);
    const sightChanged = old?.sightSolidOpaque !== view?.sightSolidOpaque
      || old?.sightTurfOpaque !== view?.sightTurfOpaque
      || old?.sightOpaque !== view?.sightOpaque;
    const coreChanged = !old !== !view
      || oldStrength !== strength
      || oldInSpace !== inSpace
      || old?.vacuum !== view?.vacuum
      || old?.rx !== view?.rx
      || old?.ry !== view?.ry
      || newZ !== oldZ;
    if (!coreChanged && !sightChanged && movedTiles === 0) return;

    // Throttle pure horizontal movement re-routing to <= 10 Hz when core
    // acoustic flags are unchanged, while keeping stationary door/wall changes immediate.
    const now = performance.now();
    if (!coreChanged && movedTiles > 0 && now - this.lastPositionalRouteAt < POSITIONAL_ROUTE_THROTTLE_MS) {
      return;
    }
    this.lastPositionalRouteAt = now;
    for (const p of this.channels.values()) if (p.cue.x || p.cue.z) this.routeVoice(p);
  }

  private ctx: AudioContext | null = null;
  private ran = false;
  private resuming?: { gesture: boolean; at: number };
  private stallTimer?: ReturnType<typeof setInterval>;
  private deviceChangeTimer?: ReturnType<typeof setTimeout>;
  private deviceVerifyTimer?: ReturnType<typeof setTimeout>;
  private stallObservedTime = -1;
  private stallLastAdvanceAt = 0;
  private stallLastRecoverAt = 0;
  private buffers = new Map<string, Promise<AudioBuffer | null>>();
  private prefetched = new Map<string, Promise<ArrayBuffer | null>>();
  private retryAt = new Map<string, number>();
  private trackerFiles = new Map<string, Promise<ArrayBuffer>>();
  private channels = new Map<number, Playing>();
  private masterGain: GainNode | null = null;
  private busGains: Record<SoundBus, GainNode> | undefined;
  private mixer = loadMixerSettings();
  private routes = new Map<number, SoundBus>();
  /** Channels picked for channel-0 sounds count down from here (tg uses low numbers). */
  private nextFree = 1 << 20;
  /** Latest start attempt per channel; stops/replacements make older awaits stale. */
  private sequence = 0;
  private starts = new Map<number, number>();
  /** Starts waiting on fetch/decode, so wait cues can attach before playback begins. */
  private pending = new Map<number, PendingStart>();
  /** Recent channel-0 one-shot bursts by file + spatial bucket for 35 ms coalescing. */
  private recentBursts = new Map<string, { at: number; channel: number; volume: number }>();
  /** Durations learned from playback or background probes. */
  private durations = new Map<string, KnownDuration>();
  private probeQueue: string[] = [];
  private probing = new Set<string>();
  private probeActive = 0;

  constructor(private url: (file: string) => string, private options: SoundPlayerOptions = {}) {
    // Browsers start audio only after a user gesture.
    if (typeof window !== 'undefined') {
      const unlock = () => this.resumeAudio(true);
      window.addEventListener('pointerdown', unlock, { capture: true });
      window.addEventListener('keydown', unlock, { capture: true });
      window.addEventListener('pageshow', this.visibilityChanged);
      window.addEventListener('focus', this.visibilityChanged);
      window.addEventListener('dmrun:mixer', (event) => this.setMixer((event as CustomEvent<MixerSettings>).detail));
    }
    if (typeof document !== 'undefined') document.addEventListener('visibilitychange', this.visibilityChanged);
    if (typeof navigator !== 'undefined') {
      navigator.mediaDevices?.addEventListener?.('devicechange', this.deviceChanged);
    }
  }

  invalidate(paths: readonly string[]) {
    const changed = new Set(paths.map(resourceKey));
    for (const cache of [this.buffers, this.prefetched, this.retryAt, this.trackerFiles, this.durations]) {
      for (const file of cache.keys()) if (changed.has(resourceKey(file))) cache.delete(file);
    }
  }

  /**
   * Warm the local audio cache in response to server `preload` hints
   * (`load_resource()` / `client.Export("##action=load_rsc", file)`).
   * Safe to call before the AudioContext is unlocked by a user gesture.
   */
  preload(file: string) {
    if (!file || !isAudioFile(file)) return;
    const retry = this.retryAt.get(file);
    if (retry !== undefined) {
      if (performance.now() < retry) return;
      this.retryAt.delete(file);
    }
    if (isTracker(file)) {
      if (!this.trackerFiles.has(file)) void this.trackerBytes(file).catch(() => {});
      return;
    }
    if (this.buffers.has(file) || this.prefetched.has(file)) return;
    if (this.ctx) {
      void this.buffer(file);
      return;
    }
    while (this.prefetched.size >= MAX_PREFETCHED_AUDIO) {
      const oldest = this.prefetched.keys().next().value;
      if (oldest === undefined) break;
      this.prefetched.delete(oldest);
    }
    const timeout = createFetchTimeoutSignal(15_000);
    const pending = fetch(this.url(file), { headers: { Accept: audioAcceptHeader() }, signal: timeout.signal })
      .then((r) => (r.ok ? r.arrayBuffer() : Promise.reject(new Error(String(r.status)))))
      .finally(timeout.clear)
      .then((data) => {
        this.onResource?.(file, data);
        return data;
      })
      .catch((e) => {
        if (this.prefetched.get(file) === pending) {
          this.prefetched.delete(file);
          this.retryAt.set(file, performance.now() + 5000);
        }
        console.warn(`sound preload ${file}: ${e}`);
        return null;
      });
    this.prefetched.set(file, pending);
  }

  private visibilityChanged = () => {
    this.applyMixer();
    this.resumeAudio(false);
    this.syncWatchdog();
  };

  private deviceChanged = () => {
    if (!this.ctx || this.ctx.state === 'closed') return;
    if (this.deviceChangeTimer !== undefined) clearTimeout(this.deviceChangeTimer);
    if (this.deviceVerifyTimer !== undefined) {
      clearTimeout(this.deviceVerifyTimer);
      this.deviceVerifyTimer = undefined;
    }
    this.deviceChangeTimer = setTimeout(() => {
      this.deviceChangeTimer = undefined;
      const ctx = this.ctx;
      if (!ctx || ctx.state === 'closed') return;
      if (this.mixer.muted || !this.mixer.master ||
          (typeof document !== 'undefined' && document.visibilityState === 'hidden')) return;
      if (ctx.state !== 'running') {
        this.resumeAudio(false);
        return;
      }
      // Verify currentTime actually advances after an output switch; if the browser
      // froze the sink on a removed endpoint (even during silence), recreate the context.
      const before = ctx.currentTime;
      this.stallObservedTime = before;
      this.stallLastAdvanceAt = performance.now();
      this.deviceVerifyTimer = setTimeout(() => {
        this.deviceVerifyTimer = undefined;
        if (this.ctx !== ctx || ctx.state !== 'running') return;
        const now = performance.now();
        if (ctx.currentTime === before && now - this.stallLastRecoverAt >= STALL_RECOVER_COOLDOWN_MS) {
          this.stallLastRecoverAt = now;
          this.recoverStalledContext();
        }
      }, DEVICE_CHANGE_VERIFY_MS);
      (this.deviceVerifyTimer as unknown as { unref?: () => void }).unref?.();
    }, DEVICE_CHANGE_DEBOUNCE_MS);
    (this.deviceChangeTimer as unknown as { unref?: () => void }).unref?.();
  };

  /** Return from interruption is not permission to start a new audio session. */
  private resumeAudio(gesture: boolean) {
    if (this.mixer.muted || !this.mixer.master ||
        (typeof document !== 'undefined' && document.visibilityState === 'hidden')) return;
    const ctx = gesture ? this.context() : this.ctx;
    if (!ctx || ctx.state === 'closed' || ctx.state === 'running' || (!gesture && !this.ran)) return;
    // Some browsers leave resume() pending until activation. A real gesture must
    // be able to supersede a pending foreground attempt, even in the same frame.
    const at = performance.now();
    const prior = this.resuming;
    if (prior && at - prior.at < 1500 && (!gesture || prior.gesture)) return;
    const attempt = this.resuming = { gesture, at };
    void ctx.resume().then(() => {
      if (ctx === this.ctx && ctx.state === 'running') this.ran = true;
    }, () => { /* A future input can retry under the browser's policy. */ }).finally(() => {
      if (attempt === this.resuming) this.resuming = undefined;
    });
  }

  /** Overall volume, 0..1 (the page's own control). */
  setVolume(v: number) {
    this.setMixer({ master: v });
  }

  setMixer(settings: Partial<MixerSettings>) {
    const absorption = this.mixer.airAbsorption;
    const silent = this.mixer.muted || !this.mixer.master;
    this.mixer = normalizeMixerSettings({ ...this.mixer, ...settings });
    this.applyMixer();
    if (silent) this.resumeAudio(typeof navigator !== 'undefined' && !!navigator.userActivation?.isActive);
    if (absorption !== this.mixer.airAbsorption) {
      for (const playing of this.channels.values()) this.routeVoice(playing);
    }
    this.syncWatchdog();
  }

  getMixer(): MixerSettings {
    return { ...this.mixer };
  }

  /** Reading a diagnostic must not create or resume an audio context. */
  get outputState(): string {
    return this.ctx?.state ?? 'idle';
  }

  /** Overrides routing for one DM channel. Pass null to restore automatic routing. */
  setChannelBus(channel: number, bus: SoundBus | null) {
    if (bus) this.routes.set(channel, bus);
    else this.routes.delete(channel);
    for (const playing of this.channels.values()) {
      if (playing.channel !== channel && (playing.cue.channel ?? 0) !== channel) continue;
      this.routeVoice(playing);
    }
  }

  private routeVoice(p: Playing) {
    const ctx = this.ctx!;
    const bus = this.routes.get(p.channel) ?? this.routes.get(p.cue.channel ?? 0)
      ?? classifySound(p.cue, this.options.musicChannels, this.options.ambienceChannels);
    let cutoff = this.mixer.airAbsorption && bus !== 'music' && !p.tracker
      ? airAbsorptionCutoff(p.cue, ctx.sampleRate) : null;
    const cue = p.cue;
    const spatial = this.view && bus !== 'music' && !p.tracker && (cue.x || cue.z)
      ? spatialAcoustics(this.view, cue.x ?? 0, cue.z ?? 0, cue.falloff, this.strength, .35, this.resolveListenerInSpace(this.view))
      : undefined;
    p.spatial = spatial;
    // The core gain already includes distance. Avoid attenuating twice in Web Audio.
    if (!(p.panner instanceof StereoPannerNode)) p.panner.rolloffFactor = spatial ? 0 : 1;
    if (spatial && spatial.cutoff < 22000)
      cutoff = Math.min(cutoff ?? ctx.sampleRate * .48, spatial.cutoff);
    const silent = p.paused || ((cue.status ?? 0) & SOUND_MUTE);
    this.setGain(p.gain.gain, silent ? 0 : Math.max(0, Math.min(100, cue.volume ?? 100)) / 100 * (spatial?.gain ?? 1));
    if (p.bus !== bus || !!p.lowpass !== (cutoff !== null)) {
      p.panner.disconnect();
      p.lowpass?.disconnect();
      p.bus = bus;
      const output = this.busGains![bus];
      if (cutoff === null) {
        p.lowpass = undefined;
        p.panner.connect(output);
      } else {
        p.lowpass ??= ctx.createBiquadFilter();
        p.lowpass.type = 'lowpass';
        p.lowpass.Q.value = -3;
        p.lowpass.frequency.value = cutoff;
        p.panner.connect(p.lowpass).connect(output);
      }
    } else if (p.lowpass && cutoff !== null) {
      p.lowpass.frequency.setTargetAtTime(cutoff, ctx.currentTime, .015);
    }
  }

  private setGain(gain: AudioParam, value: number, initial = false) {
    if (initial) {
      gain.value = value;
      return;
    }
    const now = this.ctx!.currentTime;
    gain.cancelScheduledValues(now);
    if (this.mixer.smoothGain) gain.setTargetAtTime(value, now, GAIN_FADE / 5);
    else gain.setValueAtTime(value, now);
  }

  private applyMixer(initial = false) {
    const gains = mixerGains(this.mixer, typeof document !== 'undefined' && document.visibilityState === 'hidden');
    if (this.masterGain && this.busGains) {
      this.setGain(this.masterGain.gain, gains.master, initial);
      for (const bus of ['music', 'sfx', 'ambience'] as const) this.setGain(this.busGains[bus].gain, gains[bus], initial);
    }
  }

  private context(): AudioContext | null {
    if (this.ctx && this.ctx.state !== 'closed') return this.ctx;
    const old = this.ctx;
    let ctx: AudioContext;
    try {
      ctx = new AudioContext();
      this.masterGain = ctx.createGain();
      this.busGains = { music: ctx.createGain(), sfx: ctx.createGain(), ambience: ctx.createGain() };
      this.applyMixer(true);
      for (const gain of Object.values(this.busGains)) gain.connect(this.masterGain);
      this.masterGain.connect(ctx.destination);
      this.ctx = ctx;
    } catch {
      return null;
    }
    this.resuming = undefined;
    this.ran = ctx.state === 'running';
    ctx.onstatechange = () => {
      if (ctx !== this.ctx) return;
      if (ctx.state === 'running') {
        this.ran = true;
        this.resuming = undefined;
        this.stallObservedTime = -1;
        for (const p of this.channels.values()) this.notifyStarted(p);
        this.syncWatchdog();
      } else if ((ctx.state === 'suspended' || (ctx.state as string) === 'interrupted') && this.ran) {
        this.stallObservedTime = -1;
        this.resumeAudio(false);
      } else if (ctx.state === 'closed') {
        this.stopWatchdog();
      }
    };
    if (old) this.restoreVoices(old);
    return ctx;
  }

  private hasActiveVoices(): boolean {
    for (const p of this.channels.values()) {
      if (!p.paused && (p.source || p.tracker)) return true;
    }
    return false;
  }

  private stopWatchdog() {
    if (this.stallTimer !== undefined) {
      clearInterval(this.stallTimer);
      this.stallTimer = undefined;
    }
    this.stallObservedTime = -1;
  }

  private syncWatchdog() {
    if (
      this.ctx &&
      this.ctx.state !== 'closed' &&
      !this.mixer.muted &&
      this.mixer.master > 0 &&
      (typeof document === 'undefined' || document.visibilityState !== 'hidden') &&
      this.hasActiveVoices()
    ) {
      if (this.stallTimer === undefined) {
        this.stallObservedTime = -1;
        this.stallTimer = setInterval(() => this.checkStall(), STALL_POLL_MS);
        (this.stallTimer as unknown as { unref?: () => void }).unref?.();
      }
    } else {
      this.stopWatchdog();
    }
  }

  private checkStall(now = performance.now()) {
    const ctx = this.ctx;
    if (!ctx || ctx.state === 'closed' || !this.hasActiveVoices()) {
      this.stopWatchdog();
      return;
    }
    if (
      this.mixer.muted ||
      !this.mixer.master ||
      (typeof document !== 'undefined' && document.visibilityState === 'hidden')
    ) {
      this.stallObservedTime = -1;
      return;
    }
    if (ctx.state !== 'running') {
      this.stallObservedTime = -1;
      if (this.ran) this.resumeAudio(false);
      return;
    }
    const t = ctx.currentTime;
    if (this.stallObservedTime < 0 || t !== this.stallObservedTime) {
      this.stallObservedTime = t;
      this.stallLastAdvanceAt = now;
      return;
    }
    if (
      now - this.stallLastAdvanceAt >= STALL_THRESHOLD_MS &&
      now - this.stallLastRecoverAt >= STALL_RECOVER_COOLDOWN_MS
    ) {
      this.stallLastRecoverAt = now;
      this.recoverStalledContext();
    }
  }

  private recoverStalledContext() {
    const old = this.ctx;
    if (!old) return;
    console.warn('sound: AudioContext currentTime stalled while running; recreating context');
    old.onstatechange = null;
    if (this.deviceVerifyTimer !== undefined) {
      clearTimeout(this.deviceVerifyTimer);
      this.deviceVerifyTimer = undefined;
    }
    this.stopWatchdog();
    this.ctx = null;
    const fresh = this.context();
    if (!fresh) {
      this.ctx = old;
      return;
    }
    this.restoreVoices(old);
    try {
      void old.close?.();
    } catch {
      /* ignore close errors on a stalled context */
    }
    if (fresh.state !== 'running') {
      this.ran = true;
      this.resumeAudio(false);
    }
    this.syncWatchdog();
  }

  /** A closed context cannot be resumed or share nodes with its replacement. */
  private restoreVoices(old: AudioContext) {
    old.onstatechange = null;
    for (const [channel, p] of this.channels) {
      this.channels.delete(channel);
      this.disposeVoice(p);
      // A replacement already being fetched owns the queue and wins the channel.
      if (this.pending.has(channel)) continue;
      const offset = p.position + (p.paused ? 0 : (old.currentTime - p.mark) * p.rate);
      const expired = !p.cue.repeat && p.duration > 0 && offset >= p.duration;
      const cue = expired ? p.queue.shift() : { ...p.cue, offset };
      if (!cue) {
        this.starts.delete(channel);
        continue;
      }
      this.pending.set(channel, { id: p.id, cue, queue: p.queue, ephemeral: p.ephemeral });
    }
    for (const [channel, pending] of this.pending) {
      pending.id = this.begin(channel);
      void this.start(channel, pending.cue, pending.queue, pending.id, pending.ephemeral);
    }
  }

  /** Optional local clip cache. Only retain already received resources. */
  onResource?: (file:string, bytes:ArrayBuffer)=>void;
  private async decodeBuffer(ctx: AudioContext, file: string, data: ArrayBuffer): Promise<AudioBuffer> {
    if (isMidiBytes(data) || isMidiPath(file)) {
      const buffer = await decodeMidiToAudioBuffer(ctx, data);
      if (!buffer) throw new Error('Invalid or empty MIDI audio');
      return buffer;
    }
    return ctx.decodeAudioData(data);
  }
  private buffer(file: string): Promise<AudioBuffer | null> {
    const retry = this.retryAt.get(file);
    if (retry !== undefined) {
      if (performance.now() < retry) return Promise.resolve(null);
      this.retryAt.delete(file);
    }
    let b = this.buffers.get(file);
    if (!b) {
      const ctx = this.context();
      if (!ctx) return Promise.resolve(null);
      const prefetched = this.prefetched.get(file);
      if (prefetched) {
        this.prefetched.delete(file);
        b = prefetched
          .then((data) => (data ? this.decodeBuffer(this.ctx ?? ctx, file, data) : null))
          .catch((e) => {
            if (this.buffers.get(file) === b) {
              this.buffers.delete(file);
              this.retryAt.set(file, performance.now() + 5000);
            }
            console.warn(`sound ${file}: ${e}`);
            return null;
          });
      } else {
        const timeout = createFetchTimeoutSignal(15_000);
        b = fetch(this.url(file), { headers: { Accept: audioAcceptHeader() }, signal: timeout.signal })
          .then((r) => (r.ok ? r.arrayBuffer() : Promise.reject(new Error(String(r.status)))))
          .finally(timeout.clear)
          .then(data => {
            this.onResource?.(file,data);
            return this.decodeBuffer(this.ctx ?? ctx, file, data);
          })
          .catch((e) => {
            if (this.buffers.get(file) === b) {
              this.buffers.delete(file);
              this.retryAt.set(file, performance.now() + 5000);
            }
            console.warn(`sound ${file}: ${e}`);
            return null;
          });
      }
      this.buffers.set(file, b);
    }
    return b;
  }

  /** Raw module bytes; kept un-detached so every channel can load its own voice. */
  private trackerBytes(file: string): Promise<ArrayBuffer> {
    let b = this.trackerFiles.get(file);
    if (!b) {
      const timeout = createFetchTimeoutSignal(15_000);
      b = Promise.resolve().then(() => fetch(this.url(file), { signal: timeout.signal }))
        .then((r) => (r.ok ? r.arrayBuffer() : Promise.reject(new Error(`HTTP ${r.status}`))))
        .finally(timeout.clear)
        .then(data=>{this.onResource?.(file,data);return data;})
        .catch((error) => { if (this.trackerFiles.get(file) === b) this.trackerFiles.delete(file); throw error; });
      this.trackerFiles.set(file, b);
    }
    return b;
  }

  /** Queue a one-at-a-time background duration probe (SoundQuery.wait). */
  private probeDuration(file: string) {
    if (!file || this.durations.has(file) || this.probing.has(file)) return;
    this.probing.add(file);
    this.probeQueue.push(file);
    this.pumpProbes();
  }

  private pumpProbes() {
    // One probe at a time keeps decoded audio/module instances bounded even
    // when a channel has many wait cues.
    while (this.probeActive < 1 && this.probeQueue.length) {
      const file = this.probeQueue.shift();
      if (!file) return;
      this.probeActive++;
      const url = this.url(file);
      void this.runProbe(file)
        .then((known) => { if (known && url === this.url(file)) this.durations.set(file, known); }, () => {})
        .finally(() => {
          this.probeActive--;
          this.probing.delete(file);
          this.pumpProbes();
        });
    }
  }

  private async runProbe(file: string): Promise<KnownDuration | null> {
    const known = this.durations.get(file);
    if (known) return known;
    const ctx = this.ctx;
    if (!ctx) return null;
    if (!isTracker(file)) {
      const data = await this.fetchBytes(file);
      if (!data) return null;
      if (isMidiBytes(data) || isMidiPath(file)) {
        const seconds = probeMidiDuration(new Uint8Array(data));
        return seconds && seconds > 0 ? { seconds, sampleRate: ctx.sampleRate || MIDI_DEFAULT_SAMPLE_RATE } : null;
      }
      const buffer = await this.decodeBuffer(ctx, file, data);
      return { seconds: buffer.duration, sampleRate: buffer.sampleRate };
    }
    const { loadTrackerWorklet, openTracker } = await import('./tracker.js');
    await loadTrackerWorklet(ctx);
    const voice = await openTracker(ctx, await this.trackerBytes(file), false);
    const seconds = voice.duration;
    voice.stop();
    return seconds > 0 ? { seconds, sampleRate: ctx.sampleRate } : null;
  }

  private async fetchBytes(file: string): Promise<ArrayBuffer | null> {
    const timeout = createFetchTimeoutSignal(15_000);
    try {
      const r = await fetch(this.url(file), { headers: { Accept: audioAcceptHeader() }, signal: timeout.signal });
      return r.ok ? await r.arrayBuffer() : null;
    } catch {
      return null;
    } finally {
      timeout.clear();
    }
  }

  private noteDuration(file: string, seconds: number, sampleRate: number) {
    if (seconds > 0) this.durations.set(file, { seconds, sampleRate });
  }

  /** Playback rate from a cue's frequency, against the media's own rate. */
  private rateOf(cue: SoundCue, sampleRate: number): number {
    const f = cue.frequency ?? 0;
    const rate = f === 0 ? 1 : Math.abs(f) <= 100 ? Math.abs(f) : f / (sampleRate || 44100);
    return Math.max(0.05, Math.min(16, rate));
  }

  private queueWait(queue: SoundCue[]): number {
    let total = 0;
    for (const cue of queue) {
      const known = this.durations.get(cue.file);
      if (known) total += known.seconds / this.rateOf(cue, known.sampleRate);
    }
    return total;
  }

  private burstBucketKey(cue: SoundCue): string {
    const bx = Math.round((cue.x ?? 0) / 2);
    const by = Math.round((cue.y ?? 0) / 2);
    const bz = Math.round((cue.z ?? 0) / 2);
    return `${cue.file}\x1f${bx},${by},${bz}`;
  }

  /** Cap simultaneous ephemeral channel-0 SFX voices by stealing the quietest / oldest. */
  private enforceEphemeralCap(reserve: number) {
    let ephemeralCount = 0;
    for (const p of this.channels.values()) if (p.ephemeral) ephemeralCount++;
    for (const [ch, pend] of this.pending) {
      if (pend.ephemeral && !this.channels.has(ch)) ephemeralCount++;
    }
    while (ephemeralCount + reserve > MAX_EPHEMERAL_VOICES) {
      let victimChannel: number | undefined;
      let victimTier = Infinity;
      let victimId = Infinity;
      const consider = (ch: number, gain: number, id: number) => {
        const tier = gain <= 0 ? 0 : Math.min(4, Math.ceil(gain * 4));
        if (tier < victimTier || (tier === victimTier && id < victimId)) {
          victimChannel = ch;
          victimTier = tier;
          victimId = id;
        }
      };
      for (const [ch, p] of this.channels) {
        if (!p.ephemeral) continue;
        const silent = p.paused || ((p.cue.status ?? 0) & SOUND_MUTE);
        const gain = silent ? 0 : Math.max(0, Math.min(100, p.cue.volume ?? 100)) / 100 * (p.spatial?.gain ?? 1);
        consider(ch, gain, p.id);
      }
      for (const [ch, pend] of this.pending) {
        if (!pend.ephemeral || this.channels.has(ch)) continue;
        const silent = ((pend.cue.status ?? 0) & (SOUND_MUTE | SOUND_PAUSED)) !== 0;
        const gain = silent ? 0 : Math.max(0, Math.min(100, pend.cue.volume ?? 100)) / 100;
        consider(ch, gain, pend.id);
      }
      if (victimChannel === undefined) break;
      this.stop(victimChannel);
      ephemeralCount--;
    }
  }

  play(cue: SoundCue) {
    const channel = cue.channel ?? 0;
    const status = cue.status ?? 0;
    if (status & SOUND_UPDATE) {
      // A replacement still decoding must honor a subsequent pause or mute
      // even if the old voice is still finishing on this channel.
      if (channel) {
        const pending = this.pending.get(channel);
        if (pending) this.updatePending(pending, cue);
        const p = this.channels.get(channel);
        if (p) this.updatePlaying(p, cue, status);
      } else if (!cue.file) {
        for (const pending of this.pending.values()) this.updatePending(pending, cue);
        for (const p of this.channels.values()) this.updatePlaying(p, cue, status);
      }
      return;
    }
    if (!cue.file) {
      if (channel) this.stop(channel);
      else {
        this.recentBursts.clear();
        for (const c of [...this.channels.keys()]) this.stop(c);
        // Starts still waiting on a fetch/decode are not in `channels` yet.
        for (const c of [...this.starts.keys()]) this.stop(c);
      }
      return;
    }
    const ephemeral = channel === 0;
    let burstKey: string | undefined;
    let now = 0;
    let incomingVol = 0;
    if (ephemeral && !cue.repeat && !(status & (SOUND_MUTE | SOUND_PAUSED)) && !isTracker(cue.file)) {
      now = performance.now();
      incomingVol = Math.max(0, Math.min(100, cue.volume ?? 100));
      burstKey = this.burstBucketKey(cue);
      const recent = this.recentBursts.get(burstKey);
      if (recent && now - recent.at < BURST_COALESCE_MS) {
        const active = this.channels.get(recent.channel);
        const pending = !active ? this.pending.get(recent.channel) : undefined;
        if (active || pending) {
          if (incomingVol > recent.volume) {
            recent.volume = incomingVol;
            if (active) {
              active.cue = { ...active.cue, volume: incomingVol };
              this.routeVoice(active);
            } else if (pending) {
              pending.cue = { ...pending.cue, volume: incomingVol };
            }
          }
          return;
        }
      }
      if (this.recentBursts.size > 64) {
        for (const [k, v] of this.recentBursts) {
          if (now - v.at >= BURST_COALESCE_MS) this.recentBursts.delete(k);
        }
      }
    }
    if (ephemeral) this.enforceEphemeralCap(1);
    const target = channel || this.nextFree--;
    const playing = this.channels.get(target);
    if (cue.wait && channel) {
      if (playing) {
        playing.queue.push(cue);
        this.probeDuration(cue.file);
        return;
      }
      const pending = this.pending.get(target);
      if (pending) {
        pending.queue.push(cue);
        this.probeDuration(cue.file);
        return;
      }
    }
    // A non-waiting cue replaces the channel; it inherits the sounds that were
    // already waiting there, exactly like a replacement of a playing sound.
    const prior = playing?.queue ?? this.pending.get(target)?.queue ?? [];
    const id = this.begin(target);
    this.pending.set(target, { id, cue, queue: prior, ephemeral });
    if (burstKey) this.recentBursts.set(burstKey, { at: now, channel: target, volume: incomingVol });
    for (const queued of prior) this.probeDuration(queued.file);
    void this.start(target, cue, prior, id, ephemeral);
  }

  /** A new start on this channel wins over every older in-flight start. */
  private begin(channel: number): number {
    const id = ++this.sequence;
    this.starts.set(channel, id);
    return id;
  }

  /** A failed start continues with the next queued sound, or returns the channel. */
  private failPending(channel: number, id: number) {
    const pending = this.pending.get(channel);
    if (!pending || pending.id !== id) {
      if (this.starts.get(channel) === id) {
        const playing = this.channels.get(channel);
        if (playing) this.starts.set(channel, playing.id);
        else this.starts.delete(channel);
      }
      return;
    }
    this.pending.delete(channel);
    const playing = this.channels.get(channel);
    if (playing) {
      // A replacement failed while the previous sound is still playing.
      this.starts.set(channel, playing.id);
      return;
    }
    const next = pending.queue.shift();
    if (!next) {
      this.starts.delete(channel);
      return;
    }
    this.pending.set(channel, { id, cue: next, queue: pending.queue, ephemeral: pending.ephemeral });
    for (const queued of pending.queue) this.probeDuration(queued.file);
    void Promise.resolve().then(() => this.start(channel, { ...next, wait: 0 }, pending.queue, id, pending.ephemeral));
  }

  private stopBufferSource(p: Playing) {
    if (!p.source) return;
    p.source.onended = null;
    try { p.source.stop(); } catch { /* not started */ }
    p.source.disconnect();
    p.source = null;
  }

  private disposeVoice(p: Playing) {
    this.stopBufferSource(p);
    p.tracker?.stop();
    p.tracker = null;
    p.gain.disconnect();
    p.panner.disconnect();
    p.lowpass?.disconnect();
  }

  /** Retire the logical channel now and disconnect its old voice after the fade. */
  private fadeVoice(p: Playing) {
    const ctx = this.ctx!;
    if (!this.mixer.smoothGain || ctx.state !== 'running' || p.paused) {
      this.disposeVoice(p);
      return;
    }
    const end = ctx.currentTime + GAIN_FADE;
    this.setGain(p.gain.gain, 0);
    const source = p.source;
    if (source) {
      source.onended = () => {
        source.disconnect();
        p.source = null;
        this.disposeVoice(p);
      };
      source.stop(end);
    } else {
      const cleanup = () => {
        const remaining = end - ctx.currentTime;
        if (remaining > 0 && ctx.state === 'running') setTimeout(cleanup, Math.max(1, remaining * 1000));
        else this.disposeVoice(p);
      };
      setTimeout(cleanup, GAIN_FADE * 1000);
    }
  }

  private spawnBufferSource(p: Playing, from: number) {
    const ctx = this.ctx;
    const buffer = p.buffer;
    if (!ctx || !buffer || p.paused) return;
    this.stopBufferSource(p);
    const duration = p.duration;
    let offset = Math.max(0, from);
    if (p.cue.repeat) {
      offset = duration > 0 ? offset % duration : 0;
    } else if (duration > 0 && offset >= duration) {
      p.position = duration;
      p.mark = ctx.currentTime;
      this.finished(p.channel, p);
      return;
    }
    const source = ctx.createBufferSource();
    source.buffer = buffer;
    source.loop = !!p.cue.repeat;
    source.playbackRate.value = p.rate;
    source.connect(p.gain);
    p.source = source;
    p.position = offset;
    p.mark = ctx.currentTime;
    source.onended = () => this.finished(p.channel, p);
    source.start(0, offset);
    this.notifyStarted(p);
    this.syncWatchdog();
  }

  /** A suspended context can accept start() long before audible playback. */
  private notifyStarted(p: Playing) {
    if (p.started || !p.source || p.paused || !this.options.onAcousticPulse || this.ctx?.state !== 'running') return;
    p.started = true;
    const cue = p.cue;
    const gains = mixerGains(this.mixer, typeof document !== 'undefined' && document.hidden);
    const distance = Math.hypot(cue.x ?? 0, cue.y ?? 0, cue.z ?? 0);
    const spatialGain = p.spatial?.gain ?? Math.min(1, Math.max(.1,cue.falloff ?? 1) / distance);
    const gain = gains.master * gains.sfx * unit((cue.volume ?? 100)/100) * spatialGain;
    const diffusion = p.spatial ? Math.min(1, Math.max(p.spatial.walls * .65, p.spatial.cutoff <= 350 ? 1 : 0)) : 0;
    const pulse = acousticPulse(cue,p.bus!,gain,diffusion);
    if (pulse) this.options.onAcousticPulse(pulse);
  }

  private mergeUpdateCue(prev: SoundCue, cue: SoundCue, file: string, channel?: number): SoundCue {
    const merged: SoundCue = { ...prev, ...cue, file };
    if (channel !== undefined) merged.channel = channel;
    const freq = cue.frequency;
    if (!(typeof freq === 'number' && Number.isFinite(freq) && freq > 0)) {
      if (prev.frequency !== undefined) merged.frequency = prev.frequency;
      else delete merged.frequency;
    }
    return merged;
  }

  private updatePending(pending: PendingStart, cue: SoundCue) {
    pending.cue = this.mergeUpdateCue(pending.cue, cue, pending.cue.file, pending.cue.channel);
  }

  private updatePlaying(p: Playing, cue: SoundCue, status: number) {
    const seek = typeof cue.offset === 'number' ? cue.offset : undefined;
    p.cue = this.mergeUpdateCue(p.cue, cue, cue.file || p.cue.file, p.cue.channel);
    if (cue.offset === undefined) delete p.cue.offset;
    this.apply(p, status, false, seek);
  }

  private stop(channel: number) {
    this.starts.delete(channel);
    const pending = this.pending.get(channel);
    if (pending) {
      pending.queue.length = 0;
      this.pending.delete(channel);
    }
    const p = this.channels.get(channel);
    if (!p) return;
    this.channels.delete(channel);
    p.queue.length = 0;
    this.fadeVoice(p);
    this.syncWatchdog();
  }

  private async start(channel: number, cue: SoundCue, queued: SoundCue[], id: number, ephemeral = false) {
    if (this.starts.get(channel) !== id) return;
    if (isTracker(cue.file)) return this.startTracker(channel, cue, queued, id, ephemeral);
    const ctx = this.context();
    if (this.starts.get(channel) !== id) return;
    if (!ctx) {
      this.failPending(channel, id);
      return;
    }
    const buffer = await this.buffer(cue.file);
    if (this.starts.get(channel) !== id || ctx.state === 'closed') return;
    if (!buffer) {
      this.failPending(channel, id);
      return;
    }
    cue = this.pending.get(channel)?.cue ?? cue;
    const previous = this.channels.get(channel);
    const queue = previous?.queue ?? queued;
    this.noteDuration(cue.file, buffer.duration, buffer.sampleRate);
    for (const waiting of queue) this.probeDuration(waiting.file);
    if (previous) this.fadeVoice(previous);
    const gain = ctx.createGain();
    gain.gain.value = 0;
    const panner = this.panner(ctx, cue);
    gain.connect(panner);
    const duration = buffer.duration;
    const from = duration > 0 ? Math.max(0, cue.offset ?? 0) % duration : 0;
    const entry: Playing = {
      channel, buffer, source: null, tracker: null, gain, panner, cue, queue,
      position: from, mark: ctx.currentTime, paused: false,
      duration, sampleRate: buffer.sampleRate, rate: 1, id, ephemeral,
    };
    this.channels.set(channel, entry);
    if (this.pending.get(channel)?.id === id) this.pending.delete(channel);
    this.apply(entry, cue.status ?? 0, true);
    if (!entry.paused) this.spawnBufferSource(entry, entry.position);
  }

  /** Tracker modules stream from an AudioWorklet; libopenmpt owns song position. */
  private async startTracker(channel: number, cue: SoundCue, queued: SoundCue[], id: number, ephemeral = false) {
    const ctx = this.context();
    if (this.starts.get(channel) !== id) return;
    if (!ctx) {
      this.failPending(channel, id);
      return;
    }
    let voice: TrackerVoice;
    try {
      const { loadTrackerWorklet, openTracker } = await import('./tracker.js');
      await loadTrackerWorklet(ctx);
      if (this.starts.get(channel) !== id) return;
      const data = await this.trackerBytes(cue.file);
      if (this.starts.get(channel) !== id) return;
      voice = await openTracker(ctx, data, !!cue.repeat);
    } catch (error) {
      if (this.starts.get(channel) !== id || ctx.state === 'closed') return;
      this.failPending(channel, id);
      this.report({ file: cue.file, channel, phase: 'tracker-start', error });
      return;
    }
    if (this.starts.get(channel) !== id || ctx.state === 'closed') {
      voice.stop();
      return;
    }
    cue = this.pending.get(channel)?.cue ?? cue;
    const previous = this.channels.get(channel);
    const queue = previous?.queue ?? queued;
    this.noteDuration(cue.file, voice.duration, ctx.sampleRate);
    for (const waiting of queue) this.probeDuration(waiting.file);
    if (previous) this.fadeVoice(previous);
    const gain = ctx.createGain();
    gain.gain.value = 0;
    const panner = this.panner(ctx, cue);
    voice.node.connect(gain).connect(panner);
    const duration = voice.duration;
    const offset = Math.max(0, cue.offset ?? 0);
    const from = duration > 0 ? offset % duration : offset;
    const entry: Playing = {
      channel, buffer: null, source: null, tracker: voice, gain, panner, cue, queue,
      position: from, mark: ctx.currentTime, paused: false,
      duration, sampleRate: ctx.sampleRate, rate: 1, id, ephemeral,
    };
    this.channels.set(channel, entry);
    if (this.pending.get(channel)?.id === id) this.pending.delete(channel);
    voice.onended = () => this.finished(channel, entry);
    voice.onerror = (error) => {
      this.finished(channel, entry);
      this.report({ file: cue.file, channel, phase: 'tracker-playback', error });
    };
    voice.seek(from);
    voice.setLoop(!!cue.repeat);
    this.apply(entry, cue.status ?? 0, true);
    voice.start();
    this.syncWatchdog();
  }

  private report(diagnostic: SoundDiagnostic) {
    if (!this.options.onDiagnostic) {
      console.warn(`sound ${diagnostic.file}: ${diagnostic.error}`);
      return;
    }
    try { this.options.onDiagnostic(diagnostic); } catch (error) { console.warn(error); }
  }

  private finished(channel: number, entry: Playing) {
    if (this.channels.get(channel) !== entry) return;
    this.channels.delete(channel);
    this.disposeVoice(entry);
    // A newer start may already be loading and owns this queue; it will use it
    // when it replaces this channel, so do not start a queued successor.
    if (this.starts.get(channel) !== entry.id) return;
    const next = entry.queue.shift();
    if (!next) {
      this.pending.delete(channel);
      this.starts.delete(channel);
      this.syncWatchdog();
      return;
    }
    this.pending.set(channel, { id: entry.id, cue: next, queue: entry.queue, ephemeral: entry.ephemeral });
    for (const queued of entry.queue) this.probeDuration(queued.file);
    void this.start(channel, { ...next, wait: 0 }, entry.queue, entry.id, entry.ephemeral);
  }

  private panner(ctx: AudioContext, cue: SoundCue): PannerNode | StereoPannerNode {
    if (!(cue.x || cue.y || cue.z)) return ctx.createStereoPanner();
    const p = ctx.createPanner();
    p.panningModel = 'equalpower';
    p.distanceModel = 'inverse';
    p.rolloffFactor = 1;
    return p;
  }

  /** The sounds playing now (client.SoundQuery()). Times are in seconds at the current rate. */
  query(): SoundState[] {
    const now = this.ctx?.currentTime ?? 0;
    return [...this.channels].map(([channel, p]) => {
      const rate = p.rate || 1;
      // `position` is the media index in seconds at rate 1; SoundQuery reports
      // offset and len "at the current frequency", hence the /rate.
      const position = p.paused ? p.position : p.position + (now - p.mark) * rate;
      return {
        file: p.cue.file,
        channel,
        repeat: p.cue.repeat ?? 0,
        status: (p.cue.status ?? 0) & SOUND_PAUSED,
        offset: p.duration ? (position % p.duration) / rate : 0,
        len: p.duration / rate,
        wait: this.queueWait(p.queue),
      };
    });
  }

  /** Checkpoint a voice's media position before changing its rate, seek, or pause. */
  private sync(p: Playing) {
    const now = this.ctx?.currentTime ?? 0;
    if (!p.paused) {
      p.position += (now - p.mark) * p.rate;
      if (p.duration > 0) {
        if (p.cue.repeat) p.position %= p.duration;
        else p.position = Math.min(p.position, p.duration);
      }
    }
    p.mark = now;
  }

  /** Volume, rate, pause/resume, seek and panning from the cue's vars. */
  private apply(p: Playing, status: number, initial = false, seek?: number) {
    const cue = p.cue;
    this.sync(p);
    if (seek !== undefined) {
      p.position = Math.max(0, seek);
      if (p.cue.repeat && p.duration > 0) p.position %= p.duration;
      p.mark = this.ctx?.currentTime ?? 0;
    }
    const paused = !!(status & SOUND_PAUSED);
    const wasPaused = p.paused;
    p.paused = paused;
    this.routeVoice(p);
    const clamped = this.rateOf(cue, p.sampleRate);
    p.rate = clamped;
    if (p.tracker) {
      if (wasPaused !== paused) p.tracker.node.port.postMessage({ type: 'pause', value: paused });
      p.tracker.setRate(clamped);
    } else if (paused) {
      this.stopBufferSource(p);
    } else if (!initial) {
      if (wasPaused || seek !== undefined || !p.source) {
        this.spawnBufferSource(p, p.position);
        if (this.channels.get(p.channel) !== p) return;
      } else {
        p.source.playbackRate.value = clamped;
        p.source.loop = !!cue.repeat;
      }
    }
    if (wasPaused !== paused) this.syncWatchdog();
    if (p.panner instanceof StereoPannerNode) {
      p.panner.pan.value = Math.max(-1, Math.min(1, (cue.pan ?? 0) / 100));
    } else {
      // BYOND: x right, y up, z ahead; WebAudio looks down -z.
      p.panner.refDistance = Math.max(0.1, cue.falloff ?? 1);
      p.panner.positionX.value = cue.x ?? 0;
      p.panner.positionY.value = cue.y ?? 0;
      p.panner.positionZ.value = -(cue.z ?? 0);
    }
  }
}
