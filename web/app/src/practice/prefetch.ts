import { api, call } from '../api/client';
import type { Item } from '../api/types';

/**
 * Preload the likely next screen (P5-UX-4). Items are cached briefly in memory so the drill can
 * render at once; reference audio is warmed in the browser cache. Entries expire after 5 minutes
 * because reference audio URLs can be short-lived signed links.
 */
const TTL_MS = 5 * 60_000;
const items = new Map<string, { at: number; item: Promise<Item>; value?: Item }>();
let order: { at: number; ids: Promise<string[]> } | null = null;

function fresh(at: number): boolean {
  return Date.now() - at < TTL_MS;
}

function warmAudio(item: Item): void {
  if (typeof Audio === 'undefined') return;
  for (const ref of item.reference_audio.slice(0, 2)) {
    const el = new Audio();
    el.preload = 'auto';
    el.src = ref.url;
  }
}

/** Fetch (once) and cache an item; warms its reference audio. Never throws. */
export function prefetchItem(id: string): Promise<Item | null> {
  const hit = items.get(id);
  if (hit && fresh(hit.at)) return hit.item.catch(() => null);
  const entry: { at: number; item: Promise<Item>; value?: Item } = {
    at: Date.now(),
    item: call(api.GET('/v1/items/{item_id}', { params: { path: { item_id: id } } })),
  };
  entry.item.then(
    (it) => {
      entry.value = it;
      warmAudio(it);
    },
    () => items.delete(id),
  );
  items.set(id, entry);
  return entry.item.catch(() => null);
}

/** The item if it is already loaded, so the drill can render on the first frame. */
export function cachedItem(id: string): Item | null {
  const hit = items.get(id);
  return hit && fresh(hit.at) ? (hit.value ?? null) : null;
}

/** Load an item, from the cache when possible. Throws like `call` on failure. */
export function loadItem(id: string): Promise<Item> {
  const hit = items.get(id);
  if (hit && fresh(hit.at)) return hit.item;
  void prefetchItem(id);
  return items.get(id)!.item;
}

/** The id of the item after `currentId` in the practice list, or null at the end. */
export async function nextItemId(currentId: string): Promise<string | null> {
  if (!order || !fresh(order.at)) {
    order = {
      at: Date.now(),
      ids: call(api.GET('/v1/items', { params: { query: { limit: 100 } } })).then((p) => p.items.map((it) => it.id)),
    };
    order.ids.catch(() => {
      order = null;
    });
  }
  const ids = await order.ids;
  const i = ids.indexOf(currentId);
  return i >= 0 ? (ids[i + 1] ?? null) : null;
}

/** For tests. */
export function clearPrefetch(): void {
  items.clear();
  order = null;
}
