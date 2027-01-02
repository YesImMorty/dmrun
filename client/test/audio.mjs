import assert from 'node:assert/strict';
import { setImmediate as nextTurn } from 'node:timers/promises';
import { test } from 'node:test';
import { airAbsorptionCutoff, audioAcceptHeader, classifySound, loadMixerSettings, mixerGains, saveMixerSettings, SoundPlayer } from '../dist/sound.js';
import { loadTrackerWorklet, openTracker } from '../dist/tracker.js';

function mockGlobal(t, name, value) {
  const original = Object.getOwnPropertyDescriptor(globalThis, name);
  Object.defineProperty(globalThis, name, { configurable: true, writable: true, value });
  t.after(() => {
    if (original) Object.defineProperty(globalThis, name, original);
    else delete globalThis[name];
  });
}

test('mixer preferences round-trip and gain math preserves independent buses', () => {
  const data = new Map();
  const storage = { getItem: (key) => data.get(key), setItem: (key, value) => data.set(key, value) };
  const defaults = { background: 'duck', airAbsorption: true, smoothGain: true };
  assert.deepEqual(loadMixerSettings(storage), { ...defaults, master: 1, music: 1, sfx: 1, ambience: 1, muted: false });
  storage.setItem('dmrun-settings.audio', '{"master":0.5,"music":0.4,"sfx":0.8,"muted":true}');
  assert.deepEqual(loadMixerSettings(storage), { ...defaults, master: .5, music: .4, sfx: .8, ambience: 1, muted: true });
  const settings = { master: 0.5, music: 0.4, sfx: 0.8, ambience: .25, muted: false,
    background: 'mute', airAbsorption: false, smoothGain: false };
  saveMixerSettings(settings, storage);
  assert.deepEqual(loadMixerSettings(storage), settings);
  const gains = mixerGains(settings);
  assert.equal(gains.master * gains.music, 0.2);
  assert.equal(gains.master * gains.sfx, 0.4);
  assert.deepEqual(mixerGains({ ...settings, muted: true }), { master: 0, music: .4, sfx: .8, ambience: .25 });
  assert.deepEqual(saveMixerSettings({ master: 3, music: -1, sfx: NaN, ambience: -2, muted: 'true' }, storage),
    { ...defaults, master: 1, music: 0, sfx: 1, ambience: 0, muted: false });
  storage.setItem('dmrun-settings.audio', 'invalid');
  assert.equal(loadMixerSettings(storage).master, 1);
});

test('trackers and known music channels route to music, looped effects to SFX', () => {
  for (const ext of ['MOD', 'xm', 's3m', 'it', 'oxm']) {
    assert.equal(classifySound({ file: `music.v2/track.${ext}?v=123#fragment`, channel: 8 }), 'music');
  }
  for (const channel of [1, 1024]) assert.equal(classifySound({ file: 'lobby.ogg', channel }), 'music');
  assert.equal(classifySound({ file: 'music.mod/ambient.ogg', repeat: 1 }), 'music');
  assert.equal(classifySound({ file: 'ambient.ogg', channel: 12 }, new Set([12])), 'music');
  assert.equal(classifySound({ file: 'ambient.ogg', channel: 1 }, new Set([12])), 'ambience');
});

class Node {
  output = null;
  connect(node) { this.output = node; return node; }
  disconnect() { this.output = null; }
}
class Param {
  events = [];
  constructor(value) { this.value = value; }
  cancelScheduledValues(now) { this.events.push(['cancel', now]); }
  setTargetAtTime(value, now, tc) {
    this.events.push(['target', value, now, tc]);
    this.value = value;
  }
  setValueAtTime(value, now) {
    this.events.push(['value', value, now]);
    this.value = value;
  }
}
class Gain extends Node {
  gain = new Param(1);
}
class Stereo extends Node {
  pan = { value: 0 };
}
class Source extends Node {
  playbackRate = { value: 1 };
  start() {}
  stop(when = 0) { this.stopped = true; this.stopTime = when; }
}
class Panner extends Node {
  positionX = new Param(0);
  positionY = new Param(0);
  positionZ = new Param(0);
}
class Lowpass extends Node {
  frequency = new Param(350);
  Q = new Param(1);
}
class Context {
  constructor() { Context.last = this; }
  gains = [];
  sources = [];
  filters = [];
  sampleRate = 48000;
  currentTime = 0;
  state = 'running';
  destination = new Node();
  createGain() { const gain = new Gain(); this.gains.push(gain); return gain; }
  createStereoPanner() { return new Stereo(); }
  createPanner() { return new Panner(); }
  createBiquadFilter() { const node = new Lowpass(); this.filters.push(node); return node; }
  createBufferSource() { const source = new Source(); this.sources.push(source); return source; }
  createBuffer(channels, length, sampleRate) {
    const data = Array.from({ length: channels }, () => new Float32Array(length));
    return {
      numberOfChannels: channels,
      length,
      sampleRate,
      duration: length / sampleRate,
      getChannelData: (c) => data[c],
    };
  }
  async decodeAudioData() { return { duration: 10, sampleRate: 48000 }; }
}

class Worklet extends Node {
  port = {
    postMessage: (message) => {
      if (message.type === 'load') {
        Worklet.last = this;
        this.loaded = true;
        if (Worklet.response) queueMicrotask(() => this.port.onmessage?.({ data: Worklet.response }));
      } else if (message.type === 'stop') this.stopped = true;
    },
  };
}
Worklet.response = null;

function fakeAudio(t, ContextClass = Context) {
  mockGlobal(t, 'AudioContext', ContextClass);
  mockGlobal(t, 'StereoPannerNode', Stereo);
  mockGlobal(t, 'AudioWorkletNode', Worklet);
  t.mock.method(globalThis, 'fetch', async () => new Response(new Uint8Array([1])));
  Worklet.last = null;
  Worklet.response = null;
}

async function until(predicate) {
  for (let step = 0; step < 50; step++) {
    if (predicate()) return;
    await nextTurn();
  }
  assert.fail('Audio state did not settle');
}

test('changing mixer gains or routing leaves DM volume, position, pause and SoundQuery independent', async (t) => {
  fakeAudio(t);
  const player = new SoundPlayer((file) => file);
  player.setMixer({ master: 0.5, music: 0.4, sfx: 0.25 });
  player.play({ file: 'music.ogg', channel: 1, volume: 60 });
  player.play({ file: 'beep.wav', channel: 3, volume: 80 });
  await until(() => player.query().length === 2);
  const ctx = Context.last;
  const [master, music, sfx] = ctx.gains;
  const [musicCue, sfxCue] = ctx.sources.map((source) => source.output);
  assert.equal(music.output, master);
  assert.equal(sfx.output, master);
  assert.equal(master.output, ctx.destination);
  assert.equal(musicCue.output.output, music);
  assert.equal(sfxCue.output.output, sfx);
  assert.equal(musicCue.gain.value, 0.6);
  assert.equal(sfxCue.gain.value, 0.8);

  ctx.currentTime = 2;
  const before = player.query();
  player.setMixer({ muted: true });
  player.setChannelBus(3, 'music');
  assert.equal(master.gain.value, 0);
  assert.equal(music.gain.value, 0.4);
  assert.equal(sfx.gain.value, 0.25);
  assert.equal(sfxCue.output.output, music);
  assert.deepEqual(player.query(), before);
  player.setChannelBus(3, null);
  assert.equal(sfxCue.output.output, sfx);

  player.play({ file: '', channel: 1, status: 16 | 2 });
  player.play({ file: '', channel: 3, status: 16, volume: 35 });
  player.setVolume(0.7);
  player.setMixer({ muted: false });
  assert.equal(master.gain.value, 0.7);
  assert.equal(musicCue.gain.value, 0);
  assert.equal(sfxCue.gain.value, 0.35);
  ctx.currentTime = 4;
  assert.equal(player.query().find((state) => state.channel === 1).offset, 2);
  assert.equal(player.query().find((state) => state.channel === 1).status, 2);
  assert.equal(player.query().find((state) => state.channel === 3).offset, 4);
});

test('ambience has its own live gain and keeps DM sound state through mute and rerouting', async t => {
  fakeAudio(t);
  const player = new SoundPlayer(file => file);
  for (const channel of [1018, 1017, 1012]) {
    assert.equal(classifySound({ file: 'tone.ogg', channel }), 'ambience');
  }
  assert.equal(classifySound({ file: 'sound/ambience/quiet.ogg' }), 'ambience');
  assert.equal(classifySound({ file: 'ambient.ogg', channel: 12 }, undefined, new Set([12])), 'ambience');
  assert.equal(classifySound({ file: 'sound/effects/airlock.ogg', repeat: 1 }), 'sfx');
  player.setMixer({ master: .5, music: .4, sfx: .25, ambience: .15 });
  player.play({ file: 'tone.ogg', channel: 1018, volume: 60, repeat: 1 });
  await until(() => player.query().length === 1);
  const [master, music, sfx, ambience, voice] = Context.last.gains;
  const original = player.query();
  assert.equal(voice.output.output, ambience);
  assert.deepEqual([master, music, sfx, ambience].map(node => node.gain.value), [.5, .4, .25, .15]);
  player.setMixer({ ambience: .9, muted: true });
  assert.deepEqual([master, music, sfx, ambience].map(node => node.gain.value), [0, .4, .25, .9]);
  player.setChannelBus(1018, 'sfx');
  assert.equal(voice.output.output, sfx);
  player.setChannelBus(1018, null);
  assert.equal(voice.output.output, ambience);
  player.setMixer({ muted: false });
  assert.equal(master.gain.value, .5);
  assert.equal(voice.gain.value, .6);
  assert.deepEqual(player.query(), original);
});

test('unsupported AudioWorklet lets wait cues start and reports the failure', async (t) => {
  fakeAudio(t);
  const failures = [];
  const player = new SoundPlayer((file) => file, { onDiagnostic: (failure) => failures.push(failure) });
  player.play({ file: 'no-worklet.mod', channel: 6 });
  player.play({ file: 'next.wav', channel: 6, wait: 1 });
  await until(() => player.query()[0]?.file === 'next.wav');
  assert.equal(failures.length, 1);
  assert.equal(failures[0].phase, 'tracker-start');
  assert.match(failures[0].error.message, /AudioWorklet is unavailable/);
});

class WorkletContext extends Context {
  audioWorklet = { addModule: async () => {} };
}

test('tracker initialization and missing decoder replies have bounded deadlines', async (t) => {
  fakeAudio(t, WorkletContext);
  const blocked = { audioWorklet: { addModule: () => new Promise(() => {}) } };
  await assert.rejects(loadTrackerWorklet(blocked, 5), /initialization timed out/);
  const ctx = new WorkletContext();
  await loadTrackerWorklet(ctx);
  await assert.rejects(openTracker(ctx, new ArrayBuffer(1), false, 5), /decoding timed out/);
  assert.equal(Worklet.last.stopped, true);
});

test('tracker decode errors advance through all queued wait cues', async (t) => {
  fakeAudio(t, WorkletContext);
  Worklet.response = { type: 'error', message: 'bad module' };
  const failures = [];
  const player = new SoundPlayer((file) => file, { onDiagnostic: (failure) => failures.push(failure) });
  player.play({ file: 'first.mod', channel: 8 });
  player.play({ file: 'second.it', channel: 8, wait: 1 });
  player.play({ file: 'next.wav', channel: 8, wait: 1 });
  await until(() => player.query()[0]?.file === 'next.wav');
  assert.deepEqual(failures.map((failure) => [failure.file, failure.phase, failure.error.message]),
    [['first.mod', 'tracker-start', 'bad module'], ['second.it', 'tracker-start', 'bad module']]);
});

test('tracker runtime processor failures release the voice and advance its queue', async (t) => {
  fakeAudio(t, WorkletContext);
  Worklet.response = { type: 'ready', duration: 25 };
  const failures = [];
  const player = new SoundPlayer((file) => file, { onDiagnostic: (failure) => failures.push(failure) });
  player.play({ file: 'playing.xm', channel: 9 });
  player.play({ file: 'waiting.wav', channel: 9, wait: 1 });
  await until(() => player.query()[0]?.file === 'playing.xm');
  const voice = Worklet.last;
  assert.equal(voice.output.output.output, Context.last.gains[1]);
  voice.onprocessorerror();
  await until(() => player.query()[0]?.file === 'waiting.wav');
  assert.equal(voice.stopped, true);
  assert.equal(failures[0].phase, 'tracker-playback');
});

test('slider, mute and SOUND_UPDATE gains ramp and replaced or stopped voices fade before disconnecting', async t => {
  fakeAudio(t);
  const player = new SoundPlayer(file => file);
  player.play({ file: 'old.ogg', channel: 4, volume: 100 });
  await until(() => player.query().length === 1);
  const ctx = Context.last;
  const [source] = ctx.sources;
  const gain = source.output.gain;
  assert.deepEqual(gain.events.at(-1), ['target', 1, 0, .003]);

  ctx.currentTime = 1;
  player.setVolume(.6);
  assert.deepEqual(ctx.gains[0].gain.events.slice(-2), [['cancel', 1], ['target', .6, 1, .003]]);
  player.setMixer({ muted: true });
  assert.deepEqual(ctx.gains[0].gain.events.at(-1), ['target', 0, 1, .003]);
  player.play({ file: '', channel: 4, status: 16, volume: 40 });
  assert.deepEqual(gain.events.at(-1), ['target', .4, 1, .003]);
  player.play({ file: '', channel: 4, status: 17 });
  assert.deepEqual(gain.events.at(-1), ['target', 0, 1, .003]);

  ctx.currentTime = 2;
  player.play({ file: 'new.ogg', channel: 4 });
  await until(() => player.query()[0]?.file === 'new.ogg');
  assert.deepEqual(gain.events.at(-1), ['target', 0, 2, .003]);
  assert.equal(source.stopTime, 2.015);
  assert.ok(source.output);
  source.onended();
  assert.equal(source.output, null);
  assert.equal(player.query()[0]?.file, 'new.ogg');

  ctx.currentTime = 3;
  player.play({ file: '', channel: 4 });
  const replacement = ctx.sources[1];
  assert.equal(player.query().length, 0);
  assert.equal(replacement.stopTime, 3.015);
  replacement.onended();
  assert.equal(replacement.output, null);
  player.setMixer({ smoothGain: false, muted: false });
  assert.deepEqual(ctx.gains[0].gain.events.at(-1), ['value', .6, 3]);
});

test('visibility changes duck or mute an active master and restore the saved slider in the foreground', async t => {
  fakeAudio(t);
  const document = new EventTarget();
  document.visibilityState = 'hidden';
  mockGlobal(t, 'document', document);
  const player = new SoundPlayer(file => file);
  player.setVolume(.8);
  player.play({ file: 'alarm.ogg' });
  await until(() => player.query().length === 1);
  const ctx = Context.last;
  const { gain } = ctx.gains[0];
  assert.equal(gain.value, .2);
  const visibility = state => {
    document.visibilityState = state;
    document.dispatchEvent(new Event('visibilitychange'));
  };
  ctx.currentTime = 1;
  visibility('visible');
  assert.deepEqual(gain.events.at(-1), ['target', .8, 1, .003]);
  ctx.currentTime = 2;
  visibility('hidden');
  assert.deepEqual(gain.events.at(-1), ['target', .2, 2, .003]);
  player.setMixer({ background: 'mute' });
  assert.equal(gain.value, 0);
  player.setMixer({ background: 'off' });
  assert.equal(gain.value, .8);
  player.setMixer({ background: 'mute', muted: true });
  visibility('visible');
  assert.equal(gain.value, 0);
  player.setMixer({ muted: false });
  assert.equal(gain.value, .8);
  assert.equal(player.getMixer().master, .8);
  assert.equal(player.query().length, 1);
});

test('distance low-pass rolls off smoothly across all axes and respects falloff and sample rate', () => {
  const cue = { file: 'step.ogg' };
  assert.equal(airAbsorptionCutoff(cue, 48000), null);
  assert.equal(airAbsorptionCutoff({ ...cue, x: 3 }, 48000), null);
  assert.equal(airAbsorptionCutoff({ ...cue, z: -10, falloff: 10 }, 48000), null);
  const near = airAbsorptionCutoff({ ...cue, x: 4 }, 48000);
  const far = airAbsorptionCutoff({ ...cue, y: -20 }, 48000);
  const horizon = airAbsorptionCutoff({ ...cue, z: 1000 }, 48000);
  assert.equal(airAbsorptionCutoff({ ...cue, x: 12, y: -16 }, 48000), far);
  assert.ok(near > far && far > horizon && horizon >= 3500);
  assert.ok(airAbsorptionCutoff({ ...cue, x: 4 }, 16000) < 8000);
});

test('only distant positional game audio uses the filter, with live distance and routing updates', async t => {
  fakeAudio(t);
  const player = new SoundPlayer(file => file);
  player.play({ file: 'music.ogg', channel: 1, x: 20 });
  player.play({ file: 'ui.ogg', channel: 2 });
  player.play({ file: 'steps.ogg', channel: 3, x: 20 });
  await until(() => player.query().length === 3);
  const ctx = Context.last;
  const [filter] = ctx.filters;
  const [music, ui, positional] = ctx.sources;
  assert.equal(ctx.filters.length, 1);
  assert.equal(filter.type, 'lowpass');
  assert.equal(music.output.output.output, ctx.gains[1]);
  assert.equal(ui.output.output.output, ctx.gains[2]);
  assert.equal(positional.output.output.output, filter);
  assert.equal(filter.output, ctx.gains[2]);
  const firstCutoff = filter.frequency.value;
  player.play({ file: '', channel: 3, status: 16, x: 40 });
  assert.ok(filter.frequency.value < firstCutoff);
  player.setChannelBus(3, 'music');
  assert.equal(filter.output, null);
  assert.equal(positional.output.output.output, ctx.gains[1]);
  player.setChannelBus(3, null);
  assert.equal(ctx.filters.length, 2);
  player.setMixer({ airAbsorption: false });
  assert.equal(positional.output.output.output, ctx.gains[2]);
  player.setMixer({ airAbsorption: true });
  player.play({ file: '', channel: 3, status: 16, x: 1 });
  assert.equal(positional.output.output.output, ctx.gains[2]);
});

test('audioAcceptHeader negotiates Opus for modern browsers and Vorbis as fallback', () => {
  assert.equal(
    audioAcceptHeader(mime => (mime.includes('opus') ? 'probably' : '')),
    'audio/ogg;codecs=opus, audio/ogg;codecs=vorbis;q=0.9, audio/*;q=0.8',
  );
  assert.equal(
    audioAcceptHeader(mime => (mime.includes('vorbis') ? 'maybe' : '')),
    'audio/ogg;codecs=vorbis, audio/*;q=0.8',
  );
  assert.equal(
    audioAcceptHeader(() => ''),
    'audio/*;q=0.8',
  );
});

function lifecycle(t, Audio = Context) {
  const window = new EventTarget();
  const document = new EventTarget();
  document.visibilityState = 'visible';
  mockGlobal(t, 'window', window);
  mockGlobal(t, 'document', document);
  fakeAudio(t, Audio);
  const fire = type => window.dispatchEvent(new Event(type));
  const visibility = state => {
    document.visibilityState = state;
    document.dispatchEvent(new Event('visibilitychange'));
  };
  return { player: new SoundPlayer(file => file), fire, visibility };
}

test('foreground recovery requires prior playback and respects mute, hidden pages and denied activation', async t => {
  let attempts = 0, instances = 0;
  class Interrupted extends Context {
    state = 'suspended';
    constructor() { super(); instances++; }
    async resume() {
      if (++attempts === 1) throw new Error('activation denied');
      this.state = 'running';
      this.onstatechange?.();
    }
  }
  const { player, fire, visibility } = lifecycle(t, Interrupted);
  fire('focus');
  assert.equal(instances, 0);
  player.play({ file: 'hum.wav', channel: 12, repeat: 1 });
  await until(() => player.query().length === 1);
  const ctx = Context.last;
  fire('pageshow');
  assert.equal(attempts, 0);
  fire('keydown');
  await nextTurn();
  fire('focus');
  assert.equal(attempts, 1);
  fire('pointerdown');
  await nextTurn();
  assert.equal(ctx.state, 'running');
  visibility('hidden');
  ctx.state = 'interrupted';
  ctx.onstatechange?.();
  fire('focus');
  player.setMixer({ muted: true });
  visibility('visible');
  fire('pointerdown');
  player.setMixer({ muted: false, master: 0 });
  fire('pageshow');
  assert.equal(attempts, 2);
  assert.equal(ctx.gains[0].gain.value, 0);
  player.setVolume(.45);
  assert.equal(attempts, 3);
  assert.equal(ctx.gains[0].gain.value, .45);
  visibility('hidden');
  ctx.state = 'suspended';
  visibility('visible');
  assert.equal(attempts, 4);
  assert.equal(instances, 1);
  assert.equal(ctx.sources.length, 1);
});

test('foreground resume is coalesced, a stuck attempt cannot consume the next real gesture', async t => {
  let attempts = 0;
  class Interrupted extends Context {
    resume() {
      if (++attempts === 1) return new Promise(() => {});
      this.state = 'running';
      return Promise.resolve();
    }
  }
  const { fire } = lifecycle(t, Interrupted);
  fire('pointerdown');
  const ctx = Context.last;
  ctx.state = 'interrupted';
  fire('focus');
  fire('pageshow');
  assert.equal(attempts, 1);
  fire('keydown');
  assert.equal(ctx.state, 'running');
  assert.equal(attempts, 2);
});

test('closed output rebuilds voices once, preserving offsets, mute, pause and queued replacements', async t => {
  const { player, fire } = lifecycle(t);
  player.play({ file: 'loop.wav', channel: 7, repeat: 1, offset: 8, status: 1 });
  player.play({ file: 'paused.wav', channel: 8, offset: 5, status: 2 });
  player.play({ file: 'old.wav', channel: 9 });
  await until(() => player.query().length === 3);
  const old = Context.last;
  old.currentTime = 3;
  const endOld = old.sources[1].onended;
  player.play({ file: 'replacement.wav', channel: 9 });
  player.play({ file: 'next.wav', channel: 9, wait: 1 });
  old.state = 'closed';
  fire('focus');
  assert.equal(Context.last, old);
  fire('pointerdown');
  const fresh = Context.last;
  assert.notEqual(fresh, old);
  await until(() => player.query().length === 3);
  endOld();
  const byChannel = n => player.query().find(p => p.channel === n);
  assert.equal(byChannel(7).offset, 1);
  assert.equal(byChannel(8).offset, 5);
  assert.equal(byChannel(8).status, 2);
  assert.equal(byChannel(9).file, 'replacement.wav');
  assert.equal(fresh.sources.length, 2);
  assert.equal(fresh.sources.find(s => s.loop).output.gain.value, 0);
  fresh.sources.find(s => !s.loop).onended();
  await until(() => byChannel(9)?.file === 'next.wav');
  assert.equal(fresh.sources.length, 3);
  assert.equal(old.sources.length, 2);
});

test('an audio fetch outage backs off and a later cue for the same file can succeed', async t => {
  fakeAudio(t);
  let now = 0;
  mockGlobal(t, 'performance', { now: () => now });
  const warn = t.mock.method(console, 'warn', () => {});
  fetch.mock.mockImplementationOnce(async () => new Response('', { status: 503 }));
  const player = new SoundPlayer(file => file);
  const cue = { file: 'flaky.wav', channel: 3 };
  player.play(cue);
  await until(() => warn.mock.callCount() === 1);
  player.play(cue);
  await nextTurn();
  assert.equal(fetch.mock.callCount(), 1);
  now += 5500;
  player.play(cue);
  await until(() => player.query().length === 1);
  assert.equal(fetch.mock.callCount(), 2);
});

test('pending replacements obey late pause, global mute and explicit stop before decode', async t => {
  fakeAudio(t);
  const player = new SoundPlayer(file => file);
  player.play({ file: 'first.wav', channel: 12 });
  await until(() => player.query().length === 1);
  player.play({ file: 'second.wav', channel: 12 });
  player.play({ file: '', channel: 12, status: 18, offset: 4 });
  player.play({ file: 'stopped.wav', channel: 13 });
  player.play({ file: '', channel: 13 });
  await until(() => player.query()[0]?.file === 'second.wav');
  assert.equal(player.query()[0].status, 2);
  assert.equal(player.query()[0].offset, 4);
  assert.equal(Context.last.sources.length, 1);
  player.play({ file: 'muted.wav', channel: 1 });
  player.play({ file: '', channel: 0, status: 17 });
  await until(() => player.query().length === 2);
  const muted = Context.last.sources.at(-1);
  assert.equal(muted.output.gain.value, 0);
  assert.equal(muted.output.output.output, Context.last.gains[1]);
  assert.deepEqual(player.query().map(p => p.channel), [12, 1]);
});

test('an expired one-shot is never restarted when a closed device is replaced', async t => {
  const { player, fire } = lifecycle(t);
  for (const channel of [7, 8]) player.play({ file: 'expired.wav', channel });
  player.play({ file: 'queued.wav', channel: 7, wait: 1 });
  await until(() => player.query().length === 2);
  Context.last.currentTime = 11;
  Context.last.state = 'closed';
  fire('keydown');
  await until(() => player.query()[0]?.file === 'queued.wav');
  assert.equal(Context.last.sources.length, 1);
  assert.deepEqual(player.query().map(p => p.channel), [7]);
});

test('live wall occlusion applies core gain once and restores browser rolloff on disable', async t => {
  fakeAudio(t);
  const player = new SoundPlayer(file => file);
  const view = {cx:10,cy:10,rx:1,ry:1,atoms:[],sightTurfOpaque:'020'};
  player.setView(view);
  player.play({file:'step.wav',channel:7,x:2});
  await until(() => player.query().length === 1);
  const voice = Context.last.sources[0].output, panner = voice.output;
  assert.equal(panner.rolloffFactor, 0);
  assert.equal(panner.output.frequency.value, 900);
  const distance = 1 / (1 + (2/3)**1.35);
  assert.ok(Math.abs(voice.gain.value - distance * .42) < 1e-6);
  player.setView({...view,sightTurfOpaque:'000'});
  assert.ok(Math.abs(voice.gain.value - distance) < 1e-6);
  player.setView(undefined);
  assert.equal(panner.rolloffFactor, 1);
  assert.equal(voice.gain.value, 1);
});

test('only audible positional effects pulse on playback, with no raw cue data',async t=>{
  fakeAudio(t);
  const pulses=[];
  const player=new SoundPlayer(f=>f,{onAcousticPulse:p=>pulses.push(p)});
  player.setMixer({master:1,sfx:1});
  for (const cue of [{file:'music.ogg',x:1},{file:'sound/ui/beep.wav',x:1},{file:'door.wav'},
    {file:'mute.wav',status:1,z:1},{file:'quiet.wav',volume:2,z:1},{file:'impact.wav',x:2}]) player.play(cue);
  assert.equal(pulses.length,0);
  await until(()=>player.query().length===6);
  assert.deepEqual(pulses,[{category:'impact',intensity:.5,diffusion:0,duration_ms:600,sector:2}]);
  player.setMixer({muted:true});
  player.play({file:'alarm.wav',x:1});
  await until(()=>player.query().length===7);
  assert.equal(pulses.length,1);
});

test('a suspended voice pulses once on context activation using live wall diffusion',async t=>{
  class Suspended extends Context { state='suspended'; }
  fakeAudio(t,Suspended);
  const pulses=[];
  const player=new SoundPlayer(f=>f,{onAcousticPulse:p=>pulses.push(p)});
  player.setView({cx:10,cy:10,rx:1,ry:1,atoms:[],sightTurfOpaque:'020'});
  player.play({file:'sound/footsteps/step.wav',channel:3,x:2});
  await until(()=>player.query().length===1);
  assert.equal(pulses.length,0);
  Context.last.state='running';
  Context.last.onstatechange();
  Context.last.onstatechange();
  assert.equal(pulses.length,1);
  assert.equal(pulses[0].category,'footstep');
  assert.ok(pulses[0].diffusion>=.5);
});

test('visible onstatechange transition to suspended or interrupted resumes automatically', async t => {
  let attempts = 0;
  let now = 10_000;
  mockGlobal(t, 'performance', { now: () => now });
  class AutoResume extends Context {
    resume() {
      attempts++;
      this.state = 'running';
      return Promise.resolve();
    }
  }
  const { player, fire, visibility } = lifecycle(t, AutoResume);
  fire('pointerdown');
  const ctx = Context.last;
  assert.equal(ctx.state, 'running');
  assert.equal(attempts, 0);

  // When visible, unexpected OS transition to 'suspended' triggers auto-resume.
  ctx.state = 'suspended';
  ctx.onstatechange();
  assert.equal(attempts, 1);
  assert.equal(ctx.state, 'running');

  // Same for 'interrupted' (macOS/iOS/Safari device changes).
  now += 2000;
  ctx.state = 'interrupted';
  ctx.onstatechange();
  assert.equal(attempts, 2);
  assert.equal(ctx.state, 'running');

  // When hidden, do not attempt to resume until visible again.
  now += 2000;
  visibility('hidden');
  ctx.state = 'suspended';
  ctx.onstatechange();
  assert.equal(attempts, 2);
  player.play({ file: '', channel: 0 });
});

test('stalled currentTime watchdog recreates AudioContext and restores active voices', async t => {
  let now = 10_000;
  mockGlobal(t, 'performance', { now: () => now });
  const intervals = new Map();
  let nextTimerId = 1;
  mockGlobal(t, 'setInterval', (fn) => {
    const id = nextTimerId++;
    intervals.set(id, fn);
    return id;
  });
  mockGlobal(t, 'clearInterval', (id) => {
    intervals.delete(id);
  });
  const warn = t.mock.method(console, 'warn', () => {});
  const created = [];
  class WatchdogContext extends Context {
    closed = false;
    constructor() {
      super();
      created.push(this);
    }
    close() {
      this.closed = true;
      this.state = 'closed';
      return Promise.resolve();
    }
  }
  fakeAudio(t, WatchdogContext);
  const player = new SoundPlayer(f => f);
  player.play({ file: 'hum.wav', channel: 5, repeat: 1 });
  await until(() => player.query().length === 1);
  assert.equal(created.length, 1);
  assert.equal(intervals.size, 1);

  const tickWatchdog = () => {
    for (const fn of [...intervals.values()]) fn();
  };

  // Normal advancing currentTime does not trigger recovery.
  const first = created[0];
  first.currentTime = 1;
  tickWatchdog();
  now += 1500;
  first.currentTime = 2.5;
  tickWatchdog();
  now += 1500;
  first.currentTime = 4.0;
  tickWatchdog();
  assert.equal(created.length, 1);
  assert.equal(first.closed, false);

  // Frozen currentTime for >2s triggers context recreate + voice restoration.
  now += 1000;
  tickWatchdog();
  assert.equal(created.length, 1);
  now += 1500;
  tickWatchdog();
  assert.equal(created.length, 2);
  assert.equal(first.closed, true);
  assert.equal(warn.mock.callCount(), 1);
  await until(() => created[1].sources.length === 1);
  assert.equal(player.query().length, 1);
  assert.equal(player.query()[0].file, 'hum.wav');

  // Stopping all voices clears the watchdog timer.
  player.play({ file: '', channel: 0 });
  assert.equal(intervals.size, 0);
});

test('mediaDevices devicechange debounces and resumes suspended or recreates stalled AudioContext', async t => {
  let now = 20_000;
  mockGlobal(t, 'performance', { now: () => now });
  const timeouts = new Map();
  let nextTimeoutId = 1;
  mockGlobal(t, 'setTimeout', (fn) => {
    const id = nextTimeoutId++;
    timeouts.set(id, fn);
    return id;
  });
  mockGlobal(t, 'clearTimeout', (id) => {
    timeouts.delete(id);
  });
  const listeners = new Map();
  mockGlobal(t, 'navigator', {
    mediaDevices: {
      addEventListener: (event, fn) => listeners.set(event, fn),
    },
  });
  const warn = t.mock.method(console, 'warn', () => {});
  const created = [];
  class DeviceChangeContext extends Context {
    resumeCalls = 0;
    closed = false;
    constructor() {
      super();
      created.push(this);
    }
    resume() {
      this.resumeCalls++;
      this.state = 'running';
      return Promise.resolve();
    }
    close() {
      this.closed = true;
      this.state = 'closed';
      return Promise.resolve();
    }
  }
  fakeAudio(t, DeviceChangeContext);
  const player = new SoundPlayer(f => f);
  const onDeviceChange = listeners.get('devicechange');
  assert.equal(typeof onDeviceChange, 'function');

  player.play({ file: 'ambient.wav', channel: 1018, repeat: 1 });
  await until(() => player.query().length === 1);
  const first = created[0];
  assert.equal(created.length, 1);

  // Rapid burst of devicechange events debounces into a single scheduled check.
  first.state = 'suspended';
  onDeviceChange();
  onDeviceChange();
  assert.equal(timeouts.size, 1);
  const flushTimeouts = () => {
    const batch = [...timeouts.entries()];
    timeouts.clear();
    for (const [, fn] of batch) fn();
  };
  flushTimeouts();
  assert.equal(first.resumeCalls, 1);
  assert.equal(first.state, 'running');
  assert.equal(created.length, 1);

  // If context stays running with advancing currentTime after a switch, no recreate occurs.
  first.currentTime = 3.0;
  onDeviceChange();
  flushTimeouts(); // schedules verify timeout
  assert.equal(timeouts.size, 1);
  first.currentTime = 3.6;
  flushTimeouts();
  assert.equal(created.length, 1);
  assert.equal(first.closed, false);

  // If currentTime stays frozen after a switch (even without active voices), recreate context.
  player.play({ file: '', channel: 0 });
  assert.equal(player.query().length, 0);
  now += 6000;
  onDeviceChange();
  flushTimeouts(); // schedules verify timeout
  assert.equal(timeouts.size, 1);
  flushTimeouts(); // currentTime unchanged -> recreates AudioContext
  assert.equal(created.length, 2);
  assert.equal(first.closed, true);
  assert.equal(warn.mock.callCount(), 1);
});

test('Standard MIDI (.mid/.midi and MThd magic bytes) decodes into WebAudio buffers with full spatial and queue support', async t => {
  let decodeAudioDataCalls = 0;
  class MidiTrackingContext extends Context {
    async decodeAudioData(data) {
      decodeAudioDataCalls++;
      return super.decodeAudioData(data);
    }
  }
  fakeAudio(t, MidiTrackingContext);

  // Format-1 Harmonica Db6 MIDI matching real SS13 instrument files (with 20s EOT tail)
  const t0 = [0x00, 0xff, 0x51, 0x03, 0x07, 0xa1, 0x20, 0x00, 0xc0, 0x16, 0xbc, 0x00, 0xff, 0x2f, 0x00];
  const t1 = [0x0b, 0x90, 0x55, 0x64, 0x81, 0x0e, 0x80, 0x55, 0x00, 0xba, 0x67, 0xff, 0x2f, 0x00];
  const midiBytes = new Uint8Array([
    0x4d, 0x54, 0x68, 0x64, 0, 0, 0, 6, 0, 1, 0, 2, 0, 0xc0,
    0x4d, 0x54, 0x72, 0x6b, 0, 0, 0, t0.length, ...t0,
    0x4d, 0x54, 0x72, 0x6b, 0, 0, 0, t1.length, ...t1,
  ]);

  fetch.mock.mockImplementation(async () => new Response(midiBytes));
  const player = new SoundPlayer(f => f);
  player.play({
    file: 'sound/runtime/instruments/harmonica/Db6.mid',
    channel: 12,
    volume: 85,
    x: 2,
    frequency: 1.25,
  });
  // Extensionless cached blob with MThd magic bytes also decodes via MIDI synth!
  player.play({
    file: 'cache/opaque_midi_asset',
    channel: 13,
    volume: 70,
  });
  await until(() => player.query().length === 2);

  assert.equal(decodeAudioDataCalls, 0, 'MIDI files must synthesize directly without browser decodeAudioData');
  const ctx = Context.last;
  assert.equal(ctx.sources.length, 2);
  const q12 = player.query().find(s => s.channel === 12);
  const q13 = player.query().find(s => s.channel === 13);
  assert.ok(q12 && q12.len > 0.3 && q12.len < 1.0, `unexpected MIDI len ${q12?.len}`);
  assert.ok(q13 && q13.len > 0.4 && q13.len < 1.2, `unexpected magic-MIDI len ${q13?.len}`);
  assert.equal(ctx.sources[0].playbackRate.value, 1.25);
  assert.equal(ctx.sources[0].buffer.numberOfChannels, 2);
  let peak = 0;
  for (const s of ctx.sources[0].buffer.getChannelData(0)) peak = Math.max(peak, Math.abs(s));
  assert.ok(peak > 0.15 && peak <= 1.0, `expected audible MIDI buffer peak, got ${peak}`);
});

test('channel-0 SFX burst coalescing (35ms) and 28-voice polyphony cap protect named channels', async t => {
  fakeAudio(t);
  let now = 1000;
  mockGlobal(t, 'performance', { now: () => now });
  const player = new SoundPlayer(f => f);

  // Explicit named music channel must never be coalesced or stolen.
  player.play({ file: 'music.ogg', channel: 1, volume: 50, repeat: 1 });
  await until(() => player.query().length === 1);

  // Burst of same channel-0 file within 35ms in same spatial bucket coalesces into 1 voice
  // and bumps volume when a louder duplicate arrives.
  player.play({ file: 'shot.wav', volume: 20, x: 0, z: 0 });
  player.play({ file: 'shot.wav', volume: 15, x: 0.4, z: 0 });
  player.play({ file: 'shot.wav', volume: 65, x: 0, z: 0.4 });
  // Farther spatial bucket is NOT coalesced.
  player.play({ file: 'shot.wav', volume: 30, x: 8, z: 0 });
  await until(() => player.query().length === 3);
  const ctx = Context.last;
  const nearVoice = ctx.sources.find(s => s.output.gain.value === 0.65);
  assert.ok(nearVoice, 'coalesced burst voice should bump gain to louder incoming cue (65)');

  // After 35ms passes, a new shot in the same bucket spawns normally.
  now += 40;
  player.play({ file: 'shot.wav', volume: 25, x: 0, z: 0 });
  await until(() => player.query().length === 4);

  // Flood 35 distinct channel-0 sounds: ephemeral voices stay capped at 28,
  // quietest/oldest are stolen first, and named channel 1 remains intact.
  for (let i = 0; i < 35; i++) {
    player.play({ file: `fx_${i}.wav`, volume: i === 0 ? 5 : 40 });
  }
  await until(() => player.query().length === 29); // 1 named + 28 ephemeral
  const active = player.query();
  assert.ok(active.some(s => s.channel === 1 && s.file === 'music.ogg'), 'named channel 1 must never be stolen');
  assert.equal(active.filter(s => s.channel !== 1).length, 28, 'ephemeral channel-0 voices capped at 28');
  assert.ok(!active.some(s => s.file === 'fx_0.wav'), 'quietest ephemeral voice should be stolen first');
});

test('setView skips view.atoms scans when vacuum is supplied or no positional voices exist and throttles horizontal movement', async t => {
  fakeAudio(t);
  let now = 5000;
  mockGlobal(t, 'performance', { now: () => now });
  const player = new SoundPlayer(f => f);

  let atomScans = 0;
  const trackedAtoms = new Proxy([], {
    get(target, prop) {
      if (prop === 'length') atomScans++;
      return Reflect.get(target, prop);
    },
  });

  // 1. No positional voices: setView must NOT scan view.atoms at all.
  player.setView({ cx: 10, cy: 10, rx: 2, ry: 2, atoms: trackedAtoms });
  assert.equal(atomScans, 0, 'no atom scan when no positional voices are active');

  // 2. Positional voice active: routeVoice lazily scans legacy view (vacuum omitted) once,
  //    then subsequent views with view.vacuum explicitly provided (even empty string) do ZERO scans.
  player.play({ file: 'beep.wav', channel: 5, x: 2 });
  await until(() => player.query().length === 1);
  assert.equal(atomScans, 1, 'lazy space-turf scan runs once when positional voice routes on legacy view');
  atomScans = 0;
  player.setView({ cx: 10, cy: 10, rx: 2, ry: 2, atoms: trackedAtoms, vacuum: '', sightTurfOpaque: '0000000' });
  assert.equal(atomScans, 0, 'no atom scan when view.vacuum is explicitly provided');

  // 3. Same tile (0-tile delta) and unchanged acoustics: skips re-routing completely.
  const voiceGain = Context.last.sources[0].output.gain;
  const eventsBefore = voiceGain.events.length;
  player.setView({ cx: 10, cy: 10, rx: 2, ry: 2, atoms: trackedAtoms, vacuum: '', sightTurfOpaque: '0000000' });
  assert.equal(voiceGain.events.length, eventsBefore, '0-tile move with identical acoustics skips re-routing');

  // 4. Rapid horizontal movement within 100ms throttles re-routing; after 100ms re-routes normally.
  now += 50;
  player.setView({ cx: 11, cy: 10, rx: 2, ry: 2, atoms: trackedAtoms, vacuum: '', sightTurfOpaque: '0000000' });
  assert.equal(voiceGain.events.length, eventsBefore, 'pure horizontal sprint re-route throttled within 100ms');
  now += 100;
  player.setView({ cx: 12, cy: 10, rx: 2, ry: 2, atoms: trackedAtoms, vacuum: '', sightTurfOpaque: '0000000' });
  assert.ok(voiceGain.events.length > eventsBefore, 're-routes after 100ms throttle window elapses');
});

test('SOUND_UPDATE preserves pitched frequency on omitted or zero frequency for both pending and playing voices', async t => {
  fakeAudio(t);
  const player = new SoundPlayer(f => f);

  // 1. Same-tick volume-only and explicit frequency: 0 SOUND_UPDATE while still pending decode.
  player.play({
    file: 'sound/runtime/instruments/piano/c4.ogg',
    channel: 20,
    volume: 80,
    frequency: 1.122462,
    repeat: 1,
    x: 2,
  });
  player.play({ file: '', channel: 20, volume: 65, status: 16 });
  player.play({ file: '', channel: 20, volume: 55, frequency: 0, status: 16 });
  await until(() => player.query().length === 1);

  const ctx = Context.last;
  const source = ctx.sources[0];
  assert.equal(source.playbackRate.value, 1.122462);
  assert.equal(source.loop, true);
  assert.equal(source.output.gain.value, 0.55);

  // 2. While actively playing, omitted, 0, negative, or NaN frequency preserves pitch while updating volume.
  for (const badFreq of [undefined, 0, -1, Number.NaN]) {
    const update = { file: '', channel: 20, volume: 40, status: 16 };
    if (badFreq !== undefined) update.frequency = badFreq;
    player.play(update);
    assert.equal(source.playbackRate.value, 1.122462);
    assert.equal(source.loop, true);
    assert.equal(source.output.gain.value, 0.4);
  }

  // 3. Explicit positive frequency updates playback rate normally (including 1.0 and 1.5).
  player.play({ file: '', channel: 20, frequency: 1.5, status: 16 });
  assert.equal(source.playbackRate.value, 1.5);
  player.play({ file: '', channel: 20, frequency: 1.0, status: 16 });
  assert.equal(source.playbackRate.value, 1.0);
});

test('preload warms audio bytes before AudioContext unlock and reuses them on play without refetching', async t => {
  fakeAudio(t);
  const calls = [];
  mockGlobal(t, 'fetch', async url => {
    calls.push(url);
    return { ok: true, status: 200, arrayBuffer: async () => new ArrayBuffer(16) };
  });
  const player = new SoundPlayer(f => `/rsc/${f}`);

  // Non-audio preload hints are ignored cleanly.
  player.preload('icons/mob/human.dmi');
  assert.deepEqual(calls, []);

  // Preloading audio fetches bytes immediately even before any AudioContext exists.
  player.preload('data/dmrun-rsc/deadbeef-theme.ogg');
  player.preload('data/dmrun-rsc/deadbeef-theme.ogg');
  await nextTurn();
  assert.deepEqual(calls, ['/rsc/data/dmrun-rsc/deadbeef-theme.ogg']);

  // Subsequent play consumes the prefetched ArrayBuffer without issuing a second fetch.
  player.play({ file: 'data/dmrun-rsc/deadbeef-theme.ogg', channel: 1, volume: 50 });
  await until(() => player.query().length === 1);
  assert.deepEqual(calls, ['/rsc/data/dmrun-rsc/deadbeef-theme.ogg']);
});
