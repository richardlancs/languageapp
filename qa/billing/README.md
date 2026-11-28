# Billing QA (P3-BE-1)

Stripe is **test mode only**. Nothing here needs a Stripe account or key:

- `stripe/stripe-mock` (Docker, MIT) answers the REST calls (checkout, portal). It is stateless, so
  subscription lifecycle changes are driven by the signed event templates in `fixtures/`.
- `fixtures/*.json` are Stripe event bodies with `{{PLACEHOLDERS}}`; the tests fill them and sign
  them with a test secret (`whsec_test_fixture_secret`) via `clearspeak_billing::sign_webhook`.
- `run_e2e.sh` starts stripe-mock on 127.0.0.1:12111, runs `cargo test -p clearspeak-billing`
  against Postgres `cs3_billing` (schema reset on each run), and removes the container.

Covered: checkout -> `checkout.session.completed` + `invoice.paid` -> active -> monthly-to-yearly
upgrade -> `invoice.payment_failed` (past_due keeps access) -> recovery -> cancel at period end ->
`customer.subscription.deleted` -> free; duplicate delivery, stale event, bad/old signature,
out-of-order (deferred) events; free-tier daily attempt limit with learner-timezone reset and a
50-way concurrent consume.

Person-only steps for real test mode: create a Stripe account (test mode), copy the test secret key
(`sk_test_...`) to `STRIPE_SECRET_KEY`, create a Plus product with monthly/yearly prices and set
`STRIPE_PRICE_PLUS_MONTH_DEFAULT` etc. (optional: without them checkout uses inline `price_data`),
run `stripe listen --forward-to localhost:<port>/v1/billing/webhooks/stripe` and put its `whsec_...`
in `STRIPE_WEBHOOK_SECRET`, and configure the customer portal in the dashboard.
