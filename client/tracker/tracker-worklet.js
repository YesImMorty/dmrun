/*!
 * Streaming libopenmpt tracker voice for dmrun.
 *
 * libopenmpt is compiled to WASM by chiptune3 (MIT; libopenmpt BSD-3-Clause).
 * The module is served by the game server from node_modules at
 * /vendor/tracker/libopenmpt.worklet.js. This processor asks libopenmpt for
 * one render quantum at a time, so MOD/XM/S3M/IT/OXM keep their internal
 * pattern loops and full length instead of being flattened into one PCM buffer.
 * This build includes Vorbis sample support, which OXM files need.
 *
 * Rate is a resampling factor applied on top of libopenmpt's output, matching
 * BYOND's `frequency` semantics for ordinary decoded audio. Volume, pan,
 * channel, wait, repeat and seek are owned by the main thread/sound.ts; this
 * processor renders, seeks, loops, honors a true pause, and reports the end.
 */
import libopenmptFactory from '../vendor/tracker/libopenmpt.worklet.js';

// Source frames kept between render quanta (one quantum * max rate + slack).
const FRAMES = 4096;
const CAPACITY = 8192;

const clampRate = (value) => {
  const v = Number(value);
  return Number.isFinite(v) ? Math.max(0.05, Math.min(16, v)) : 1;
};

const libPromise = libopenmptFactory();
libPromise.catch(() => { /* reported when a voice loads */ });

class TrackerProcessor extends AudioWorkletProcessor {
  constructor() {
    super();
    this.port.onmessage = (event) => this.handle(event.data);
    this.lib = null;
    this.libError = null;
    libPromise.then(
      (lib) => { this.lib = lib; },
      (error) => { this.libError = error instanceof Error ? error.message : String(error); },
    );
    this.module = 0;
    this.leftPtr = 0;
    this.rightPtr = 0;
    this.left = new Float32Array(CAPACITY);
    this.right = new Float32Array(CAPACITY);
    this.readLength = 0;
    this.readPosition = 0;
    this.fraction = 0;
    this.rate = 1;
    this.loop = false;
    this.running = false;
    this.paused = false;
    this.ready = false;
    this.loading = false;
    this.stopped = false;
    this.ended = false;
    this.streamEnded = false;
    this.endedPosted = false;
    this.duration = 0;
  }

  handle(message) {
    if (!message) return;
    if (message.type === 'load') {
      void this.load(message.bytes, message.loop);
      return;
    }
    if (message.type === 'stop') {
      this.destroy();
      return;
    }
    if (!this.module) return;
    switch (message.type) {
      case 'start':
        this.running = true;
        break;
      case 'seek':
        this.seek(Number(message.value) || 0);
        break;
      case 'rate':
        this.rate = clampRate(message.value);
        break;
      case 'pause':
        this.paused = !!message.value;
        break;
      case 'loop':
        this.setLoop(!!message.value);
        break;
    }
  }

  async load(bytes, loop) {
    if (this.stopped || this.loading || this.module) return;
    this.loading = true;
    this.loop = !!loop;
    // AudioWorkletGlobalScope has no timers; await the module promise directly.
    try {
      this.lib = await libPromise;
    } catch (error) {
      this.loading = false;
      if (!this.stopped) {
        this.port.postMessage({ type: 'error', message: error instanceof Error ? error.message : String(error) });
      }
      return;
    }
    if (this.stopped) return;
    if (!this.lib) {
      this.loading = false;
      this.port.postMessage({ type: 'error', message: this.libError || 'libopenmpt failed to initialize' });
      return;
    }
    const lib = this.lib;
    let data;
    try {
      data = bytes instanceof ArrayBuffer ? new Uint8Array(bytes) : new Uint8Array(bytes.buffer ?? bytes);
    } catch {
      this.loading = false;
      this.port.postMessage({ type: 'error', message: 'invalid module bytes' });
      return;
    }
    const ptr = lib._malloc(data.byteLength);
    lib.HEAPU8.set(data, ptr);
    const errorPtr = lib._malloc(4);
    new Int32Array(lib.HEAPU8.buffer, errorPtr, 1)[0] = 0;
    const module = lib._openmpt_module_create_from_memory(ptr, data.byteLength, 0, 0, 0, 0, errorPtr);
    const errorCode = new Int32Array(lib.HEAPU8.buffer, errorPtr, 1)[0];
    lib._free(ptr);
    lib._free(errorPtr);
    if (!module) {
      this.loading = false;
      this.port.postMessage({
        type: 'error',
        message: errorCode ? `libopenmpt error ${errorCode}` : 'libopenmpt could not load the module',
      });
      return;
    }
    this.module = module;
    this.duration = lib._openmpt_module_get_duration_seconds(module) || 0;
    this.leftPtr = lib._malloc(FRAMES * 4);
    this.rightPtr = lib._malloc(FRAMES * 4);
    this.ready = true;
    this.loading = false;
    lib._openmpt_module_set_repeat_count(module, this.loop ? -1 : 0);
    this.port.postMessage({ type: 'ready', duration: this.duration });
  }

  setLoop(loop) {
    this.loop = loop;
    if (this.module && this.lib) this.lib._openmpt_module_set_repeat_count(this.module, loop ? -1 : 0);
    // Re-enabling looping after the song stopped restarts it from libopenmpt's
    // own restart position instead of staying silent.
    if (loop && this.ended) {
      this.ended = false;
      this.endedPosted = false;
      this.seek(0);
    }
  }

  seek(seconds) {
    if (!this.module || !this.lib) return;
    let position = Math.max(0, seconds);
    if (this.duration > 0) position %= this.duration;
    this.lib._openmpt_module_set_position_seconds(this.module, position);
    this.readLength = 0;
    this.readPosition = 0;
    this.fraction = 0;
    this.ended = false;
    this.streamEnded = false;
    this.endedPosted = false;
  }

  /** Compact consumed source frames and let libopenmpt produce more. */
  refill() {
    if (!this.ready || this.streamEnded) return false;
    if (this.readPosition > 0) {
      const rest = this.readLength - this.readPosition;
      if (rest > 0) {
        this.left.copyWithin(0, this.readPosition, this.readLength);
        this.right.copyWithin(0, this.readPosition, this.readLength);
      }
      this.readLength = Math.max(0, rest);
      this.readPosition = 0;
    }
    if (this.readLength >= CAPACITY) return false;
    const want = Math.min(FRAMES, CAPACITY - this.readLength);
    const n = this.lib._openmpt_module_read_float_stereo(
      this.module, sampleRate, want, this.leftPtr, this.rightPtr,
    );
    if (n <= 0) {
      this.streamEnded = true;
      return false;
    }
    const heap = this.lib.HEAPF32;
    const l = this.leftPtr >> 2;
    const r = this.rightPtr >> 2;
    this.left.set(heap.subarray(l, l + n), this.readLength);
    this.right.set(heap.subarray(r, r + n), this.readLength);
    this.readLength += n;
    return true;
  }

  process(_inputs, outputs) {
    const left = outputs[0][0];
    const right = outputs[0][1] ?? left;
    if (this.stopped) {
      left.fill(0);
      right.fill(0);
      return false;
    }
    if (!this.running || !this.ready || this.paused) {
      left.fill(0);
      right.fill(0);
      return true;
    }
    const frames = left.length;
    // One interpolation step needs the next source frame, hence +2.
    const needed = frames * this.rate + 2;
    while (!this.streamEnded && this.readLength - this.readPosition < needed) {
      if (!this.refill()) break;
    }
    for (let i = 0; i < frames; i++) {
      const at = this.readPosition + this.fraction + i * this.rate;
      const index = Math.floor(at);
      if (index + 1 < this.readLength) {
        const frac = at - index;
        left[i] = this.left[index] * (1 - frac) + this.left[index + 1] * frac;
        right[i] = this.right[index] * (1 - frac) + this.right[index + 1] * frac;
      } else if (index < this.readLength) {
        left[i] = this.left[index];
        right[i] = this.right[index];
      } else {
        left[i] = 0;
        right[i] = 0;
      }
    }
    const advanced = this.fraction + frames * this.rate;
    const whole = Math.floor(advanced);
    this.fraction = advanced - whole;
    this.readPosition += whole;
    // Play out what libopenmpt already produced before reporting the end.
    if (this.streamEnded && !this.ended && this.readPosition >= this.readLength) {
      this.ended = true;
      if (!this.endedPosted) {
        this.endedPosted = true;
        this.port.postMessage({ type: 'ended' });
      }
    }
    return true;
  }

  destroy() {
    if (this.stopped) return;
    this.stopped = true;
    this.ready = false;
    if (this.lib && this.module) this.lib._openmpt_module_destroy(this.module);
    this.module = 0;
    if (this.lib) {
      if (this.leftPtr) this.lib._free(this.leftPtr);
      if (this.rightPtr) this.lib._free(this.rightPtr);
    }
    this.leftPtr = 0;
    this.rightPtr = 0;
  }
}

registerProcessor('dmrun-tracker', TrackerProcessor);
