import type { Accent, Item } from '../api/types';
import { idb } from './idb';
import type { DrillPack } from './types';

interface StoredAudio {
  sha256: string;
  type: string;
  bytes: ArrayBuffer;
}

const audioKey = (itemId: string, accent: string) => `${itemId}:${accent}`;

async function sha256Hex(buf: ArrayBuffer): Promise<string | null> {
  if (!globalThis.crypto?.subtle) return null;
  const d = new Uint8Array(await crypto.subtle.digest('SHA-256', buf));
  return [...d].map((b) => b.toString(16).padStart(2, '0')).join('');
}

export function getPack(): Promise<DrillPack | undefined> {
  return idb.get<DrillPack>('pack', 'current');
}

export async function getReferenceAudio(itemId: string, accent: Accent): Promise<Blob | null> {
  const a = (await idb.get<StoredAudio>('audio', audioKey(itemId, accent))) ?? (await idb.get<StoredAudio>('audio', audioKey(itemId, accent === 'us' ? 'uk' : 'us')));
  return a ? new Blob([a.bytes], { type: a.type }) : null;
}

/**
 * The cached item with its reference audio pointing at blob: URLs of the cached files, so the
 * normal Prompt/ReferencePlayer works with no network. The caller revokes the URLs.
 */
export async function itemWithLocalAudio(item: Item): Promise<{ item: Item; revoke: () => void }> {
  const urls: string[] = [];
  const reference_audio = (
    await Promise.all(
      item.reference_audio.map(async (r) => {
        const blob = await getReferenceAudio(item.id, r.accent);
        if (!blob) return null;
        const url = URL.createObjectURL(blob);
        urls.push(url);
        return { ...r, url };
      }),
    )
  ).filter((r): r is NonNullable<typeof r> => r !== null);
  return { item: { ...item, reference_audio }, revoke: () => urls.forEach((u) => URL.revokeObjectURL(u)) };
}

export interface PackParams {
  l1: string;
  accent: Accent;
  size?: number;
}

/**
 * Fetch the manifest and, when `version` changed, the reference audio (checked against the
 * manifest's sha256). Items, audio and the manifest are written only after every file arrived, so
 * a dropped connection keeps the previous pack.
 */
export async function refreshPack({ l1, accent, size = 20 }: PackParams, fetchImpl: typeof fetch = fetch): Promise<{ pack: DrillPack; updated: boolean }> {
  const q = new URLSearchParams({ l1, accent, size: String(size) });
  const res = await fetchImpl(`/v1/drill-packs?${q}`, { credentials: 'include' });
  if (!res.ok) throw new Error(`drill-packs ${res.status}`);
  const pack = (await res.json()) as DrillPack;
  const cached = await getPack();
  if (cached && cached.pack_id === pack.pack_id && String(cached.version) === String(pack.version)) return { pack: cached, updated: false };

  const files: { key: string; value: StoredAudio }[] = [];
  for (const a of pack.audio) {
    const r = await fetchImpl(a.url, { credentials: 'include' });
    if (!r.ok) throw new Error(`audio ${r.status}`);
    const bytes = await r.arrayBuffer();
    const sum = await sha256Hex(bytes);
    if (sum && a.sha256 && sum !== a.sha256.toLowerCase()) throw new Error('audio checksum mismatch');
    files.push({ key: audioKey(a.item_id, a.accent), value: { sha256: a.sha256, type: r.headers.get('content-type') ?? 'audio/wav', bytes } });
  }
  const keep = new Set(files.map((f) => f.key));
  for (const k of await idb.keys('audio')) if (!keep.has(String(k))) await idb.del('audio', k);
  for (const f of files) await idb.put('audio', f.value, f.key);
  await idb.put('pack', pack, 'current');
  return { pack, updated: true };
}

export async function clearPack() {
  await idb.clear('pack');
  await idb.clear('audio');
}
