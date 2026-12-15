// #27. Run after `npm --prefix client run build`. Headless Chromium consumes
// synthetic PCM through a silent WebAudio sink. No speakers or server needed.
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { readFileSync } from 'node:fs';

// Exercise Chromium's real PCM decoder and sample-rate conversion. The
// replacement has a different tone so a restored stale voice cannot pass.
function tone(frequency, rate) {
  const pcm = Buffer.alloc(44 + 2 * rate);
  pcm.write('RIFF');
  pcm.writeUInt32LE(pcm.length - 8, 4);
  pcm.write('WAVEfmt ', 8);
  pcm.writeUInt32LE(16, 16);
  pcm.writeUInt16LE(1, 20);
  pcm.writeUInt16LE(1, 22);
  pcm.writeUInt32LE(rate, 24);
  pcm.writeUInt32LE(rate * 2, 28);
  pcm.writeUInt16LE(2, 32);
  pcm.writeUInt16LE(16, 34);
  pcm.write('data', 36);
  pcm.writeUInt32LE(rate * 2, 40);
  for (let i = 0; i < rate; i++) {
    pcm.writeInt16LE(Math.round(13000 * Math.sin(2 * Math.PI * i * frequency / rate)), 44 + i * 2);
  }
  return pcm;
}

const browser = await chromium.launch({
  executablePath: process.env.DMRUN_CHROMIUM || undefined,
  args: ['--mute-audio', '--autoplay-policy=user-gesture-required'],
});
try {
  const page = await browser.newPage();
  const errors = [];
  page.on('pageerror', e => errors.push(e.message));
  await page.route('**/*', route => {
    const { origin, pathname } = new URL(route.request().url());
    if (origin !== 'http://127.0.0.1') return route.abort();
    if (pathname === '/') return route.fulfill({
      contentType: 'text/html', body: '<button>Activate</button>',
    });
    if (['/sound.js', '/server-path.js', '/acoustics.js', '/acoustic-hud.js', '/sight-grid.js'].includes(pathname)) {
      const body = readFileSync(new URL('../dist' + pathname, import.meta.url));
      return route.fulfill({ contentType: 'text/javascript', body });
    }
    if (pathname === '/first.wav' || pathname === '/replacement.wav') {
      return route.fulfill({
        contentType: 'audio/wav', body: pathname === '/first.wav' ? tone(440, 24000) : tone(880, 16000),
      });
    }
    return route.abort();
  });
  await page.goto('http://127.0.0.1/');
  await page.evaluate(async () => {
    const { SoundPlayer } = await import('/sound.js');
    window.outputs = [];
    window.decodes = 0;
    window.AudioContext = class extends AudioContext {
      constructor() {
        super({ sinkId: { type: 'none' } });
        if (this.sinkId?.type !== 'none') throw new Error('A silent WebAudio sink is required');
        window.outputs.push(this);
        this.analyser = this.createAnalyser();
        this.analyser.fftSize = 2048;
        this.analyser.smoothingTimeConstant = 0;
        const silence = super.createGain();
        silence.gain.value = 0;
        this.analyser.connect(silence).connect(this.destination);
      }
      createGain() {
        const gain = super.createGain();
        if (!this.master) {
          this.master = gain;
          gain.connect = target => AudioNode.prototype.connect.call(gain,
            target === this.destination ? this.analyser : target);
        }
        return gain;
      }
      peak() {
        const data = new Float32Array(this.analyser.fftSize);
        this.analyser.getFloatTimeDomainData(data);
        return Math.max(...data.map(Math.abs));
      }
      frequency() {
        const bins = new Float32Array(this.analyser.frequencyBinCount);
        this.analyser.getFloatFrequencyData(bins);
        return bins.indexOf(Math.max(...bins)) * this.sampleRate / this.analyser.fftSize;
      }
      async decodeAudioData(bytes) {
        try {
          return await super.decodeAudioData(bytes);
        } finally {
          window.decodes++;
        }
      }
    };
    window.player = new SoundPlayer(file => '/' + file);
    window.current = () => outputs.at(-1);
    window.play = file => player.play({ file, channel: 7, repeat: 1 });
  });
  const active = async (frequency = 440) => page.waitForFunction(expected =>
    current()?.state === 'running' && current().peak() > .1 &&
    Math.abs(current().frequency() - expected) <= current().sampleRate / current().analyser.fftSize,
    frequency, { timeout: 4000 });
  await page.getByRole('button').click();
  await page.evaluate(() => play('first.wav'));
  await active();
  for (let n = 0; n < 3; n++) {
    await page.evaluate(async () => {
      await current().suspend();
      window.dispatchEvent(new Event('pageshow'));
      window.dispatchEvent(new Event('focus'));
    });
    await active();
  }
  await page.evaluate(() => player.setMixer({ muted: true }));
  await page.waitForFunction(() => current().peak() < .0001);
  assert.equal(await page.evaluate(async () => {
    await current().suspend();
    window.dispatchEvent(new Event('focus'));
    return current().state;
  }), 'suspended');
  await page.evaluate(() => player.setMixer({ muted: false }));
  await active();
  await page.evaluate(async () => {
    play('replacement.wav');
    await current().close();
  });
  // Let the pending network response arrive while the old context is closed.
  await page.waitForFunction(() => window.decodes >= 2, null, { timeout: 4000 });
  await page.getByRole('button').click();
  await active(880);
  assert.deepEqual(await page.evaluate(() => [
    outputs.length, ...player.query().map(ch => ch.file),
  ]), [2, 'replacement.wav']);
  assert.deepEqual(errors, []);
  console.log('PASS: silent Chromium sink, real WAV 440/880 Hz, 3 suspend/resume cycles, mute, close, replacement and gesture recovery');
} finally {
  await browser.close();
}
