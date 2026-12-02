import { useEffect, useState, type ReactNode } from 'react';
import { Link, useSearchParams } from 'react-router';
import { api, call, toApiError } from '../api/client';
import type { BillingInterval, EntitlementState, Plan, PlanPrice } from '../api/types';
import { useAuth } from '../auth/AuthContext';
import { ErrorNotice, PageSkeleton, RadioCards } from '../components/ui';
import { formatDate, formatMoney, formatNumber, t } from '../i18n/i18n';
import { useT } from '../i18n/useT';
import { ProgressBar } from '../session/parts';

/** Leaves the app for a provider-hosted page (checkout or portal). Only http(s) URLs. */
export const navigation = {
  assign(url: string) {
    window.location.assign(url);
  },
};

export function safeRedirect(url: string): boolean {
  try {
    const u = new URL(url, window.location.origin);
    if (u.protocol !== 'https:' && u.protocol !== 'http:') return false;
    navigation.assign(u.toString());
    return true;
  } catch {
    return false;
  }
}

/** Price for an interval and region (falls back to `default`, then to any region). */
export function priceFor(plan: Plan, interval: BillingInterval, region: string | null): PlanPrice | null {
  const ofInterval = plan.prices.filter((p) => p.interval === interval);
  return ofInterval.find((p) => p.region === region) ?? ofInterval.find((p) => p.region === 'default') ?? ofInterval[0] ?? null;
}

export function limitText(n: number | null, unit: 'attempts' | 'seconds' | 'turns'): string {
  if (n === null) return t(`billing.unlimited.${unit}`);
  if (unit === 'seconds') return t('billing.limit.minutes', { n: Math.round(n / 60) });
  return t(`billing.limit.${unit}`, { n });
}

export function PlanCard({ plan, interval, region, action }: { plan: Plan; interval: BillingInterval; region: string | null; action: ReactNode }) {
  const { t: tt } = useT();
  const price = plan.id === 'free' ? null : priceFor(plan, interval, region);
  const e = plan.entitlements;
  return (
    <article className="card stack" aria-labelledby={`plan-${plan.id}`} data-plan={plan.id}>
      <h2 id={`plan-${plan.id}`} style={{ margin: 0 }}>
        {tt(`billing.plan.${plan.id}`)}
      </h2>
      <p style={{ fontSize: 'var(--font-size-xl)', fontWeight: 650, margin: 0 }}>
        {plan.id === 'free'
          ? tt('billing.price.free')
          : price
            ? tt(`billing.price.per.${price.interval}`, { price: formatMoney(price.amount_minor, price.currency) })
            : tt('billing.price.unavailable')}
      </p>
      <ul>
        <li>{limitText(e.daily_attempts, 'attempts')}</li>
        <li>{limitText(e.daily_free_speech_s, 'seconds')}</li>
        <li>{limitText(e.daily_conversation_turns, 'turns')}</li>
        {e.llm_coach ? <li>{tt('billing.feature.coach')}</li> : null}
        {e.weekly_report ? <li>{tt('billing.feature.report')}</li> : null}
      </ul>
      {action}
    </article>
  );
}

/** /pricing: plans with regional prices; Plus goes to a hosted (test-mode) checkout. */
export function PricingPage() {
  const { t: tt } = useT();
  const { me } = useAuth();
  const [params] = useSearchParams();
  const [plans, setPlans] = useState<Plan[] | null>(null);
  const [interval, setInterval] = useState<BillingInterval>('month');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const region = params.get('region') ?? me?.country_code ?? null;

  useEffect(() => {
    let off = false;
    call(api.GET('/v1/plans', { params: { query: region ? { region } : {} } }))
      .then((p) => !off && setPlans(p.plans))
      .catch((e) => !off && (setPlans([]), setError(toApiError(e).code)));
    return () => {
      off = true;
    };
  }, [region]);

  async function checkout() {
    setBusy(true);
    setError(null);
    try {
      const r = await call(
        api.POST('/v1/billing/checkout', { body: { plan_id: 'plus', interval, region }, headers: { 'Idempotency-Key': crypto.randomUUID() } }),
      );
      if (!safeRedirect(r.url)) setError('internal');
    } catch (e) {
      setError(toApiError(e).code);
      setBusy(false);
    }
  }

  const status = params.get('checkout');
  return (
    <section aria-labelledby="price-h">
      <h1 id="price-h">{tt('billing.pricing.title')}</h1>
      <p className="lead">{tt('billing.pricing.lead')}</p>
      {status === 'success' ? (
        <div className="notice" role="status">
          {tt('billing.checkout.success')}
        </div>
      ) : status === 'cancel' ? (
        <div className="notice" role="status">
          {tt('billing.checkout.cancel')}
        </div>
      ) : null}
      <RadioCards
        legend={tt('billing.interval.legend')}
        name="interval"
        value={interval}
        onChange={setInterval}
        options={[
          { value: 'month', label: tt('billing.interval.month') },
          { value: 'year', label: tt('billing.interval.year') },
        ]}
      />
      {error ? <ErrorNotice code={error} /> : null}
      {plans === null ? (
        <PageSkeleton label={tt('shell.loading')} />
      ) : (
        <div className="stack" style={{ marginTop: 16 }}>
          {plans.map((p) => (
            <PlanCard
              key={p.id}
              plan={p}
              interval={interval}
              region={region}
              action={
                p.id === 'free' ? (
                  me ? null : (
                    <Link className="btn" to="/signup">
                      {tt('billing.startFree')}
                    </Link>
                  )
                ) : me?.plan_id === 'plus' ? (
                  <Link className="btn" to="/account/billing">
                    {tt('billing.manage')}
                  </Link>
                ) : me ? (
                  <button type="button" className="btn primary" disabled={busy} onClick={() => void checkout()}>
                    {busy ? tt('billing.redirecting') : tt('billing.upgrade')}
                  </button>
                ) : (
                  <Link className="btn primary" to="/signup">
                    {tt('billing.signUpFirst')}
                  </Link>
                )
              }
            />
          ))}
        </div>
      )}
      <p className="muted">{tt('billing.testMode')}</p>
    </section>
  );
}

/** /account/billing: plan state, today's usage, portal link. */
export function BillingPage() {
  const { t: tt } = useT();
  const [state, setState] = useState<EntitlementState | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let off = false;
    call(api.GET('/v1/billing/entitlements'))
      .then((s) => !off && setState(s))
      .catch((e) => !off && setError(toApiError(e).code));
    return () => {
      off = true;
    };
  }, []);

  async function portal() {
    setBusy(true);
    setError(null);
    try {
      const r = await call(api.POST('/v1/billing/portal'));
      if (!safeRedirect(r.url)) setError('internal');
    } catch (e) {
      setError(toApiError(e).code);
      setBusy(false);
    }
  }

  // Keep the page heading while loading or failing, so the page always has an h1.
  if (!state)
    return (
      <section aria-labelledby="bill-h">
        <h1 id="bill-h">{tt('billing.account.title')}</h1>
        {error ? <ErrorNotice code={error} /> : <PageSkeleton label={tt('shell.loading')} />}
      </section>
    );
  const sub = state.subscription;
  return (
    <section aria-labelledby="bill-h">
      <h1 id="bill-h">{tt('billing.account.title')}</h1>
      <div className="card" data-testid="plan-state">
        <p style={{ marginTop: 0 }}>
          {tt('billing.account.plan', { plan: tt(`billing.plan.${state.plan_id}`) })}
        </p>
        {sub ? (
          <p className="muted">
            {tt(`billing.status.${sub.status}`)}
            {' · '}
            {sub.cancel_at_period_end
              ? tt('billing.account.endsOn', { date: formatDate(sub.current_period_end, { dateStyle: 'medium' }) })
              : tt('billing.account.renewsOn', { date: formatDate(sub.current_period_end, { dateStyle: 'medium' }) })}
          </p>
        ) : null}
      </div>
      <h2>{tt('billing.account.usage')}</h2>
      {state.usage.map((u) => (
        <div className="card" key={u.kind}>
          {u.limit === null ? (
            <p style={{ margin: 0 }}>
              {tt(`billing.usage.${u.kind}`)}: {formatNumber(u.used)} ({tt('billing.usage.noLimit')})
            </p>
          ) : (
            <ProgressBar
              value={u.limit ? Math.min(1, u.used / u.limit) : 1}
              label={tt(`billing.usage.${u.kind}`)}
              text={tt('billing.usage.text', { used: u.used, limit: u.limit })}
            />
          )}
          <p className="muted" style={{ marginBottom: 0 }}>
            <span>{tt(`billing.usage.${u.kind}`)}</span>
            {' · '}
            {tt('billing.usage.text', { used: u.used, limit: u.limit ?? '∞' })}
            {' · '}
            {tt('billing.usage.resets', { time: formatDate(u.resets_at, { timeStyle: 'short' }) })}
          </p>
        </div>
      ))}
      {error ? <ErrorNotice code={error} /> : null}
      <div className="actions">
        {sub ? (
          <button type="button" className="btn primary" disabled={busy} onClick={() => void portal()}>
            {busy ? tt('billing.redirecting') : tt('billing.portal')}
          </button>
        ) : (
          <Link className="btn primary" to="/pricing">
            {tt('billing.seePlans')}
          </Link>
        )}
      </div>
      <p className="muted">{tt('billing.testMode')}</p>
    </section>
  );
}
