import { IntlMessageFormat, type PrimitiveType } from 'intl-messageformat';
import en from './locales/en.json';
import { isUiLocale, localeFromNavigator, type UiLocale } from './locales';

/**
 * ICU MessageFormat strings, one JSON file per locale in `./locales/<tag>.json`.
 * `en` is the source and is bundled; the others load on demand. A missing key falls back to `en`.
 *
 * `t()` works outside React (helpers such as `timeLeftText`) and reads the active locale;
 * components call `useT()` so they re-render when the locale changes.
 */
export type Messages = Record<string, string>;
/** A key of `locales/en.json`. Kept as `string` so parallel work can add keys; `keys.test.ts` checks every `t('…')` literal exists. */
export type MessageId = string;
export type MessageValues = Record<string, PrimitiveType>;

export const STORAGE_KEY = 'cs_ui_locale';

const loaders = import.meta.glob<{ default: Record<string, unknown> }>(['./locales/*.json', '!./locales/en.json']);

function strip(raw: Record<string, unknown>): Messages {
  const out: Messages = {};
  for (const [k, v] of Object.entries(raw)) if (k !== '_meta' && typeof v === 'string') out[k] = v;
  return out;
}

const EN: Messages = strip(en as Record<string, unknown>);
const catalogs = new Map<UiLocale, Messages>([['en', EN]]);
const formatters = new Map<string, IntlMessageFormat>();
const listeners = new Set<() => void>();
let current: UiLocale = 'en';
let generation = 0;

export function getLocale(): UiLocale {
  return current;
}

export function subscribe(fn: () => void): () => void {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

/** Loads a locale's catalog (cached). */
export async function loadLocale(tag: UiLocale): Promise<Messages> {
  const have = catalogs.get(tag);
  if (have) return have;
  const load = loaders[`./locales/${tag}.json`];
  const msgs = load ? strip((await load()).default) : {};
  catalogs.set(tag, msgs);
  return msgs;
}

/** Registers a catalog directly (tests, or a preloaded bundle). */
export function registerCatalog(tag: UiLocale, raw: Record<string, unknown>) {
  catalogs.set(tag, strip(raw));
  for (const k of [...formatters.keys()]) if (k.startsWith(`${tag}\u0000`)) formatters.delete(k);
}

function applyDocument(tag: UiLocale) {
  if (typeof document === 'undefined') return;
  document.documentElement.lang = tag;
  document.documentElement.dataset.locale = tag;
}

/** Switches the UI language. Resolves once the catalog is loaded and the UI re-rendered. */
export async function setLocale(tag: UiLocale, { persist = true }: { persist?: boolean } = {}): Promise<void> {
  const gen = ++generation;
  await loadLocale(tag);
  if (gen !== generation) return; // a later switch won
  current = tag;
  applyDocument(tag);
  if (persist) {
    try {
      localStorage.setItem(STORAGE_KEY, tag);
    } catch {
      // private mode: the choice lasts for this page only
    }
  }
  for (const fn of listeners) fn();
}

/** Stored choice, then the browser's languages, then `en`. */
export function initialLocale(): UiLocale {
  try {
    const saved = localStorage.getItem(STORAGE_KEY);
    if (isUiLocale(saved)) return saved;
  } catch {
    // ignore
  }
  return localeFromNavigator(typeof navigator !== 'undefined' ? navigator.languages : undefined);
}

function formatter(tag: UiLocale, id: string, msg: string): IntlMessageFormat | null {
  const key = `${tag}\u0000${id}`;
  let f = formatters.get(key);
  if (!f) {
    try {
      f = new IntlMessageFormat(msg, tag);
    } catch {
      return null;
    }
    formatters.set(key, f);
  }
  return f;
}

/** Formats message `id` in the active locale (falls back to English, then to the id itself). */
export function t(id: MessageId, values?: MessageValues): string {
  return translate(current, id, values);
}

export function translate(tag: UiLocale, id: MessageId, values?: MessageValues): string {
  const own = catalogs.get(tag)?.[id];
  const msg = own ?? EN[id];
  if (msg === undefined) return id;
  const f = formatter(own !== undefined ? tag : 'en', id, msg);
  if (!f) return msg;
  try {
    return String(f.format(values));
  } catch {
    return msg;
  }
}

/** Number in the active locale. */
export function formatNumber(n: number, opts?: Intl.NumberFormatOptions): string {
  return new Intl.NumberFormat(current, opts).format(n);
}

/** Date or time in the active locale. */
export function formatDate(d: Date | string | number, opts?: Intl.DateTimeFormatOptions): string {
  return new Intl.DateTimeFormat(current, opts).format(new Date(d));
}

/** Money from minor units (zero-decimal currencies such as JPY handled by Intl). */
export function formatMoney(amountMinor: number, currency: string): string {
  const cur = currency.toUpperCase();
  const digits = new Intl.NumberFormat('en', { style: 'currency', currency: cur }).resolvedOptions().maximumFractionDigits ?? 2;
  return new Intl.NumberFormat(current, { style: 'currency', currency: cur }).format(amountMinor / 10 ** digits);
}

/** Every key in the English source (for tests and the review list). */
export function englishKeys(): string[] {
  return Object.keys(EN);
}
