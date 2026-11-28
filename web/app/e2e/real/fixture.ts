import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
export const FIXTURE_DIR = resolve(here, '.fixtures');
export const TAKE_WAV = resolve(FIXTURE_DIR, 'take.wav');
export const TAKE_JSON = resolve(FIXTURE_DIR, 'take.json');

export interface Take {
  itemId: string;
  contentId: string;
  text: string;
  durationMs: number;
}

/** 16-bit PCM WAV -> same WAV with silence around it, so the drill's silence auto-stop can fire. */
export function padWav(wav: Buffer, leadMs: number, tailMs: number): Buffer {
  const fmt = wav.indexOf('fmt ');
  const channels = wav.readUInt16LE(fmt + 10);
  const rate = wav.readUInt32LE(fmt + 12);
  const bits = wav.readUInt16LE(fmt + 22);
  const data = wav.indexOf('data');
  const len = wav.readUInt32LE(data + 4);
  const pcm = wav.subarray(data + 8, data + 8 + len);
  const frame = channels * (bits / 8);
  const lead = Buffer.alloc(Math.round((rate * leadMs) / 1000) * frame);
  const tail = Buffer.alloc(Math.round((rate * tailMs) / 1000) * frame);
  const body = Buffer.concat([lead, pcm, tail]);
  const header = Buffer.from(wav.subarray(0, data + 8));
  header.writeUInt32LE(body.length, data + 4);
  header.writeUInt32LE(header.length - 8 + body.length, 4);
  return Buffer.concat([header, body]);
}

/** Picks a reference clip from ml/tts/out (git-ignored, dev-only TTS) to feed Chrome's fake mic. */
export function prepareTake(): Take {
  const root = resolve(here, '../../../..');
  const manifestPath = process.env.E2E_REAL_MANIFEST ?? resolve(root, 'ml/tts/out/manifest.json');
  const contentId = process.env.E2E_REAL_CONTENT_ID ?? 's-0636f237';
  const manifest = JSON.parse(readFileSync(manifestPath, 'utf8')) as {
    entries: { content_id: string; item_id: string; accent: string; file: string; text: string; duration_ms: number }[];
  };
  const e = manifest.entries.find((x) => x.content_id === contentId && x.accent === 'us');
  if (!e) throw new Error(`no US clip for ${contentId} in ${manifestPath}`);
  const wav = readFileSync(resolve(dirname(manifestPath), e.file));
  mkdirSync(FIXTURE_DIR, { recursive: true });
  writeFileSync(TAKE_WAV, padWav(wav, 600, 4000));
  const take: Take = { itemId: e.item_id, contentId, text: e.text, durationMs: e.duration_ms };
  writeFileSync(TAKE_JSON, JSON.stringify(take));
  return take;
}
