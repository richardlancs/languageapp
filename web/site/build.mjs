#!/usr/bin/env node
// Zero-dependency static build for the Clearspeak marketing site.
//   node build.mjs [--out <dir>]
// Env: SITE_API_BASE (default http://localhost:8080), SITE_APP_URL (default http://localhost:5173),
//      SITE_ORIGIN (absolute origin used for hreflang/canonical; default http://localhost:4174).
import { cp, mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { featureLines, interpolate, priceView, regionName } from './src/plans.js';

const ROOT = dirname(fileURLToPath(import.meta.url));

export const LOCALES = [
  { tag: 'en', name: 'English', region: 'default' },
  { tag: 'zh-Hans', name: '简体中文', region: 'CN' },
  { tag: 'zh-Hant', name: '繁體中文', region: 'TW' },
  { tag: 'ja', name: '日本語', region: 'JP' },
  { tag: 'ko', name: '한국어', region: 'KR' },
  { tag: 'vi', name: 'Tiếng Việt', region: 'VN' },
  { tag: 'hi', name: 'हिन्दी', region: 'IN' },
];
export const SOURCE_LOCALE = 'en';

/** page id -> path under the locale prefix */
export const PAGES = { home: '', pricing: 'pricing/', privacy: 'privacy/', notfound: '404.html' };

/** Strings the pricing script needs at runtime. */
const CLIENT_KEYS = [
  'pricing.per_month', 'pricing.per_year', 'pricing.price_free', 'pricing.price_none',
  'pricing.region_default', 'pricing.region_note', 'pricing.status_live', 'pricing.status_failed',
  'pricing.feature.attempts', 'pricing.feature.attempts_unlimited', 'pricing.feature.speech',
  'pricing.feature.speech_unlimited', 'pricing.feature.turns', 'pricing.feature.turns_unlimited',
  'pricing.feature.llm_coach', 'pricing.feature.weekly_report', 'pricing.feature.not_included',
];

const esc = (s) => String(s)
  .replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;')
  .replace(/"/g, '&quot;').replace(/'/g, '&#39;');

const placeholders = (s) => [...String(s).matchAll(/\{([a-zA-Z_]\w*)\}/g)].map((m) => m[1]).sort();

function normaliseUrl(name, value) {
  let u;
  try { u = new URL(value); } catch { throw new Error(`${name} is not a valid URL: ${value}`); }
  if (u.protocol !== 'http:' && u.protocol !== 'https:') throw new Error(`${name} must be http(s): ${value}`);
  return u.href.replace(/\/+$/, '');
}

/** Load every locale and fail on missing/extra keys, placeholder mismatch or missing _meta. */
export async function loadLocales(dir = join(ROOT, 'i18n')) {
  const out = {};
  for (const { tag } of LOCALES) {
    out[tag] = JSON.parse(await readFile(join(dir, `${tag}.json`), 'utf8'));
  }
  const errors = [];
  const sourceKeys = Object.keys(out[SOURCE_LOCALE]).filter((k) => k !== '_meta');
  for (const { tag } of LOCALES) {
    const s = out[tag];
    if (tag !== SOURCE_LOCALE) {
      const m = s._meta || {};
      if (m.status !== 'machine_draft' && m.status !== 'reviewed') errors.push(`${tag}: _meta.status missing`);
      if (!m.review_status) errors.push(`${tag}: _meta.review_status missing`);
    }
    for (const k of sourceKeys) {
      if (typeof s[k] !== 'string' || s[k].trim() === '') { errors.push(`${tag}: missing key "${k}"`); continue; }
      const want = placeholders(out[SOURCE_LOCALE][k]).join(',');
      const got = placeholders(s[k]).join(',');
      if (want !== got) errors.push(`${tag}: "${k}" placeholders {${got}} differ from en {${want}}`);
    }
    for (const k of Object.keys(s)) {
      if (k !== '_meta' && !sourceKeys.includes(k)) errors.push(`${tag}: unknown key "${k}"`);
    }
  }
  if (errors.length) throw new Error(`i18n check failed:\n  ${errors.join('\n  ')}`);
  return out;
}

/** Parse `--name: value;` pairs from tokens.css. */
function parseTokens(css) {
  const map = {};
  for (const m of css.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)) if (!(m[1] in map)) map[m[1]] = m[2].trim();
  return map;
}

const prefix = (tag) => (tag === SOURCE_LOCALE ? '/' : `/${tag}/`);
const pageHref = (tag, page) => prefix(tag) + PAGES[page];

function layout(ctx, page, { title, description, body, scripts = '' }) {
  const { tag, t, cfg, year } = ctx;
  const alternates = page === 'notfound' ? '' : [
    ...LOCALES.map((l) => `<link rel="alternate" hreflang="${l.tag}" href="${esc(cfg.siteOrigin + pageHref(l.tag, page))}">`),
    `<link rel="alternate" hreflang="x-default" href="${esc(cfg.siteOrigin + pageHref(SOURCE_LOCALE, page))}">`,
    `<link rel="canonical" href="${esc(cfg.siteOrigin + pageHref(tag, page))}">`,
  ].join('\n');
  // 404 pages still list alternates so every page carries all 7 hreflang links.
  const altNotFound = page !== 'notfound' ? '' : LOCALES.map((l) =>
    `<link rel="alternate" hreflang="${l.tag}" href="${esc(cfg.siteOrigin + pageHref(l.tag, page))}">`).join('\n');
  const robots = page === 'notfound' ? '<meta name="robots" content="noindex">' : '';
  const apiOrigin = new URL(cfg.apiBase).origin;
  const csp = `default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src ${apiOrigin}; base-uri 'none'; form-action 'none'; object-src 'none'`;
  const cur = (p) => (p === page ? ' aria-current="page"' : '');
  const langLinks = LOCALES.map((l) =>
    `<li><a href="${pageHref(l.tag, page === 'notfound' ? 'home' : page)}" lang="${l.tag}" hreflang="${l.tag}"${l.tag === tag ? ' aria-current="page"' : ''}>${esc(l.name)}</a></li>`,
  ).join('');

  return `<!doctype html>
<html lang="${tag}" dir="ltr">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="${esc(csp)}">
<title>${title}</title>
<meta name="description" content="${description}">
${robots}
<meta name="cs-api-base" content="${esc(cfg.apiBase)}">
<meta name="cs-app-url" content="${esc(cfg.appUrl)}">
${alternates}${altNotFound}
<link rel="icon" href="/assets/favicon.svg" type="image/svg+xml">
<link rel="stylesheet" href="/assets/tokens.css">
<link rel="stylesheet" href="/assets/site.css">
${scripts}
</head>
<body>
<a class="skip-link" href="#main">${t('skip')}</a>
<header class="site-header">
<div class="container">
<a class="brand" href="${pageHref(tag, 'home')}"${page === 'home' ? ' aria-current="page"' : ''}>${t('site.name')}</a>
<nav class="site-nav" aria-label="${t('nav.label')}">
<ul>
<li><a href="${pageHref(tag, 'pricing')}"${cur('pricing')}>${t('nav.pricing')}</a></li>
<li><a href="${pageHref(tag, 'privacy')}"${cur('privacy')}>${t('nav.privacy')}</a></li>
<li><a href="#languages">${t('nav.language')}</a></li>
<li><a class="button" href="${esc(cfg.appUrl)}/signup">${t('nav.signup')}</a></li>
</ul>
</nav>
</div>
</header>
<main id="main" tabindex="-1">
${body}
</main>
<footer class="site-footer">
<div class="container">
<nav id="languages" aria-labelledby="languages-heading">
<h2 id="languages-heading">${t('lang.label')}</h2>
<ul class="lang-list">${langLinks}</ul>
</nav>
<p>${t('footer.note')}</p>
<p>${t('footer.copyright', { year })}</p>
</div>
</footer>
</body>
</html>
`;
}

function homePage(ctx) {
  const { t, cfg, tag } = ctx;
  const feature = (k) => `<li class="card"><h3>${t(`home.features.${k}.title`)}</h3><p>${t(`home.features.${k}.body`)}</p></li>`;
  const body = `
<section class="hero container" aria-labelledby="hero-title">
<div class="hero-grid">
<div>
<h1 id="hero-title">${t('home.hero.title')}</h1>
<p class="lead">${t('home.hero.lead')}</p>
<p class="hero-note">${t('home.hero.note')}</p>
<div class="button-row">
<a class="button" href="${esc(cfg.appUrl)}/signup">${t('home.hero.cta')}</a>
<a class="button button-secondary" href="${pageHref(tag, 'pricing')}">${t('home.hero.secondary')}</a>
</div>
</div>
<img src="/assets/hero.svg" width="480" height="240" alt="${t('home.hero.img_alt')}">
</div>
</section>
<section class="section container" aria-labelledby="features-title">
<h2 id="features-title">${t('home.features.title')}</h2>
<ul class="card-grid">${['drills', 'speech', 'conversation', 'reports'].map(feature).join('')}</ul>
</section>
<section class="section container" aria-labelledby="how-title">
<h2 id="how-title">${t('home.how.title')}</h2>
<ol class="steps">${[1, 2, 3, 4].map((n) => `<li><span>${t(`home.how.step${n}`)}</span></li>`).join('')}</ol>
</section>
<section class="section container" aria-labelledby="who-title">
<h2 id="who-title">${t('home.who.title')}</h2>
<div class="prose">
<p>${t('home.who.body')}</p>
<p>${t('home.who.l1_intro')}</p>
<ul class="chips">${['zh', 'yue', 'ja', 'ko', 'vi', 'hi'].map((l) => `<li>${t(`l1.${l}`)}</li>`).join('')}</ul>
</div>
</section>
<section class="section container" aria-labelledby="privacy-title">
<h2 id="privacy-title">${t('home.privacy.title')}</h2>
<div class="prose">
<p>${t('home.privacy.body')}</p>
<p><a href="${pageHref(tag, 'privacy')}">${t('home.privacy.link')}</a></p>
</div>
</section>
<section class="section container" aria-labelledby="cta-title">
<h2 id="cta-title">${t('home.cta.title')}</h2>
<p class="prose">${t('home.cta.body')}</p>
<div class="button-row"><a class="button" href="${esc(cfg.appUrl)}/signup">${t('home.cta.button')}</a></div>
</section>`;
  return layout(ctx, 'home', { title: t('meta.home.title'), description: t('meta.home.description'), body });
}

function pricingPage(ctx) {
  const { t, s, cfg, tag, plans, region } = ctx;
  const card = (plan) => {
    const name = s[`pricing.plan.${plan.id}`] ?? plan.name;
    const view = priceView(plan, region, s, tag, { anyRegion: true });
    const regionNote = view.region ? interpolate(s['pricing.region_note'], { region: regionName(view.region, s, tag) }) : '';
    const cta = plan.id === 'free'
      ? `<a class="button" href="${esc(cfg.appUrl)}/signup">${t('pricing.cta.free')}</a>`
      : `<a class="button" href="${esc(cfg.appUrl)}/pricing">${t('pricing.cta.plus')}</a>`;
    const id = `plan-${esc(plan.id)}`;
    return `<article class="card plan" data-plan-id="${esc(plan.id)}" aria-labelledby="${id}">
<h2 id="${id}">${esc(name)}</h2>
<ul class="plan-prices" data-prices>${view.labels.map((l) => `<li>${esc(l)}</li>`).join('')}</ul>
<p class="plan-region" data-region${view.region ? '' : ' hidden'}>${esc(regionNote)}</p>
<h3 class="visually-hidden">${t('pricing.features_label', { plan: name })}</h3>
<ul class="plan-features" data-features>${featureLines(plan.entitlements, s, tag).map((l) => `<li>${esc(l)}</li>`).join('')}</ul>
${cta}
</article>`;
  };
  const clientStrings = Object.fromEntries(CLIENT_KEYS.map((k) => [k, s[k]]));
  // JSON in a non-executable script; `<` escaped so no string can close the tag.
  const json = JSON.stringify(clientStrings).replace(/</g, '\\u003c');
  const body = `
<div class="page-title container">
<h1>${t('pricing.title')}</h1>
<p class="lead">${t('pricing.lead')}</p>
<p class="notice" role="note">${t('pricing.placeholder_notice')}</p>
</div>
<section class="container" data-pricing data-source="static" aria-label="${t('pricing.title')}">
<p class="price-status" id="price-status" role="status">${t('pricing.status_static')}</p>
<div class="plans">${plans.map(card).join('\n')}</div>
<p><a href="${esc(cfg.appUrl)}/pricing">${t('pricing.compare')}</a></p>
</section>
<script type="application/json" id="cs-strings">${json}</script>`;
  return layout(ctx, 'pricing', {
    title: t('meta.pricing.title'),
    description: t('meta.pricing.description'),
    body,
    scripts: '<script type="module" src="/assets/site.js"></script>',
  });
}

function privacyPage(ctx) {
  const { t } = ctx;
  const li = (keys) => keys.map((k) => `<li>${t(k)}</li>`).join('');
  const body = `
<div class="page-title container">
<h1>${t('privacy.title')}</h1>
<p class="notice" role="note">${t('privacy.legal_notice')}</p>
</div>
<div class="container prose">
<section aria-labelledby="p-record"><h2 id="p-record">${t('privacy.record.title')}</h2>
<ul>${li(['privacy.record.voice', 'privacy.record.history', 'privacy.record.account'])}</ul></section>
<section aria-labelledby="p-consent"><h2 id="p-consent">${t('privacy.consent.title')}</h2>
<p>${t('privacy.consent.intro')}</p>
<ul>${li(['privacy.consent.processing', 'privacy.consent.storage', 'privacy.consent.training', 'privacy.consent.analytics'])}</ul>
<p>${t('privacy.consent.change')}</p></section>
<section aria-labelledby="p-rights"><h2 id="p-rights">${t('privacy.rights.title')}</h2>
<ul>${li(['privacy.rights.export', 'privacy.rights.delete'])}</ul></section>
<section aria-labelledby="p-pay"><h2 id="p-pay">${t('privacy.payments.title')}</h2>
<p>${t('privacy.payments.body')}</p></section>
</div>`;
  return layout(ctx, 'privacy', { title: t('meta.privacy.title'), description: t('meta.privacy.description'), body });
}

function notFoundPage(ctx) {
  const { t, tag } = ctx;
  const body = `
<div class="page-title container prose">
<h1>${t('notfound.title')}</h1>
<p>${t('notfound.body')}</p>
<p><a class="button" href="${pageHref(tag, 'home')}">${t('notfound.home')}</a></p>
</div>`;
  return layout(ctx, 'notfound', { title: t('meta.404.title'), description: t('meta.404.description'), body });
}

const RENDER = { home: homePage, pricing: pricingPage, privacy: privacyPage, notfound: notFoundPage };

export function outputPath(tag, page) {
  const rel = pageHref(tag, page).slice(1);
  return rel === '' || rel.endsWith('/') ? `${rel}index.html` : rel;
}

export async function build({
  outDir = join(ROOT, 'dist'),
  apiBase = process.env.SITE_API_BASE || 'http://localhost:8080',
  appUrl = process.env.SITE_APP_URL || 'http://localhost:5173',
  siteOrigin = process.env.SITE_ORIGIN || 'http://localhost:4174',
  year = new Date().getUTCFullYear(),
} = {}) {
  const cfg = {
    apiBase: normaliseUrl('SITE_API_BASE', apiBase),
    appUrl: normaliseUrl('SITE_APP_URL', appUrl),
    siteOrigin: new URL(normaliseUrl('SITE_ORIGIN', siteOrigin)).origin,
  };
  const locales = await loadLocales();
  const { plans } = JSON.parse(await readFile(join(ROOT, 'fixtures', 'plans.json'), 'utf8'));
  const tokensCss = await readFile(resolve(ROOT, '..', 'design', 'tokens.css'), 'utf8');
  const tokens = parseTokens(tokensCss);

  outDir = resolve(outDir);
  await rm(outDir, { recursive: true, force: true });
  await mkdir(join(outDir, 'assets'), { recursive: true });
  await writeFile(join(outDir, 'assets', 'tokens.css'), tokensCss);
  for (const f of ['site.css', 'site.js', 'plans.js']) await cp(join(ROOT, 'src', f), join(outDir, 'assets', f));
  const svg = (await readFile(join(ROOT, 'src', 'assets', 'hero.svg'), 'utf8')).replace(/%%(--[\w-]+)%%/g, (m, name) => {
    if (!(name in tokens)) throw new Error(`hero.svg uses unknown token ${name}`);
    return tokens[name];
  });
  await writeFile(join(outDir, 'assets', 'hero.svg'), svg);
  await writeFile(join(outDir, 'assets', 'favicon.svg'),
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><rect width="32" height="32" rx="8" fill="${tokens['--color-primary']}"/><path d="M9 20v-8M13 23V9M17 20v-8M21 17v-2" stroke="${tokens['--color-on-primary']}" stroke-width="2.5" stroke-linecap="round"/></svg>\n`);

  const written = [];
  for (const { tag, region } of LOCALES) {
    const s = locales[tag];
    const t = (key, vars) => {
      if (!(key in s)) throw new Error(`${tag}: no string "${key}"`);
      return esc(interpolate(s[key], vars));
    };
    const ctx = { tag, s, t, cfg, plans, region, year };
    for (const page of Object.keys(PAGES)) {
      const rel = outputPath(tag, page);
      const file = join(outDir, rel);
      await mkdir(dirname(file), { recursive: true });
      await writeFile(file, RENDER[page](ctx));
      written.push(rel);
    }
  }
  return { outDir, pages: written, config: cfg };
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const i = process.argv.indexOf('--out');
  build(i > 0 ? { outDir: process.argv[i + 1] } : {}).then(
    ({ outDir, pages, config }) => {
      console.log(`Built ${pages.length} pages for ${LOCALES.length} locales into ${outDir}`);
      console.log(`  API_BASE=${config.apiBase} APP_URL=${config.appUrl} SITE_ORIGIN=${config.siteOrigin}`);
    },
    (err) => { console.error(err.message); process.exit(1); },
  );
}
