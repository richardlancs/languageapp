// Pricing page enhancement: replace the build-time sample prices with live ones
// from GET {API_BASE}/v1/plans?region=XX. The static table stays if anything fails.
import { featureLines, interpolate, priceView, regionName } from './plans.js';

const LOCALE_REGION = { en: 'default', 'zh-Hans': 'CN', 'zh-Hant': 'TW', ja: 'JP', ko: 'KR', vi: 'VN', hi: 'IN' };
const REGION_RE = /^[A-Z]{2}$/;

function meta(name) {
  const el = document.querySelector(`meta[name="${name}"]`);
  return el ? el.getAttribute('content') : null;
}

export function detectRegion(search, languages, locale) {
  const q = new URLSearchParams(search).get('region');
  if (q && (REGION_RE.test(q.toUpperCase()) || q === 'default')) return q === 'default' ? q : q.toUpperCase();
  // Prefer a browser tag in the page's language (ko page + ko-KR), then the page
  // locale's usual region, then any browser region.
  const pageLang = new Intl.Locale(locale).language;
  const parsed = [];
  for (const tag of languages || []) {
    try { parsed.push(new Intl.Locale(tag)); } catch { /* ignore malformed tags */ }
  }
  const same = parsed.find((l) => l.language === pageLang && l.region && REGION_RE.test(l.region));
  if (same) return same.region;
  const own = LOCALE_REGION[locale];
  if (own && own !== 'default') return own;
  const any = parsed.find((l) => l.region && REGION_RE.test(l.region));
  return any ? any.region : 'default';
}

function fillList(ul, lines) {
  ul.replaceChildren(...lines.map((text) => {
    const li = document.createElement('li');
    li.textContent = text;
    return li;
  }));
}

async function loadPrices() {
  const root = document.querySelector('[data-pricing]');
  const stringsEl = document.getElementById('cs-strings');
  const apiBase = meta('cs-api-base');
  if (!root || !stringsEl || !apiBase) return;

  const strings = JSON.parse(stringsEl.textContent);
  const locale = document.documentElement.lang;
  const status = document.getElementById('price-status');
  const region = detectRegion(location.search, navigator.languages, locale);

  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), 6000);
  try {
    const url = `${apiBase}/v1/plans?region=${encodeURIComponent(region)}`;
    const res = await fetch(url, { credentials: 'omit', signal: ctrl.signal, headers: { Accept: 'application/json' } });
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    const body = await res.json();
    if (!body || !Array.isArray(body.plans)) throw new Error('bad shape');

    let updated = 0;
    for (const plan of body.plans) {
      const card = root.querySelector(`[data-plan-id="${CSS.escape(String(plan.id))}"]`);
      if (!card) continue;
      const view = priceView(plan, region, strings, locale);
      fillList(card.querySelector('[data-prices]'), view.labels);
      const note = card.querySelector('[data-region]');
      note.textContent = view.region ? interpolate(strings['pricing.region_note'], { region: regionName(view.region, strings, locale) }) : '';
      note.hidden = !view.region;
      fillList(card.querySelector('[data-features]'), featureLines(plan.entitlements, strings, locale));
      updated += 1;
    }
    if (!updated) throw new Error('no known plans');
    root.dataset.source = 'live';
    status.textContent = interpolate(strings['pricing.status_live'], { region: regionName(region, strings, locale) });
  } catch {
    root.dataset.source = 'static';
    status.textContent = strings['pricing.status_failed'];
  } finally {
    clearTimeout(timer);
  }
}

if (typeof document !== 'undefined') loadPrices();
