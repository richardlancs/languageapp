import { test, before, after } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, readFile, rm, stat, writeFile, cp } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { build, loadLocales, LOCALES, PAGES, SOURCE_LOCALE, outputPath } from '../build.mjs';
import { formatPrice, currencyDigits, featureLines, priceView } from '../src/plans.js';
import { detectRegion } from '../src/site.js';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');
let out;
let result;

before(async () => {
  out = await mkdtemp(join(tmpdir(), 'cs-site-'));
  result = await build({ outDir: out, apiBase: 'http://api.test:8080/', appUrl: 'http://app.test:5173', siteOrigin: 'https://clearspeak.test' });
});
after(async () => { await rm(out, { recursive: true, force: true }); });

const read = (rel) => readFile(join(out, rel), 'utf8');
const count = (html, re) => (html.match(re) || []).length;

test('every locale has every source key and a machine_draft _meta', async () => {
  const locales = await loadLocales();
  const keys = Object.keys(locales[SOURCE_LOCALE]).filter((k) => k !== '_meta');
  for (const { tag } of LOCALES) {
    for (const k of keys) assert.equal(typeof locales[tag][k], 'string', `${tag} missing ${k}`);
    if (tag !== SOURCE_LOCALE) {
      assert.equal(locales[tag]._meta.status, 'machine_draft');
      assert.equal(locales[tag]._meta.review_status, 'machine_draft');
    }
  }
});

test('build fails when a locale misses a key', async () => {
  const dir = await mkdtemp(join(tmpdir(), 'cs-i18n-'));
  try {
    await cp(join(ROOT, 'i18n'), dir, { recursive: true });
    const ja = JSON.parse(await readFile(join(dir, 'ja.json'), 'utf8'));
    delete ja['nav.pricing'];
    await writeFile(join(dir, 'ja.json'), JSON.stringify(ja));
    await assert.rejects(loadLocales(dir), /ja: missing key "nav\.pricing"/);
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});

test('every page exists per locale with lang, one h1, main, alt text and 7 hreflang links', async () => {
  assert.equal(result.pages.length, LOCALES.length * Object.keys(PAGES).length);
  for (const { tag } of LOCALES) {
    for (const page of Object.keys(PAGES)) {
      const rel = outputPath(tag, page);
      const html = await read(rel);
      assert.match(html, new RegExp(`<html lang="${tag}"`), `${rel} lang`);
      assert.equal(count(html, /<h1[\s>]/g), 1, `${rel} h1 count`);
      assert.equal(count(html, /<main[\s>]/g), 1, `${rel} main`);
      assert.match(html, /<a class="skip-link" href="#main">/, `${rel} skip link`);
      for (const img of html.match(/<img\b[^>]*>/g) || []) {
        assert.match(img, /\balt="[^"]+"/, `${rel} img alt: ${img}`);
      }
      for (const l of LOCALES) {
        assert.match(html, new RegExp(`<link rel="alternate" hreflang="${l.tag}" href="https://clearspeak\\.test/`), `${rel} hreflang ${l.tag}`);
        assert.match(html, new RegExp(`<a href="[^"]*" lang="${l.tag}" hreflang="${l.tag}"`), `${rel} switcher ${l.tag}`);
      }
      assert.match(html, /<meta name="cs-api-base" content="http:\/\/api\.test:8080">/, `${rel} api meta`);
      assert.match(html, /<meta name="cs-app-url" content="http:\/\/app\.test:5173">/, `${rel} app meta`);
    }
  }
});

test('tokens.css is copied unchanged from web/design', async () => {
  const src = await readFile(join(ROOT, '..', 'design', 'tokens.css'), 'utf8');
  assert.equal(await read('assets/tokens.css'), src);
  for (const f of ['assets/site.css', 'assets/site.js', 'assets/plans.js', 'assets/hero.svg']) await stat(join(out, f));
  assert.doesNotMatch(await read('assets/hero.svg'), /%%/);
});

test('pricing page has fallback prices, placeholder notice and app CTAs', async () => {
  const html = await read('pricing/index.html');
  assert.match(html, /data-plan-id="free"/);
  assert.match(html, /data-plan-id="plus"/);
  assert.match(html, /¥1,200 \/ month/);
  assert.match(html, /Prices are placeholders/);
  assert.match(html, /href="http:\/\/app\.test:5173\/signup"/);
  assert.match(html, /href="http:\/\/app\.test:5173\/pricing"/);
  assert.match(html, /Unlimited practice attempts/);
  assert.match(html, /30 practice attempts a day/);
  assert.match(html, /<script type="module" src="\/assets\/site\.js">/);
  const ja = await read('ja/pricing/index.html');
  assert.match(ja, /￥1,200 \/ 月/);
});

test('no {placeholder} left unreplaced in output text', async () => {
  for (const rel of result.pages) {
    // Runtime templates for the pricing script live in the JSON <script>; strip it.
    const html = (await read(rel)).replace(/<script type="application\/json"[\s\S]*?<\/script>/g, '');
    assert.doesNotMatch(html, /\{[a-zA-Z_]\w*\}/, rel);
  }
});

test('price formatter handles decimal and zero-decimal currencies', () => {
  assert.equal(currencyDigits('jpy'), 0);
  assert.equal(currencyDigits('usd'), 2);
  assert.equal(formatPrice(1200, 'jpy', 'en'), '¥1,200');
  assert.equal(formatPrice(1200, 'jpy', 'ja'), '￥1,200');
  assert.equal(formatPrice(999, 'usd', 'en'), '$9.99');
  assert.equal(formatPrice(1000, 'usd', 'en'), '$10');
  assert.equal(formatPrice(9900, 'krw', 'ko'), '₩9,900');
  assert.match(formatPrice(499, 'eur', 'vi'), /^4,99\s€$/);
});

test('feature lines treat null as unlimited and price view falls back', () => {
  const s = {};
  return loadLocales().then((loc) => {
    Object.assign(s, loc.en);
    const lines = featureLines({ daily_attempts: null, daily_free_speech_s: 180, daily_conversation_turns: 10, llm_coach: false, weekly_report: true }, s, 'en');
    assert.deepEqual(lines, ['Unlimited practice attempts', '3 minutes of free speech a day', '10 conversation turns a day', 'Not included: AI coach explanations', 'Weekly progress report']);
    const plus = { id: 'plus', prices: [{ region: 'default', currency: 'usd', amount_minor: 999, interval: 'month' }, { region: 'JP', currency: 'jpy', amount_minor: 12000, interval: 'year' }] };
    assert.deepEqual(priceView(plus, 'JP', s, 'en'), { labels: ['¥12,000 / year'], region: 'JP' });
    assert.deepEqual(priceView(plus, 'KR', s, 'en'), { labels: ['$9.99 / month'], region: 'default' });
    assert.deepEqual(priceView({ id: 'plus', prices: [] }, 'KR', s, 'en').labels, ['Not yet available in your region']);
    assert.deepEqual(priceView({ id: 'free', prices: [] }, 'KR', s, 'en').labels, ['No cost']);
  });
});

test('region detection: query, then browser locale, then page locale', () => {
  assert.equal(detectRegion('?region=kr', ['ja-JP'], 'ja'), 'KR');
  assert.equal(detectRegion('?region=<x>', ['en-GB'], 'en'), 'GB');
  assert.equal(detectRegion('', ['ja'], 'ja'), 'JP');
  assert.equal(detectRegion('', [], 'en'), 'default');
  assert.equal(detectRegion('', ['en-US'], 'ko'), 'KR');
  assert.equal(detectRegion('', ['zh-HK'], 'zh-Hant'), 'HK');
  assert.equal(detectRegion('', ['en-US'], 'en'), 'US');
});
