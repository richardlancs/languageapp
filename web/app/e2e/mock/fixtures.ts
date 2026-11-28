import { test as base, expect } from '@playwright/test';

/**
 * Fake microphone for browsers without a command-line switch for one. Chrome uses
 * --use-fake-device-for-media-stream. Firefox has prefs (see playwright.config.ts), but WebKit has
 * nothing, so every non-Chromium page gets a getUserMedia that returns a real MediaStream fed by a
 * 440 Hz oscillator (a stand-in for speech). MediaRecorder, AudioContext and the level meter then run
 * for real on it. The stub installs only when the browser would otherwise show a permission prompt it
 * cannot answer headless, so Chromium keeps its own fake device.
 */
function installFakeMic() {
  const md = navigator.mediaDevices;
  if (!md) return;
  md.getUserMedia = async (constraints?: MediaStreamConstraints) => {
    if (constraints && !constraints.audio) throw new DOMException('Only audio is faked', 'NotFoundError');
    const Ctx = window.AudioContext ?? (window as unknown as { webkitAudioContext: typeof AudioContext }).webkitAudioContext;
    const ctx = new Ctx();
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    gain.gain.value = 0.3;
    const dest = ctx.createMediaStreamDestination();
    osc.frequency.value = 440;
    osc.connect(gain).connect(dest);
    osc.start();
    if (ctx.state === 'suspended') await ctx.resume().catch(() => undefined);
    return dest.stream;
  };
  md.enumerateDevices = async () => [{ deviceId: 'fake', groupId: 'fake', kind: 'audioinput', label: 'Fake microphone', toJSON: () => ({}) }] as MediaDeviceInfo[];
}

/**
 * Silence: nothing the app plays may reach the speakers. Media elements are forced muted and every
 * connection into an AudioContext destination goes through a zero-gain node. Playback state, events
 * and timings stay real, so the specs still see audio "play".
 */
function installSilence() {
  const play = HTMLMediaElement.prototype.play;
  HTMLMediaElement.prototype.play = function (this: HTMLMediaElement) {
    this.muted = true;
    this.volume = 0;
    return play.call(this);
  };
  const connect = AudioNode.prototype.connect as (this: AudioNode, ...a: unknown[]) => unknown;
  const mute = new WeakMap<BaseAudioContext, GainNode>();
  AudioNode.prototype.connect = function (this: AudioNode, ...args: unknown[]) {
    const target = args[0];
    if (target instanceof AudioDestinationNode) {
      let g = mute.get(this.context);
      if (!g) {
        g = this.context.createGain();
        g.gain.value = 0;
        connect.call(g, target);
        mute.set(this.context, g);
      }
      args[0] = g;
    }
    return connect.apply(this, args);
  } as typeof AudioNode.prototype.connect;
}

export const test = base.extend<{ fakeMic: void }>({
  fakeMic: [
    async ({ context, browserName }, use) => {
      await context.addInitScript(installSilence);
      if (browserName !== 'chromium') await context.addInitScript(installFakeMic);
      await use();
    },
    { auto: true },
  ],
});
export { expect };
