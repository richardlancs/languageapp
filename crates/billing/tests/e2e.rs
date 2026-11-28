//! End-to-end billing tests: Postgres (`cs3_billing`) + `stripe/stripe-mock` on
//! 127.0.0.1:12111 + signed fixture webhooks from `qa/billing/fixtures/`.
//! Run: `qa/billing/run_e2e.sh` (starts and removes the stripe-mock container).
//! Without Postgres or stripe-mock the tests skip, unless `BILLING_E2E_REQUIRED=1`.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use clearspeak_billing::{
    BillingError, BillingService, QuotaError, StripeProvider, WebhookOutcome, catalogue,
    http::webhook_router, sign_webhook,
};
use clearspeak_domain::{BillingInterval, PlanId, SubscriptionStatus, UsageKind};
use sqlx::PgPool;
use std::sync::Arc;
use time::OffsetDateTime;
use tower::ServiceExt;
use uuid::Uuid;

const SECRET: &str = "whsec_test_fixture_secret";
const DB: &str = "postgres://richardlan@localhost/cs3_billing";
const STRIPE_MOCK: &str = "http://127.0.0.1:12111";

static SETUP: tokio::sync::OnceCell<bool> = tokio::sync::OnceCell::const_new();

async fn pool() -> Option<PgPool> {
    let url = std::env::var("BILLING_TEST_DATABASE_URL").unwrap_or(DB.into());
    let ready = SETUP
        .get_or_init(|| async {
            let required = std::env::var("BILLING_E2E_REQUIRED").as_deref() == Ok("1");
            let skip = |why: &str| {
                assert!(!required, "BILLING_E2E_REQUIRED=1 but {why}");
                eprintln!("SKIP billing e2e: {why}");
                false
            };
            let mock_up = reqwest::Client::new()
                .get(format!("{STRIPE_MOCK}/v1/customers"))
                .bearer_auth("sk_test_x")
                .send()
                .await
                .is_ok();
            if !mock_up {
                return skip("stripe-mock not reachable on 127.0.0.1:12111");
            }
            let url = std::env::var("BILLING_TEST_DATABASE_URL").unwrap_or(DB.into());
            let Ok(pool) = PgPool::connect(&url).await else {
                return skip("cs3_billing database not reachable");
            };
            sqlx::raw_sql("DROP SCHEMA public CASCADE; CREATE SCHEMA public;")
                .execute(&pool)
                .await
                .unwrap();
            clearspeak_store::MIGRATOR.run(&pool).await.unwrap();
            true
        })
        .await;
    // A pool per test: each #[tokio::test] has its own runtime.
    if *ready {
        PgPool::connect(&url).await.ok()
    } else {
        None
    }
}

async fn new_user(pool: &PgPool) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, email) VALUES ($1, $2)")
        .bind(id)
        .bind(format!("{id}@example.test"))
        .execute(pool)
        .await
        .unwrap();
    id
}

fn service(pool: PgPool) -> BillingService {
    let provider = StripeProvider::new(STRIPE_MOCK, "sk_test_fixture", catalogue()).unwrap();
    BillingService::new(pool, Arc::new(provider), SECRET, catalogue())
}

fn fixture(name: &str, vars: &[(&str, String)]) -> Vec<u8> {
    let path = format!(
        "{}/../../qa/billing/fixtures/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut s = std::fs::read_to_string(path).unwrap();
    for (k, v) in vars {
        s = s.replace(&format!("{{{{{k}}}}}"), v);
    }
    assert!(!s.contains("{{"), "unfilled placeholder in {name}: {s}");
    serde_json::from_str::<serde_json::Value>(&s).expect("fixture is valid JSON");
    s.into_bytes()
}

/// Per-test identifiers shared by the fixtures of one learner.
struct Ids {
    user: Uuid,
    customer: String,
    sub: String,
}

impl Ids {
    fn new(user: Uuid) -> Self {
        let tag = user.simple().to_string();
        Self {
            user,
            customer: format!("cus_{}", &tag[..14]),
            sub: format!("sub_{}", &tag[..14]),
        }
    }
    fn vars(&self, created: i64, extra: &[(&str, String)]) -> Vec<(&'static str, String)> {
        let mut v = vec![
            ("EVENT_ID", format!("evt_{}", Uuid::new_v4().simple())),
            ("CREATED", created.to_string()),
            ("USER_ID", self.user.to_string()),
            ("CUSTOMER", self.customer.clone()),
            ("SUB", self.sub.clone()),
            ("INTERVAL", "month".into()),
            ("STATUS", "active".into()),
            ("CANCEL_AT_PERIOD_END", "false".into()),
            ("PERIOD_END", (created + 30 * 86_400).to_string()),
            ("PRICE", "price_unmapped".into()),
        ];
        for (k, val) in extra {
            let k: &'static str = Box::leak(k.to_string().into_boxed_str());
            v.retain(|(n, _)| *n != k);
            v.push((k, val.clone()));
        }
        v
    }
}

async fn send(svc: &BillingService, body: &[u8], now: OffsetDateTime) -> WebhookOutcome {
    let sig = sign_webhook(body, SECRET, now.unix_timestamp());
    svc.handle_webhook(body, &sig, now).await.unwrap()
}

async fn plan_of(svc: &BillingService, user: Uuid) -> (PlanId, Option<SubscriptionStatus>) {
    let st = svc
        .entitlement_state(user, None, OffsetDateTime::now_utc())
        .await
        .unwrap();
    (st.plan_id, st.subscription.map(|s| s.status))
}

#[tokio::test]
async fn purchase_upgrade_cancel_flow() {
    let Some(pool) = pool().await else { return };
    let svc = service(pool.clone());
    let user = new_user(&pool).await;
    let ids = Ids::new(user);
    let now = OffsetDateTime::now_utc();
    let t = now.unix_timestamp();

    // Free before purchase.
    assert_eq!(plan_of(&svc, user).await, (PlanId::Free, None));

    // 1. Checkout against stripe-mock.
    let cs = svc
        .create_checkout(
            user,
            PlanId::Plus,
            BillingInterval::Month,
            "JP",
            "http://localhost:5173/account?ok=1",
            "http://localhost:5173/pricing",
        )
        .await
        .unwrap();
    assert!(
        cs.id.starts_with("cs_test_") && cs.url.starts_with("https://"),
        "{cs:?}"
    );
    // Portal needs a customer first.
    assert_eq!(
        svc.create_portal(user, "http://localhost:5173/account")
            .await,
        Err(BillingError::NoCustomer)
    );

    // 2. checkout.session.completed + invoice.paid -> active.
    let out = send(
        &svc,
        &fixture("checkout.session.completed", &ids.vars(t, &[])),
        now,
    )
    .await;
    assert!(
        matches!(
            out,
            WebhookOutcome::Applied {
                status: SubscriptionStatus::Active,
                plan_id: PlanId::Plus,
                ..
            }
        ),
        "{out:?}"
    );
    let paid = fixture("invoice.paid", &ids.vars(t + 1, &[]));
    assert!(matches!(
        send(&svc, &paid, now).await,
        WebhookOutcome::Applied { .. }
    ));
    assert_eq!(
        plan_of(&svc, user).await,
        (PlanId::Plus, Some(SubscriptionStatus::Active))
    );
    let st = svc.entitlement_state(user, None, now).await.unwrap();
    assert!(
        st.entitlements.daily_attempts.is_none(),
        "plus has unlimited attempts"
    );

    // Replayed delivery is a no-op.
    assert_eq!(send(&svc, &paid, now).await, WebhookOutcome::Duplicate);

    // Portal now works (stripe-mock).
    let url = svc
        .create_portal(user, "http://localhost:5173/account")
        .await
        .unwrap();
    assert!(url.starts_with("https://"));

    // 3. Upgrade monthly -> yearly via subscription.updated.
    let up = fixture(
        "customer.subscription.updated",
        &ids.vars(t + 2, &[("INTERVAL", "year".into())]),
    );
    assert!(matches!(
        send(&svc, &up, now).await,
        WebhookOutcome::Applied { .. }
    ));
    let st = svc.entitlement_state(user, None, now).await.unwrap();
    assert_eq!(st.subscription.unwrap().interval, BillingInterval::Year);

    // 4. Failed renewal -> past_due keeps access; the next paid invoice restores active.
    let failed = fixture("invoice.payment_failed", &ids.vars(t + 3, &[]));
    assert!(matches!(
        send(&svc, &failed, now).await,
        WebhookOutcome::Applied {
            status: SubscriptionStatus::PastDue,
            ..
        }
    ));
    assert_eq!(
        plan_of(&svc, user).await,
        (PlanId::Plus, Some(SubscriptionStatus::PastDue))
    );
    let paid2 = fixture("invoice.paid", &ids.vars(t + 4, &[]));
    send(&svc, &paid2, now).await;
    assert_eq!(
        plan_of(&svc, user).await,
        (PlanId::Plus, Some(SubscriptionStatus::Active))
    );

    // 5. Cancel at period end: still plus; then deleted: free again.
    let cap = fixture(
        "customer.subscription.updated",
        &ids.vars(t + 5, &[("CANCEL_AT_PERIOD_END", "true".into())]),
    );
    send(&svc, &cap, now).await;
    let st = svc.entitlement_state(user, None, now).await.unwrap();
    assert_eq!(st.plan_id, PlanId::Plus);
    assert!(st.subscription.unwrap().cancel_at_period_end);
    let del = fixture(
        "customer.subscription.deleted",
        &ids.vars(t + 6, &[("STATUS", "canceled".into())]),
    );
    assert!(matches!(
        send(&svc, &del, now).await,
        WebhookOutcome::Applied {
            status: SubscriptionStatus::Canceled,
            plan_id: PlanId::Free,
            ..
        }
    ));
    assert_eq!(
        plan_of(&svc, user).await,
        (PlanId::Free, Some(SubscriptionStatus::Canceled))
    );

    // A stale event (older than the newest applied) cannot resurrect it.
    let stale = fixture("invoice.paid", &ids.vars(t + 1, &[]));
    assert!(matches!(
        send(&svc, &stale, now).await,
        WebhookOutcome::Ignored(_)
    ));
    assert_eq!(plan_of(&svc, user).await.0, PlanId::Free);
}

#[tokio::test]
async fn webhook_rejects_bad_signature_replay_and_defers_unknown_customer() {
    let Some(pool) = pool().await else { return };
    let svc = service(pool.clone());
    let user = new_user(&pool).await;
    let ids = Ids::new(user);
    let now = OffsetDateTime::now_utc();
    let t = now.unix_timestamp();
    let body = fixture("checkout.session.completed", &ids.vars(t, &[]));

    // Wrong secret, tampered body, old timestamp.
    let bad = sign_webhook(&body, "whsec_wrong", t);
    assert!(matches!(
        svc.handle_webhook(&body, &bad, now).await,
        Err(BillingError::BadSignature(_))
    ));
    let good = sign_webhook(&body, SECRET, t);
    let mut tampered = body.clone();
    tampered.push(b' ');
    assert!(matches!(
        svc.handle_webhook(&tampered, &good, now).await,
        Err(BillingError::BadSignature(_))
    ));
    let old = sign_webhook(&body, SECRET, t - 3_600);
    assert!(matches!(
        svc.handle_webhook(&body, &old, now).await,
        Err(BillingError::BadSignature(_))
    ));
    assert_eq!(
        plan_of(&svc, user).await,
        (PlanId::Free, None),
        "rejected events change nothing"
    );

    // Subscription event before its checkout: deferred, not recorded, retry works.
    let upd = fixture("customer.subscription.updated", &ids.vars(t, &[]));
    assert!(matches!(
        send(&svc, &upd, now).await,
        WebhookOutcome::Deferred(_)
    ));
    send(&svc, &body, now).await;
    assert!(matches!(
        send(&svc, &upd, now).await,
        WebhookOutcome::Applied { .. }
    ));

    // Unhandled type is acknowledged and ignored.
    let other =
        br#"{"id":"evt_other1","type":"charge.succeeded","created":1,"data":{"object":{}}}"#;
    let other = {
        let mut v: serde_json::Value = serde_json::from_slice(other).unwrap();
        v["created"] = t.into();
        v["id"] = format!("evt_{}", Uuid::new_v4().simple()).into();
        serde_json::to_vec(&v).unwrap()
    };
    assert!(matches!(
        send(&svc, &other, now).await,
        WebhookOutcome::Ignored(_)
    ));
}

#[tokio::test]
async fn webhook_http_endpoint() {
    let Some(pool) = pool().await else { return };
    let svc = Arc::new(service(pool.clone()));
    let user = new_user(&pool).await;
    let ids = Ids::new(user);
    let t = OffsetDateTime::now_utc().unix_timestamp();
    let body = fixture("checkout.session.completed", &ids.vars(t, &[]));
    let call = |sig: Option<String>, body: Vec<u8>| {
        let app = webhook_router(svc.clone());
        async move {
            let mut rb = Request::post("/v1/billing/webhooks/stripe");
            if let Some(s) = sig {
                rb = rb.header("stripe-signature", s);
            }
            app.oneshot(rb.body(Body::from(body)).unwrap())
                .await
                .unwrap()
                .status()
        }
    };
    assert_eq!(call(None, body.clone()).await, StatusCode::BAD_REQUEST);
    assert_eq!(
        call(Some(sign_webhook(&body, "nope", t)), body.clone()).await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        call(Some(sign_webhook(&body, SECRET, t)), body.clone()).await,
        StatusCode::OK
    );
    assert_eq!(
        call(Some(sign_webhook(&body, SECRET, t)), body.clone()).await,
        StatusCode::OK,
        "duplicate is 200"
    );
    assert_eq!(plan_of(&svc, user).await.0, PlanId::Plus);
}

#[tokio::test]
async fn free_tier_daily_attempt_limit_and_timezone_reset() {
    let Some(pool) = pool().await else { return };
    let svc = service(pool.clone());
    let user = new_user(&pool).await;
    // 2026-03-10 23:30 UTC = 2026-03-11 08:30 in Tokyo.
    let now = OffsetDateTime::from_unix_timestamp(1_773_185_400).unwrap();
    let k = UsageKind::Attempts;

    for i in 1..=30 {
        let d = svc.check_and_consume(user, None, k, 1, now).await.unwrap();
        assert_eq!((d.used, d.limit, d.plan_id), (i, Some(30), PlanId::Free));
    }
    let err = svc
        .check_and_consume(user, None, k, 1, now)
        .await
        .unwrap_err();
    assert!(
        matches!(
            err,
            QuotaError::QuotaExceeded {
                used: 30,
                limit: 30,
                ..
            }
        ),
        "{err:?}"
    );
    assert_eq!((err.code(), err.http_status()), ("quota_exceeded", 402));

    // Same instant is a new local day in Tokyo: counter starts fresh.
    let d = svc
        .check_and_consume(user, Some("Asia/Tokyo"), k, 1, now)
        .await
        .unwrap();
    assert_eq!(d.used, 1);
    // Resets at the learner's local midnight (UTC: next 00:00 UTC; Tokyo: 15:00 UTC).
    assert_eq!(
        d.resets_at.unix_timestamp(),
        1_773_185_400 + 15 * 3600 + 30 * 60
    );
    // Unknown zone falls back to UTC.
    let err = svc
        .check_and_consume(user, Some("Not/AZone"), k, 1, now)
        .await
        .unwrap_err();
    assert!(matches!(err, QuotaError::QuotaExceeded { .. }));
    // A request bigger than the whole limit is refused even on an empty day.
    let other = new_user(&pool).await;
    let err = svc
        .check_and_consume(other, None, UsageKind::FreeSpeechSeconds, 181, now)
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        QuotaError::QuotaExceeded {
            used: 0,
            limit: 180,
            ..
        }
    ));
    // Next UTC day is open again.
    let tomorrow = now + time::Duration::hours(1);
    assert!(
        svc.check_and_consume(user, None, k, 1, tomorrow)
            .await
            .is_ok()
    );

    let st = svc.entitlement_state(user, None, now).await.unwrap();
    let a = st.usage.iter().find(|u| u.kind == k).unwrap();
    assert_eq!((a.used, a.limit), (30, Some(30)));
}

#[tokio::test]
async fn concurrent_consume_never_exceeds_limit() {
    let Some(pool) = pool().await else { return };
    let svc = service(pool.clone());
    let user = new_user(&pool).await;
    let now = OffsetDateTime::now_utc();
    let mut set = tokio::task::JoinSet::new();
    for _ in 0..50 {
        let svc = svc.clone();
        set.spawn(async move {
            svc.check_and_consume(user, None, UsageKind::Attempts, 1, now)
                .await
                .is_ok()
        });
    }
    let mut ok = 0;
    while let Some(r) = set.join_next().await {
        ok += usize::from(r.unwrap());
    }
    assert_eq!(ok, 30);
}

#[tokio::test]
async fn plus_is_unlimited_for_attempts() {
    let Some(pool) = pool().await else { return };
    let svc = service(pool.clone());
    let user = new_user(&pool).await;
    let ids = Ids::new(user);
    let now = OffsetDateTime::now_utc();
    let t = now.unix_timestamp();
    send(
        &svc,
        &fixture("checkout.session.completed", &ids.vars(t, &[])),
        now,
    )
    .await;
    for _ in 0..35 {
        svc.check_and_consume(user, None, UsageKind::Attempts, 1, now)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn live_key_is_refused_at_construction() {
    assert!(StripeProvider::new(STRIPE_MOCK, "sk_live_abc", catalogue()).is_err());
    assert!(StripeProvider::new(STRIPE_MOCK, "rk_live_abc", catalogue()).is_err());
}
