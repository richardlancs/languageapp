import { readCookie } from '../api/client';

export const REMINDER_KEY = 'cs.reminders';

export interface ReminderPrefs {
  deviceId: string;
  time: string;
}

export function loadPrefs(): ReminderPrefs | null {
  try {
    return JSON.parse(localStorage.getItem(REMINDER_KEY) ?? 'null') as ReminderPrefs | null;
  } catch {
    return null;
  }
}
function savePrefs(p: ReminderPrefs | null) {
  try {
    if (p) localStorage.setItem(REMINDER_KEY, JSON.stringify(p));
    else localStorage.removeItem(REMINDER_KEY);
  } catch {
    /* private mode: the opt-in still works for this visit */
  }
}

/** Native Capacitor shell (window.Capacitor is injected by the shell, no web dependency on it). */
interface CapacitorGlobal {
  isNativePlatform?: () => boolean;
  getPlatform?: () => string;
  Plugins?: { LocalNotifications?: LocalNotificationsPlugin };
}
interface LocalNotificationsPlugin {
  requestPermissions: () => Promise<{ display: string }>;
  schedule: (o: { notifications: unknown[] }) => Promise<unknown>;
  cancel: (o: { notifications: { id: number }[] }) => Promise<unknown>;
}
const cap = (): CapacitorGlobal | undefined => (window as unknown as { Capacitor?: CapacitorGlobal }).Capacitor;
export const isNative = () => !!cap()?.isNativePlatform?.();

export function pushSupported(): boolean {
  return isNative() || ('serviceWorker' in navigator && 'PushManager' in window && 'Notification' in window);
}

function b64ToBytes(s: string): Uint8Array<ArrayBuffer> {
  const pad = '='.repeat((4 - (s.length % 4)) % 4);
  const raw = atob((s + pad).replace(/-/g, '+').replace(/_/g, '/'));
  return Uint8Array.from(raw, (c) => c.charCodeAt(0));
}

/** Web Push VAPID public key from the public config (`push.web_push_public_key`); null when push is not configured. */
async function vapidKey(): Promise<string | null> {
  try {
    const c = (await (await fetch('/v1/config')).json()) as { push?: { web_push_public_key?: string | null } };
    return c.push?.web_push_public_key ?? null;
  } catch {
    return null;
  }
}

async function post(path: string, method: string, body?: unknown): Promise<Response> {
  const token = readCookie('cs_csrf');
  return fetch(path, {
    method,
    credentials: 'include',
    headers: { ...(body ? { 'Content-Type': 'application/json' } : {}), ...(token ? { 'X-CSRF-Token': token } : {}) },
    body: body ? JSON.stringify(body) : undefined,
  });
}

/** PUT /v1/me/reminders: the opt-in and the local time of day, "HH:MM". */
async function putReminders(enabled: boolean, localTime: string): Promise<boolean> {
  try {
    return (await post('/v1/me/reminders', 'PUT', { enabled, local_time: localTime })).ok;
  } catch {
    return false;
  }
}

export type EnableResult = 'ok' | 'denied' | 'unsupported' | 'error';

/**
 * Opt in: ask permission, subscribe (Web Push, or the native local-notification plugin), register the
 * device with POST /v1/devices, then store the opt-in with PUT /v1/me/reminders. `time` is the learner's local reminder time, "HH:MM".
 */
export async function enableReminders(time: string, locale: string): Promise<EnableResult> {
  if (!pushSupported()) return 'unsupported';
  const time_zone = Intl.DateTimeFormat().resolvedOptions().timeZone;
  try {
    let body: Record<string, unknown>;
    const ln = cap()?.Plugins?.LocalNotifications;
    if (isNative() && ln) {
      if ((await ln.requestPermissions()).display !== 'granted') return 'denied';
      const platform = cap()?.getPlatform?.() === 'android' ? 'android' : 'ios';
      // Local daily notification now; the server token (APNs/FCM) is added when those senders exist.
      const [h, m] = time.split(':').map(Number);
      await ln.schedule({ notifications: [{ id: 1, title: 'Clearspeak', body: 'You have reviews due today.', schedule: { on: { hour: h, minute: m }, allowWhileIdle: true } }] });
      body = { platform, token: `local-${crypto.randomUUID()}`, locale, time_zone };
    } else {
      const perm = await Notification.requestPermission();
      if (perm !== 'granted') return 'denied';
      const reg = await navigator.serviceWorker.ready;
      const key = await vapidKey();
      if (!key) return 'error';
      const sub = (await reg.pushManager.getSubscription()) ?? (await reg.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: b64ToBytes(key) }));
      body = { platform: 'web', web_push_subscription: sub.toJSON(), locale, time_zone };
    }
    const res = await post('/v1/devices', 'POST', body);
    if (!res.ok) return 'error';
    if (!(await putReminders(true, time))) return 'error';
    const dev = (await res.json()) as { id?: string; device_id?: string };
    savePrefs({ deviceId: dev.id ?? dev.device_id ?? '', time });
    return 'ok';
  } catch {
    return 'error';
  }
}

export async function disableReminders(): Promise<void> {
  const p = loadPrefs();
  await putReminders(false, p?.time ?? '19:00');
  if (p?.deviceId) await post(`/v1/devices/${p.deviceId}`, 'DELETE').catch(() => undefined);
  const ln = cap()?.Plugins?.LocalNotifications;
  if (isNative() && ln) await ln.cancel({ notifications: [{ id: 1 }] }).catch(() => undefined);
  else if ('serviceWorker' in navigator) {
    const reg = await navigator.serviceWorker.getRegistration();
    await (await reg?.pushManager.getSubscription())?.unsubscribe().catch(() => undefined);
  }
  savePrefs(null);
}

/** Change the reminder time: only the preference changes, the device stays registered. */
export async function changeTime(time: string, locale: string): Promise<EnableResult> {
  const p = loadPrefs();
  if (!p) return enableReminders(time, locale);
  if (!(await putReminders(true, time))) return 'error';
  savePrefs({ ...p, time });
  const ln = cap()?.Plugins?.LocalNotifications;
  if (isNative() && ln) {
    const [h, m] = time.split(':').map(Number);
    await ln.schedule({ notifications: [{ id: 1, title: 'Clearspeak', body: 'You have reviews due today.', schedule: { on: { hour: h, minute: m }, allowWhileIdle: true } }] }).catch(() => undefined);
  }
  return 'ok';
}
