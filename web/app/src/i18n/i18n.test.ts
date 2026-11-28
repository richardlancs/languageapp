import { readdirSync, readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { IntlMessageFormat } from 'intl-messageformat';
import { afterEach, describe, expect, it } from 'vitest';
import { formatMoney, getLocale, registerCatalog, setLocale, t, translate } from './i18n';
import { localeFromNavigator, LOCALE_TAGS, matchLocale } from './locales';

const dir = resolve(process.cwd(), 'src/i18n/locales');
const load = (tag: string) => JSON.parse(readFileSync(resolve(dir, `${tag}.json`), 'utf8')) as Record<string, unknown>;
const en = load('en');
const enKeys = Object.keys(en).filter((k) => k !== '_meta');

/** Argument names used by an ICU message (nested plural/select included). */
function args(msg: string): string[] {
  const out = new Set<string>();
  const walk = (els: unknown[]) => {
    for (const el of els as { type: number; value?: string; options?: Record<string, { value: unknown[] }>; children?: unknown[] }[]) {
      if (el.type !== 0 && el.type !== 7 && typeof el.value === 'string') out.add(el.value);
      if (el.options) for (const o of Object.values(el.options)) walk(o.value);
      if (el.children) walk(el.children);
    }
  };
  walk(new IntlMessageFormat(msg, 'en').getAst() as unknown[]);
  return [...out].sort();
}

function sourceFiles(d: string): string[] {
  return readdirSync(d, { withFileTypes: true }).flatMap((e) => {
    const p = resolve(d, e.name);
    if (e.isDirectory()) return sourceFiles(p);
    return /\.tsx?$/.test(e.name) && !/\.test\./.test(e.name) ? [p] : [];
  });
}

afterEach(async () => {
  await setLocale('en', { persist: false });
});

describe('catalogs', () => {
  it('has a file for every UI locale, each marked as a machine draft', () => {
    const files = readdirSync(dir).filter((f) => f.endsWith('.json'));
    expect(files.sort()).toEqual(LOCALE_TAGS.map((l) => `${l}.json`).sort());
    for (const tag of LOCALE_TAGS.filter((l) => l !== 'en')) {
      expect(load(tag)._meta, tag).toMatchObject({ status: 'machine_draft', review_status: 'machine_draft' });
    }
  });

  it('every English message is valid ICU', () => {
    for (const k of enKeys) expect(() => args(en[k] as string), k).not.toThrow();
  });

  it.each(LOCALE_TAGS.filter((l) => l !== 'en'))('%s has every key, with the same placeholders', (tag) => {
    const cat = load(tag);
    const keys = Object.keys(cat).filter((k) => k !== '_meta');
    expect(keys.filter((k) => !(k in en)), 'extra keys').toEqual([]);
    expect(enKeys.filter((k) => !(k in cat)), 'missing keys').toEqual([]);
    for (const k of enKeys) expect(args(cat[k] as string), `${tag} ${k}`).toEqual(args(en[k] as string));
  });

  it('every t() key used in the source exists in en.json', () => {
    const missing: string[] = [];
    for (const f of sourceFiles(resolve(process.cwd(), 'src'))) {
      const s = readFileSync(f, 'utf8');
      for (const m of s.matchAll(/\bt{1,2}\(\s*'([a-zA-Z0-9_.]+)'/g)) if (!(m[1] in en)) missing.push(`${f}: ${m[1]}`);
      for (const m of s.matchAll(/\bt{1,2}\(\s*`([a-zA-Z0-9_.]+)\$\{/g)) if (!enKeys.some((k) => k.startsWith(m[1]))) missing.push(`${f}: ${m[1]}*`);
    }
    expect(missing).toEqual([]);
  });
});

describe('runtime', () => {
  it('formats plurals and falls back to English', () => {
    expect(t('speak.result.seconds', { s: 1 })).toBe('1 second');
    expect(t('speak.result.seconds', { s: 5 })).toBe('5 seconds');
    registerCatalog('ko', { 'nav.today': '오늘' });
    expect(translate('ko', 'nav.today')).toBe('오늘');
    expect(translate('ko', 'nav.practice')).toBe('Practice');
    expect(translate('ko', 'no.such.key')).toBe('no.such.key');
  });

  it('switches locale and sets <html lang>', async () => {
    await setLocale('ja', { persist: false });
    expect(getLocale()).toBe('ja');
    expect(document.documentElement.lang).toBe('ja');
    expect(t('nav.today')).not.toBe('Today');
  });

  it('formats zero-decimal currencies', () => {
    expect(formatMoney(1200, 'jpy')).toMatch(/1,200/);
    expect(formatMoney(999, 'usd')).toBe('$9.99');
  });

  it('maps browser languages to UI locales', () => {
    expect(matchLocale('zh-TW')).toBe('zh-Hant');
    expect(matchLocale('zh-HK')).toBe('zh-Hant');
    expect(matchLocale('yue')).toBe('zh-Hant');
    expect(matchLocale('zh-CN')).toBe('zh-Hans');
    expect(matchLocale('zh-Hant-CN')).toBe('zh-Hant');
    expect(matchLocale('hi-IN')).toBe('hi');
    expect(localeFromNavigator(['fr-FR', 'vi-VN'])).toBe('vi');
    expect(localeFromNavigator(['fr'])).toBe('en');
  });
});
