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

export const test = base.extend<{ fakeMic: void }>({
  fakeMic: [
    async ({ context, browserName }, use) => {
      if (browserName !== 'chromium') await context.addInitScript(installFakeMic);
      await use();
    },
    { auto: true },
  ],
});
export { expect };
