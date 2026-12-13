import { serverPath } from './server-path.js';
/*!
 * Streaming tracker playback for the browser client: libopenmpt compiled to a
 * single-file WASM module by chiptune3, driven from an AudioWorklet so
 * MOD/XM/S3M/IT/OXM play as they are meant to (internal pattern loops intact,
 * arbitrary length, seek/rate/loop without pre-rendering the song). The build
 * includes Vorbis sample decoding for OXM.
 * The game server serves node_modules/chiptune3 at /vendor/tracker/ and this
 * worklet at /tracker/; nothing is fetched from a CDN.
 *
 * libopenmpt:
 * Copyright (c) 2004-2026, OpenMPT Project Developers and Contributors
 * Copyright (c) 1997-2003, Olivier Lapicque
 * All rights reserved.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions are met:
 *     * Redistributions of source code must retain the above copyright
 *       notice, this list of conditions and the following disclaimer.
 *     * Redistributions in binary form must reproduce the above copyright
 *       notice, this list of conditions and the following disclaimer in the
 *       documentation and/or other materials provided with the distribution.
 *     * Neither the name of the OpenMPT project nor the names of its
 *       contributors may be used to endorse or promote products derived from
 *       this software without specific prior written permission.
 *
 * THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
 * AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
 * IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
 * ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE
 * LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
 * CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
 * SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
 * INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
 * CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
 * ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE
 * POSSIBILITY OF SUCH DAMAGE.
 *
 * chiptune3:
 * Copyright © 2013-2024 The chiptune2.js and chiptune3 contributers.
 *
 * Permission is hereby granted, free of charge, to any person obtaining a copy
 * of this software and associated documentation files (the "Software"), to deal
 * in the Software without restriction, including without limitation the rights
 * to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
 * copies of the Software, and to permit persons to whom the Software is
 * furnished to do so, subject to the following conditions:
 *
 * The above copyright notice and this permission notice shall be included in
 * all copies or substantial portions of the Software.
 *
 * THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
 * IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
 * FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
 * AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
 * LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
 * OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
 * SOFTWARE.
 */

/** One streaming tracker voice. PCM is produced in the worklet on demand. */
export interface TrackerVoice {
  readonly node: AudioWorkletNode;
  /** Module length from libopenmpt, in seconds at rate 1. */
  duration: number;
  onended: (() => void) | null;
  onerror: ((message: string) => void) | null;
  setRate(rate: number): void;
  setLoop(loop: boolean): void;
  seek(seconds: number): void;
  start(): void;
  stop(): void;
}

const worklets = new WeakMap<BaseAudioContext, Promise<void>>();
const TRACKER_TIMEOUT_MS = 8000;

function withTimeout<T>(task: Promise<T>, message: string, timeoutMs: number): Promise<T> {
  let timer: ReturnType<typeof setTimeout>;
  const timeout = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(new Error(message)), timeoutMs);
  });
  return Promise.race([task, timeout]).finally(() => clearTimeout(timer));
}

/** Load the worklet (and its WASM module) once per audio context. */
export function loadTrackerWorklet(ctx: BaseAudioContext, timeoutMs = TRACKER_TIMEOUT_MS): Promise<void> {
  let ready = worklets.get(ctx);
  if (!ready) {
    if (!ctx.audioWorklet) return Promise.reject(new Error('AudioWorklet is unavailable (HTTPS or localhost required)'));
    ready = Promise.resolve().then(() => ctx.audioWorklet.addModule(serverPath('/tracker/tracker-worklet.js'))).catch((error) => {
      worklets.delete(ctx);
      throw error;
    });
    worklets.set(ctx, ready);
  }
  // Keep the underlying registration so a late success can still be reused.
  return withTimeout(ready, 'AudioWorklet initialization timed out', timeoutMs);
}

interface ReadyMessage { type: 'ready'; duration: number }
interface ErrorMessage { type: 'error'; message?: string }
interface EndedMessage { type: 'ended' }

/** Wait for libopenmpt to accept the module and report its duration. */
export async function openTracker(
  ctx: BaseAudioContext, data: ArrayBuffer, loop: boolean, timeoutMs = TRACKER_TIMEOUT_MS,
): Promise<TrackerVoice> {
  const node = new AudioWorkletNode(ctx, 'dmrun-tracker', {
    numberOfInputs: 0,
    numberOfOutputs: 1,
    outputChannelCount: [2],
  });
  let resolveReady!: () => void;
  let rejectReady!: (error: Error) => void;
  let pending = true;
  let stopped = false;
  const ready = new Promise<void>((resolve, reject) => {
    resolveReady = resolve;
    rejectReady = reject;
  });
  const voice: TrackerVoice = {
    node,
    duration: 0,
    onended: null,
    onerror: null,
    setRate: (rate) => node.port.postMessage({ type: 'rate', value: rate }),
    setLoop: (value) => node.port.postMessage({ type: 'loop', value }),
    seek: (seconds) => node.port.postMessage({ type: 'seek', value: seconds }),
    start: () => node.port.postMessage({ type: 'start' }),
    stop: () => {
      if (stopped) return;
      stopped = true;
      node.port.onmessage = null;
      node.port.onmessageerror = null;
      node.onprocessorerror = null;
      node.port.postMessage({ type: 'stop' });
      node.disconnect();
    },
  };
  const fail = (message: string) => {
    if (pending) {
      pending = false;
      rejectReady(new Error(message));
    } else {
      voice.onerror?.(message);
    }
  };
  node.onprocessorerror = () => fail('The tracker audio processor failed');
  node.port.onmessageerror = () => fail('The tracker audio processor sent an unreadable message');
  node.port.onmessage = (e: MessageEvent) => {
    const m = e.data as ReadyMessage | ErrorMessage | EndedMessage;
    if (m.type === 'ready') {
      if (!pending) return;
      pending = false;
      voice.duration = Number(m.duration) || 0;
      resolveReady();
    } else if (m.type === 'error') {
      fail(m.message || 'libopenmpt could not load the module');
    } else if (m.type === 'ended') {
      voice.onended?.();
    }
  };
  try {
    // Structured clone leaves the cached bytes available for other voices.
    node.port.postMessage({ type: 'load', bytes: data, loop });
    await withTimeout(ready, 'Tracker decoding timed out', timeoutMs);
    return voice;
  } catch (error) {
    voice.stop();
    throw error;
  }
}
