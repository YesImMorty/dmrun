import type { Atom } from './protocol.js';
import {
  encodeReplay,
  FLAG_POV_SINGLE_VIEW,
  type ReplayArchive,
  type ReplayArchiveHeader,
  type ReplayChunk,
  type ReplaySegmentBody,
  type ReplayTick,
} from './replay-format.js';
import { ReplayWorld, type ReplayPlayer } from './replay-player.js';

export interface VideoFormat {
  id: string;
  mimeType: string;
  ext: 'mp4' | 'webm';
  label: string;
}

export interface ExportProgress {
  phase: 'preparing' | 'recording' | 'encoding' | 'finalizing';
  fraction: number;
  tick: number;
  startTick: number;
  endTick: number;
}

export interface DmrecExportOptions {
  startTick: number;
  endTick: number;
  onProgress?: (p: ExportProgress) => void;
  signal?: AbortSignal;
}

export interface VideoExportOptions {
  startTick: number;
  endTick: number;
  speed: number;
  fps: number;
  bitrateMbps: number;
  watermark: boolean;
  formatId?: string;
  onProgress?: (p: ExportProgress) => void;
  signal?: AbortSignal;
}

export interface VideoExportResult {
  blob: Blob;
  ext: 'mp4' | 'webm';
  mimeType: string;
  durationMs: number;
}

const VIDEO_CANDIDATES: readonly VideoFormat[] = [
  { id: 'av1-mp4', mimeType: 'video/mp4;codecs=av01.0.04M.08', ext: 'mp4', label: 'MP4 (AV1)' },
  { id: 'av1-mp4', mimeType: 'video/mp4;codecs=av01.0.05M.08', ext: 'mp4', label: 'MP4 (AV1)' },
  { id: 'av1-webm', mimeType: 'video/webm;codecs=av01.0.04M.08', ext: 'webm', label: 'WebM (AV1)' },
  { id: 'av1-webm', mimeType: 'video/webm;codecs=av1', ext: 'webm', label: 'WebM (AV1)' },
  { id: 'hevc-mp4', mimeType: 'video/mp4;codecs=hvc1.1.6.L93.B0', ext: 'mp4', label: 'MP4 (H.265/HEVC)' },
  { id: 'hevc-mp4', mimeType: 'video/mp4;codecs=hev1.1.6.L93.B0', ext: 'mp4', label: 'MP4 (H.265/HEVC)' },
  { id: 'vp9-webm', mimeType: 'video/webm;codecs=vp9', ext: 'webm', label: 'WebM (VP9)' },
  { id: 'h264-mp4', mimeType: 'video/mp4;codecs=avc1.42E01E', ext: 'mp4', label: 'MP4 (H.264)' },
  { id: 'h264-mp4', mimeType: 'video/mp4;codecs=avc1.640028', ext: 'mp4', label: 'MP4 (H.264)' },
  { id: 'h264-mp4', mimeType: 'video/mp4', ext: 'mp4', label: 'MP4 (H.264)' },
  { id: 'vp8-webm', mimeType: 'video/webm;codecs=vp8', ext: 'webm', label: 'WebM (VP8)' },
  { id: 'vp8-webm', mimeType: 'video/webm', ext: 'webm', label: 'WebM' },
];

export function detectVideoFormats(): VideoFormat[] {
  if (typeof MediaRecorder === 'undefined' || typeof MediaRecorder.isTypeSupported !== 'function') {
    return [];
  }
  const seen = new Set<string>();
  const out: VideoFormat[] = [];
  for (const cand of VIDEO_CANDIDATES) {
    if (seen.has(cand.id)) continue;
    try {
      if (MediaRecorder.isTypeSupported(cand.mimeType)) {
        seen.add(cand.id);
        out.push(cand);
      }
    } catch {
      /* ignore unsupported probe */
    }
  }
  return out;
}

export function detectVideoFormat(preferredId?: string): VideoFormat | null {
  const all = detectVideoFormats();
  if (!all.length) return null;
  if (preferredId) {
    const match = all.find(f => f.id === preferredId);
    if (match) return match;
  }
  return all[0];
}

export function formatTickTime(tick: number, firstTick: number, rate: number): string {
  const safeRate = Number.isFinite(rate) && rate > 0 ? rate : 1;
  const totalSec = Math.max(0, Math.floor((tick - firstTick) / safeRate));
  const h = Math.floor(totalSec / 3600);
  const m = Math.floor((totalSec % 3600) / 60);
  const s = totalSec % 60;
  return h > 0
    ? `${h}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`
    : `${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
}

export function formatClipFilename(
  roundId: string | number | undefined,
  startTick: number,
  endTick: number,
  ext: string,
): string {
  const safeRound = String(roundId ?? 'clip')
    .replace(/[^A-Za-z0-9._-]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 48) || 'clip';
  return `dmrun-replay-${safeRound}-${Math.trunc(startTick)}-${Math.trunc(endTick)}.${ext}`;
}

export function triggerBlobDownload(blob: Blob, filename: string, doc: Document = document): void {
  const url = URL.createObjectURL(blob);
  const a = doc.createElement('a');
  a.href = url;
  a.download = filename;
  a.style.display = 'none';
  doc.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 30_000);
}

function checkAborted(signal?: AbortSignal): void {
  if (signal?.aborted) {
    throw new DOMException('Export cancelled', 'AbortError');
  }
}

function parseChunkKey(key: string): [number, number, number] {
  const [z, cx, cy] = key.split('/').map(Number);
  return [z, cx, cy];
}

function rowsToIdMap(rows: readonly Atom[]): Map<number, { row: Atom; raw: string }> {
  const map = new Map<number, { row: Atom; raw: string }>();
  for (const row of rows) {
    map.set(row[0], { row, raw: JSON.stringify(row) });
  }
  return map;
}

function diffChunkMaps(
  prev: Map<number, { row: Atom; raw: string }>,
  next: Map<number, { row: Atom; raw: string }>,
  z: number,
  cx: number,
  cy: number,
): ReplayChunk | null {
  if (next.size === 0) {
    return prev.size > 0 ? { z, cx, cy, rows: [] } : null;
  }
  const put: Atom[] = [];
  const del: number[] = [];
  for (const [id, entry] of next) {
    const old = prev.get(id);
    if (!old || old.raw !== entry.raw) {
      put.push(entry.row);
    }
  }
  for (const id of prev.keys()) {
    if (!next.has(id)) del.push(id);
  }
  if (!put.length && !del.length) return null;
  const chunk: ReplayChunk = { z, cx, cy };
  if (put.length) chunk.put = put;
  if (del.length) chunk.del = del;
  return chunk;
}

/**
 * Trim a replay archive into a standalone, compact `.dmrec` file covering `[startTick, endTick]`.
 * Reconstructs exact world state at `startTick` for full-world archives, then emits row-level
 * `put`/`del` delta batches with level-6 deflate and a valid SHA-256 footer.
 */
export async function exportReplayClipDmrec(
  archive: ReplayArchive,
  opts: DmrecExportOptions,
): Promise<Uint8Array> {
  const segs = archive.index.segments;
  if (!segs.length) throw new Error('Empty replay archive');
  const firstArchiveTick = segs[0].start_tick;
  const lastArchiveTick = segs.at(-1)!.end_tick;
  const startTick = Math.max(firstArchiveTick, Math.min(lastArchiveTick, Math.trunc(opts.startTick)));
  const endTick = Math.max(startTick, Math.min(lastArchiveTick, Math.trunc(opts.endTick)));
  const span = Math.max(1, endTick - startTick);
  const pov = !!(archive.flags & FLAG_POV_SINGLE_VIEW);

  checkAborted(opts.signal);
  opts.onProgress?.({ phase: 'preparing', fraction: 0, tick: startTick, startTick, endTick });

  const startKey = archive.keyframe(startTick);
  let endSeg = startKey;
  while (endSeg + 1 < segs.length && segs[endSeg + 1].start_tick <= endTick) endSeg++;

  if (pov) {
    const outBodies: ReplaySegmentBody[] = [];
    const seg0 = await archive.segment(0);
    const sharedAssets = seg0.assets;
    for (let i = startKey; i <= endSeg; i++) {
      checkAborted(opts.signal);
      const body = await archive.segment(i);
      const ticks = body.ticks.filter(t => t.tick <= endTick);
      if (!ticks.length) continue;
      const cloned: ReplaySegmentBody = {
        keyframe: i === startKey ? true : body.keyframe,
        world_time_start: ticks[0].wt,
        ticks,
        ...(i === startKey && sharedAssets ? { assets: sharedAssets } : {}),
      };
      outBodies.push(cloned);
      opts.onProgress?.({
        phase: 'encoding',
        fraction: (i - startKey + 1) / Math.max(1, endSeg - startKey + 1),
        tick: ticks.at(-1)!.tick,
        startTick,
        endTick,
      });
    }
    const header: ReplayArchiveHeader = {
      ...archive.header,
      ended_unix_ms: Date.now(),
    };
    opts.onProgress?.({ phase: 'finalizing', fraction: 0.98, tick: endTick, startTick, endTick });
    return encodeReplay(header, archive.flags, outBodies, true);
  }

  // Full-world reconstruction up to startTick.
  const world = new ReplayWorld(false);
  let startStatpanels: ReplayTick['statpanels'] | undefined;
  let startTickData: ReplayTick | undefined;

  for (let i = startKey; i <= endSeg && segs[i].start_tick <= startTick; i++) {
    checkAborted(opts.signal);
    const body = await archive.segment(i);
    if (body.keyframe) {
      world.seedBase(new Map());
      if (body.from_base) {
        world.seedBase(await archive.baseChunks(i));
      }
    }
    for (const t of body.ticks) {
      if (t.tick > startTick) break;
      world.apply(t);
      if (t.statpanels?.panels?.length) startStatpanels = t.statpanels;
      if (t.tick === startTick) startTickData = t;
    }
    opts.onProgress?.({
      phase: 'preparing',
      fraction: 0.2 * ((i - startKey + 1) / Math.max(1, endSeg - startKey + 1)),
      tick: startTick,
      startTick,
      endTick,
    });
  }

  // Build baseline maps & initial self-contained keyframe at startTick.
  const baseline = new Map<string, Map<number, { row: Atom; raw: string }>>();
  const latest = new Map<string, Map<number, { row: Atom; raw: string }>>();
  const initChunks: ReplayChunk[] = [];
  for (const [key, rows] of world.snapshotChunks()) {
    if (!rows.length) continue;
    const [z, cx, cy] = parseChunkKey(key);
    const idMap = rowsToIdMap(rows);
    baseline.set(key, new Map(idMap));
    latest.set(key, idMap);
    initChunks.push({ z, cx, cy, base: true, rows });
  }
  const initMasters = world.snapshotScreenMasters();
  let lastMobsJson = JSON.stringify(world.mobs);
  const initTick: ReplayTick = {
    tick: startTick,
    wt: world.wt,
    chunks: initChunks,
    mobs: world.mobs,
    ...(initMasters.length ? { screen_masters: initMasters } : {}),
    ...(startStatpanels ? { statpanels: startStatpanels } : {}),
    ...(startTickData?.chat?.length ? { chat: startTickData.chat } : {}),
    ...(startTickData?.sounds?.length ? { sounds: startTickData.sounds } : {}),
    ...(startTickData?.flicks?.length ? { flicks: startTickData.flicks } : {}),
    ...(startTickData?.markers?.length ? { markers: startTickData.markers } : {}),
  };

  const outBodies: ReplaySegmentBody[] = [{
    keyframe: true,
    world_time_start: initTick.wt,
    ticks: [initTick],
  }];

  const DELTA_MAX_TICKS = 30;
  const DELTA_MAX_WT = 150;
  const KEYFRAME_INTERVAL_WT = 1800; // 180s
  let lastKeyWt = initTick.wt;
  let batchTicks: ReplayTick[] = [];
  const flushBatch = () => {
    if (!batchTicks.length) return;
    outBodies.push({
      keyframe: false,
      world_time_start: batchTicks[0].wt,
      ticks: batchTicks,
    });
    batchTicks = [];
  };

  // Walk all ticks in (startTick, endTick] and emit compact diffs.
  for (let i = startKey; i <= endSeg; i++) {
    checkAborted(opts.signal);
    const body = await archive.segment(i);
    if (segs[i].end_tick <= startTick) continue;
    if (body.keyframe && i > startKey && body.ticks[0].tick > startTick) {
      // Re-sync world at source keyframe before continuing to avoid drift.
      world.seedBase(new Map());
      if (body.from_base) {
        world.seedBase(await archive.baseChunks(i));
      }
    }
    for (const t of body.ticks) {
      if (t.tick <= startTick) continue;
      if (t.tick > endTick) break;
      world.apply(t);

      // Update tracked chunks for this tick.
      const touched = new Set<string>();
      for (const c of t.chunks ?? []) {
        touched.add(`${c.z}/${c.cx}/${c.cy}`);
      }
      // If source segment was a keyframe resetting world, include all chunks present in latest/world.
      const worldSnap = body.keyframe && t === body.ticks[0] ? world.snapshotChunks() : null;
      if (worldSnap) {
        for (const k of latest.keys()) touched.add(k);
        for (const k of worldSnap.keys()) touched.add(k);
      }

      const needKeyframe = (t.wt - lastKeyWt) >= KEYFRAME_INTERVAL_WT;
      const mobsJson = JSON.stringify(world.mobs);
      const mobsChanged = mobsJson !== lastMobsJson;

      if (needKeyframe) {
        flushBatch();
        const kfChunks: ReplayChunk[] = [];
        const fullSnap = worldSnap ?? world.snapshotChunks();
        const allKeys = new Set<string>([...baseline.keys(), ...fullSnap.keys()]);
        for (const key of allKeys) {
          const [z, cx, cy] = parseChunkKey(key);
          const curRows = fullSnap.get(key) ?? [];
          const curMap = rowsToIdMap(curRows);
          if (curMap.size > 0) latest.set(key, curMap);
          else latest.delete(key);

          const baseMap = baseline.get(key);
          if (!baseMap) {
            if (curMap.size > 0) {
              baseline.set(key, new Map(curMap));
              kfChunks.push({ z, cx, cy, base: true, rows: curRows });
            }
          } else {
            const diff = diffChunkMaps(baseMap, curMap, z, cx, cy);
            if (diff) kfChunks.push(diff);
          }
        }
        lastMobsJson = mobsJson;
        lastKeyWt = t.wt;
        const kfTick: ReplayTick = {
          tick: t.tick,
          wt: t.wt,
          chunks: kfChunks,
          mobs: world.mobs,
          ...(t.statpanels?.panels?.length ? { statpanels: t.statpanels } : {}),
          ...(t.chat?.length ? { chat: t.chat } : {}),
          ...(t.sounds?.length ? { sounds: t.sounds } : {}),
          ...(t.flicks?.length ? { flicks: t.flicks } : {}),
          ...(t.markers?.length ? { markers: t.markers } : {}),
        };
        outBodies.push({
          keyframe: true,
          from_base: true,
          world_time_start: t.wt,
          ticks: [kfTick],
        });
      } else {
        const deltaChunks: ReplayChunk[] = [];
        const currentWorld = worldSnap ?? (touched.size ? world.snapshotChunks() : null);
        for (const key of touched) {
          const [z, cx, cy] = parseChunkKey(key);
          const curRows = currentWorld?.get(key) ?? [];
          const curMap = rowsToIdMap(curRows);
          const prevMap = latest.get(key);
          if (!baseline.has(key) && curMap.size > 0) {
            baseline.set(key, new Map(curMap));
            latest.set(key, curMap);
            deltaChunks.push({ z, cx, cy, base: true, rows: curRows });
          } else {
            const diff = diffChunkMaps(prevMap ?? new Map(), curMap, z, cx, cy);
            if (curMap.size > 0) latest.set(key, curMap);
            else latest.delete(key);
            if (diff) deltaChunks.push(diff);
          }
        }
        const deltaTick: ReplayTick = {
          tick: t.tick,
          wt: t.wt,
          ...(deltaChunks.length ? { chunks: deltaChunks } : {}),
          ...(mobsChanged ? { mobs: world.mobs } : {}),
          ...(t.statpanels?.panels?.length ? { statpanels: t.statpanels } : {}),
          ...(t.chat?.length ? { chat: t.chat } : {}),
          ...(t.sounds?.length ? { sounds: t.sounds } : {}),
          ...(t.flicks?.length ? { flicks: t.flicks } : {}),
          ...(t.markers?.length ? { markers: t.markers } : {}),
        };
        if (mobsChanged) lastMobsJson = mobsJson;
        batchTicks.push(deltaTick);
        if (
          batchTicks.length >= DELTA_MAX_TICKS
          || (deltaTick.wt - batchTicks[0].wt) >= DELTA_MAX_WT
        ) {
          flushBatch();
        }
      }

      opts.onProgress?.({
        phase: 'encoding',
        fraction: 0.2 + 0.75 * ((t.tick - startTick) / span),
        tick: t.tick,
        startTick,
        endTick,
      });
    }
  }
  flushBatch();
  checkAborted(opts.signal);

  const clipDurationMs = Math.max(
    0,
    Math.round(((outBodies.at(-1)!.ticks.at(-1)!.wt - initTick.wt) * 100)),
  );
  const clipHeader: ReplayArchiveHeader = {
    ...archive.header,
    started_unix_ms: archive.header.started_unix_ms,
    ended_unix_ms: archive.header.started_unix_ms + clipDurationMs,
  };
  opts.onProgress?.({ phase: 'finalizing', fraction: 0.97, tick: endTick, startTick, endTick });
  return encodeReplay(clipHeader, archive.flags, outBodies, true);
}

function nextAnimationFrame(): Promise<number> {
  return new Promise(resolve => requestAnimationFrame(resolve));
}

function sleepMs(ms: number): Promise<void> {
  return new Promise(resolve => setTimeout(resolve, ms));
}

function drawWatermark(
  ctx: CanvasRenderingContext2D,
  width: number,
  player: ReplayPlayer,
  tick: number,
): void {
  const s = player.state;
  const timeStr = formatTickTime(tick, s.first, player.rate);
  const parts = [`${timeStr}`, `#${tick}`];
  if (!s.pov) {
    const followed = s.follow != null ? s.mobs.find(m => m.id === s.follow) : undefined;
    if (followed?.name) parts.push(followed.name);
    if (typeof s.x === 'number' && typeof s.y === 'number') {
      parts.push(`${Math.trunc(s.x)},${Math.trunc(s.y)} Z${s.z}`);
    }
  }
  const text = parts.join(' · ');
  const fontSize = Math.max(12, Math.min(18, Math.round(width / 56)));
  ctx.save();
  ctx.font = `600 ${fontSize}px system-ui, -apple-system, sans-serif`;
  ctx.textBaseline = 'middle';
  const metrics = ctx.measureText(text);
  const padX = 10;
  const padY = 6;
  const boxW = Math.ceil(metrics.width + padX * 2);
  const boxH = fontSize + padY * 2;
  const x = Math.max(8, width - boxW - 12);
  const y = 12;
  ctx.fillStyle = 'rgba(11, 14, 20, 0.72)';
  ctx.beginPath();
  ctx.roundRect(x, y, boxW, boxH, 8);
  ctx.fill();
  ctx.strokeStyle = 'rgba(234, 183, 120, 0.45)';
  ctx.lineWidth = 1;
  ctx.stroke();
  ctx.fillStyle = '#f6f0e5';
  ctx.fillText(text, x + padX, y + boxH / 2 + 0.5);
  ctx.restore();
}

/**
 * Record a replay clip `[startTick, endTick]` directly from the live renderer canvas
 * into an MP4 (H.264) or WebM (VP9/VP8) video blob via MediaRecorder.
 * Pre-fetches segments first so recording runs smoothly without network stalls.
 */
export async function exportReplayClipVideo(params: {
  player: ReplayPlayer;
  getCanvas: () => HTMLCanvasElement;
  setRenderHook: (fn: ((canvas: HTMLCanvasElement) => void) | undefined) => void;
  forceRedraw?: () => void;
  options: VideoExportOptions;
}): Promise<VideoExportResult> {
  const format = detectVideoFormat(params.options.formatId);
  if (!format) {
    throw new Error('MediaRecorder video export is not supported in this browser');
  }
  const { player, getCanvas, setRenderHook, forceRedraw, options } = params;
  const archive = player.archive;
  const segs = archive.index.segments;
  const startTick = Math.max(player.state.first, Math.min(player.state.last, Math.trunc(options.startTick)));
  const endTick = Math.max(startTick, Math.min(player.state.last, Math.trunc(options.endTick)));
  const span = Math.max(1, endTick - startTick);
  const speed = Math.max(0.25, Math.min(8, options.speed || 1));
  const fps = Math.max(15, Math.min(60, Math.round(options.fps || 30)));
  const bitrate = Math.max(1, Math.min(40, options.bitrateMbps || 8)) * 1_000_000;

  const prevSpeed = player.state.speed;
  const prevPlaying = player.state.playing;
  player.state.playing = false;

  // Phase 1: Pre-fetch all required segments + base chunks so recording never stalls on network IO.
  const startKey = archive.keyframe(startTick);
  let endSeg = startKey;
  while (endSeg + 1 < segs.length && segs[endSeg + 1].start_tick <= endTick) endSeg++;
  const totalPreload = endSeg - startKey + 1;
  options.onProgress?.({ phase: 'preparing', fraction: 0, tick: startTick, startTick, endTick });
  for (let i = startKey; i <= endSeg; i++) {
    checkAborted(options.signal);
    const body = await archive.segment(i);
    if (body.keyframe && body.from_base && !(archive.flags & FLAG_POV_SINGLE_VIEW)) {
      await archive.baseChunks(i);
    }
    options.onProgress?.({
      phase: 'preparing',
      fraction: (i - startKey + 1) / Math.max(1, totalPreload),
      tick: startTick,
      startTick,
      endTick,
    });
  }

  // Seek to startTick and let renderer draw & upload sprites.
  checkAborted(options.signal);
  await player.seek(startTick);
  forceRedraw?.();
  await nextAnimationFrame();
  await nextAnimationFrame();

  const initialCanvas = getCanvas();
  // Even dimensions required by H.264 / avc1 hardware encoders.
  const width = Math.max(2, (initialCanvas.width || 640) & ~1);
  const height = Math.max(2, (initialCanvas.height || 640) & ~1);
  const recordCanvas = document.createElement('canvas');
  recordCanvas.width = width;
  recordCanvas.height = height;
  const rctx = recordCanvas.getContext('2d', { alpha: false });
  if (!rctx) throw new Error('Failed to create 2D recording canvas');
  rctx.imageSmoothingEnabled = false;

  const blit = (src: HTMLCanvasElement) => {
    if (src.width <= 0 || src.height <= 0) return;
    rctx.fillStyle = '#000';
    rctx.fillRect(0, 0, width, height);
    rctx.drawImage(src, 0, 0, width, height);
    if (options.watermark) {
      drawWatermark(rctx, width, player, player.state.tick);
    }
  };

  let stream: MediaStream | undefined;
  let recorder: MediaRecorder | undefined;
  const chunks: BlobPart[] = [];
  const startedAt = performance.now();

  try {
    setRenderHook(blit);
    forceRedraw?.();
    await nextAnimationFrame();
    await nextAnimationFrame();
    // Fallback initial blit if frame was stationary (2D canvas).
    try { blit(getCanvas()); } catch { /* WebGL cleared buffer already blitted by render hook */ }

    stream = recordCanvas.captureStream(fps);
    recorder = new MediaRecorder(stream, {
      mimeType: format.mimeType,
      videoBitsPerSecond: bitrate,
    });
    const stopped = new Promise<void>((resolve, reject) => {
      recorder!.ondataavailable = (ev) => {
        if (ev.data && ev.data.size > 0) chunks.push(ev.data);
      };
      recorder!.onerror = (ev) => {
        const err = (ev as Event & { error?: Error }).error;
        reject(err ?? new Error('MediaRecorder failed'));
      };
      recorder!.onstop = () => resolve();
    });

    recorder.start(250);
    player.state.speed = speed;

    let lastStamp = await nextAnimationFrame();
    let fraction = 0;

    while (player.state.tick < endTick) {
      checkAborted(options.signal);
      const stamp = await nextAnimationFrame();
      const dt = Math.min(100, Math.max(0, stamp - lastStamp));
      lastStamp = stamp;
      fraction += dt * speed * player.rate / 1000;
      const steps = Math.min(Math.floor(fraction), endTick - player.state.tick);
      if (steps >= 1) {
        fraction -= steps;
        await player.seek(player.state.tick + steps, true);
      }
      options.onProgress?.({
        phase: 'recording',
        fraction: Math.min(0.99, (player.state.tick - startTick) / span),
        tick: player.state.tick,
        startTick,
        endTick,
      });
    }

    // Hold final frame briefly so MediaRecorder flushes the last GOP frame.
    forceRedraw?.();
    await nextAnimationFrame();
    await sleepMs(140);
    checkAborted(options.signal);

    options.onProgress?.({ phase: 'finalizing', fraction: 1, tick: endTick, startTick, endTick });
    if (recorder.state !== 'inactive') {
      recorder.stop();
    }
    await stopped;

    const blob = new Blob(chunks, { type: format.mimeType });
    return {
      blob,
      ext: format.ext,
      mimeType: format.mimeType,
      durationMs: Math.max(0, Math.round(performance.now() - startedAt)),
    };
  } finally {
    setRenderHook(undefined);
    if (recorder && recorder.state !== 'inactive') {
      try { recorder.stop(); } catch { /* ignore */ }
    }
    if (stream) {
      for (const track of stream.getTracks()) track.stop();
    }
    player.state.speed = prevSpeed;
    player.state.playing = false;
    void prevPlaying;
  }
}
