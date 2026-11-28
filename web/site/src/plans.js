// Shared by the build (Node) and the pricing page (browser). No dependencies.
// Plan shape: GET /v1/plans in openapi/openapi.yaml.

/** Replace ICU-style `{name}` placeholders. Unknown names are left as-is. */
export function interpolate(template, vars = {}) {
  return String(template).replace(/\{([a-zA-Z_][\w]*)\}/g, (m, name) =>
    Object.prototype.hasOwnProperty.call(vars, name) ? String(vars[name]) : m,
  );
}

/** Number of minor-unit digits for an ISO 4217 code (0 for JPY, KRW, VND...). */
export function currencyDigits(currency) {
  return new Intl.NumberFormat('en', { style: 'currency', currency: currency.toUpperCase() })
    .resolvedOptions().maximumFractionDigits;
}

/**
 * Format `amount_minor` (smallest unit; whole units for zero-decimal currencies)
 * in `locale`. `currency` may be lowercase as the API returns it.
 */
export function formatPrice(amountMinor, currency, locale) {
  const code = currency.toUpperCase();
  const digits = currencyDigits(code);
  const value = amountMinor / 10 ** digits;
  const whole = Number.isInteger(value);
  return new Intl.NumberFormat(locale, {
    style: 'currency',
    currency: code,
    minimumFractionDigits: whole ? 0 : digits,
    maximumFractionDigits: digits,
  }).format(value);
}

export function formatNumber(n, locale) {
  return new Intl.NumberFormat(locale).format(n);
}

/** Prices for `region`, else the `default` region's, else an empty list. */
export function pricesForRegion(plan, region) {
  const prices = plan.prices || [];
  const exact = prices.filter((p) => p.region === region);
  if (exact.length) return exact;
  return prices.filter((p) => p.region === 'default');
}

/** One label per price, for example "¥1,200 / month". */
export function priceLabels(prices, strings, locale) {
  return prices.map((p) =>
    interpolate(p.interval === 'year' ? strings['pricing.per_year'] : strings['pricing.per_month'], {
      price: formatPrice(p.amount_minor, p.currency, locale),
    }),
  );
}

/**
 * What to show in a plan's price slot. `anyRegion` (build-time sample table)
 * falls back to the first region the plan has a price for.
 * Returns { labels: string[], region: string|null } (region the prices are for).
 */
export function priceView(plan, region, strings, locale, { anyRegion = false } = {}) {
  const all = plan.prices || [];
  if (!all.length) {
    return { labels: [strings[plan.id === 'free' ? 'pricing.price_free' : 'pricing.price_none']], region: null };
  }
  let prices = pricesForRegion(plan, region);
  if (!prices.length && anyRegion) prices = all.filter((p) => p.region === all[0].region);
  if (!prices.length) return { labels: [strings['pricing.price_none']], region: null };
  return { labels: priceLabels(prices, strings, locale), region: prices[0].region };
}

/** Feature lines from entitlements. `null` limit means unlimited. */
export function featureLines(entitlements, strings, locale) {
  const e = entitlements || {};
  const n = (v) => formatNumber(v, locale);
  const lines = [];
  lines.push(
    e.daily_attempts == null
      ? strings['pricing.feature.attempts_unlimited']
      : interpolate(strings['pricing.feature.attempts'], { count: n(e.daily_attempts) }),
  );
  lines.push(
    e.daily_free_speech_s == null
      ? strings['pricing.feature.speech_unlimited']
      : interpolate(strings['pricing.feature.speech'], {
          minutes: n(Math.round(e.daily_free_speech_s / 60)),
        }),
  );
  lines.push(
    e.daily_conversation_turns == null
      ? strings['pricing.feature.turns_unlimited']
      : interpolate(strings['pricing.feature.turns'], { count: n(e.daily_conversation_turns) }),
  );
  for (const [flag, key] of [
    ['llm_coach', 'pricing.feature.llm_coach'],
    ['weekly_report', 'pricing.feature.weekly_report'],
  ]) {
    lines.push(
      e[flag]
        ? strings[key]
        : interpolate(strings['pricing.feature.not_included'], { feature: strings[key] }),
    );
  }
  return lines;
}

/** Region name in `locale`, or the localised "your region" for `default`. */
export function regionName(region, strings, locale) {
  if (region === 'default') return strings['pricing.region_default'];
  try {
    return new Intl.DisplayNames([locale], { type: 'region' }).of(region) || region;
  } catch {
    return region;
  }
}
