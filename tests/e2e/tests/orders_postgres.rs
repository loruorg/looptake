//! Crypto orders against a real Postgres, under the application role: an order is paid once, only
//! at its price and only in its own team, and never replaces a plan that Stripe bills.
//!
//! Skipped unless `LOOPTAKE_TEST_DATABASE_URL` names a database the test may own (a superuser URL).

use std::sync::Arc;

use looptake_api::store::{BillingStore as _, IdentityStore as _, PgStore, UsageStore as _};
use looptake_core::{
    Clock as _, FixedClock, Interval, JobId, PlanId, Purchase, SeededEntropy, Source, TeamId,
    UserId,
};
use looptake_db::orders::Payment;
use looptake_db::{Db, PoolConfig};

const ENV_URL: &str = "LOOPTAKE_TEST_DATABASE_URL";
const APP_ROLE: &str = "looptake_orders_test_app";
const APP_PASSWORD: &str = "orders-test-app";

const PLUS: Purchase = Purchase {
    plan: PlanId::Plus,
    interval: Interval::Monthly,
    seats: 1,
};

/// The owner URL with the app role's credentials swapped in.
fn app_url(owner: &str) -> String {
    let (_, rest) = owner.split_once("://").unwrap_or(("postgres", owner));
    let host = rest.split_once('@').map_or(rest, |(_, host)| host);
    format!("postgres://{APP_ROLE}:{APP_PASSWORD}@{host}")
}

async fn tenant(store: &PgStore, entropy: &SeededEntropy) -> TeamId {
    let team = TeamId::generate(entropy);
    let tag = looptake_core::uuid_v4(entropy).simple().to_string();
    store
        .create_tenant(looptake_api::store::NewTenant {
            user: looptake_db::users::NewUser {
                id: UserId::generate(entropy),
                email: format!("{tag}@orders.test"),
                password_hash: "x".to_owned(),
                display_name: None,
            },
            team_id: team,
            team_name: tag.clone(),
            team_slug: tag,
            membership_id: looptake_core::uuid_v4(entropy),
            workspace: None,
        })
        .await
        .expect("a tenant");
    team
}

#[tokio::test]
async fn an_order_is_paid_once_at_its_price_under_row_level_security() {
    let Ok(owner_url) = std::env::var(ENV_URL) else {
        eprintln!("{ENV_URL} is not set; skipping");
        return;
    };
    let owner = Db::connect_unchecked(&PoolConfig::new(&owner_url))
        .await
        .expect("owner connects");
    owner.migrate().await.expect("migrations apply");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "do $$ begin
            if not exists (select 1 from pg_roles where rolname = '{APP_ROLE}') then
                create role {APP_ROLE} login password '{APP_PASSWORD}' in role looptake_app;
            end if;
         end $$"
    )))
    .execute(owner.pool())
    .await
    .expect("app role");
    let db = Db::connect(&PoolConfig::new(app_url(&owner_url)))
        .await
        .expect("the app role connects and is subject to RLS");

    let clock = Arc::new(FixedClock::new(
        "2026-12-14T09:00:00.25Z".parse().expect("instant"),
    ));
    let entropy =
        SeededEntropy::for_tests(u64::try_from(uuid::Uuid::new_v4().as_u128() >> 64).unwrap_or(7));
    let store = PgStore::new(db, Arc::clone(&clock) as _);
    let team = tenant(&store, &entropy).await;
    let other = tenant(&store, &entropy).await;
    let ids = || std::array::from_fn(|_| JobId::generate(&entropy));
    let new_id = || looptake_core::uuid_v4(&entropy);
    let now = clock.now();

    let order = new_id();
    store
        .open_order(team, order, PLUS, 2_900)
        .await
        .expect("an order");
    for (payer, cents) in [(other, 2_900), (team, 100)] {
        assert_eq!(
            store
                .pay_order(payer, order, cents, now, ids())
                .await
                .expect("an answer"),
            Payment::Unknown
        );
    }
    let Payment::Applied(plan) = store
        .pay_order(team, order, 2_900, now, ids())
        .await
        .expect("paid")
    else {
        panic!("the order gives its plan");
    };
    assert_eq!(plan.source, Source::Prepaid);
    let stored = store.subscription(team).await.expect("read").subscription;
    assert_eq!(
        stored,
        Some(plan.clone()),
        "what the payment said is stored"
    );
    assert_eq!(
        store
            .pay_order(team, order, 2_900, now, ids())
            .await
            .expect("an answer"),
        Payment::Repeated
    );

    // Two more payments at the same moment both add their month.
    let (first, second) = (new_id(), new_id());
    for id in [first, second] {
        store
            .open_order(team, id, PLUS, 2_900)
            .await
            .expect("an order");
    }
    let (a, b) = tokio::join!(
        store.pay_order(team, first, 2_900, now, ids()),
        store.pay_order(team, second, 2_900, now, ids()),
    );
    assert!(matches!(a, Ok(Payment::Applied(_))) && matches!(b, Ok(Payment::Applied(_))));
    let stored = store
        .subscription(team)
        .await
        .expect("read")
        .subscription
        .expect("a plan");
    assert_eq!(
        stored.period_end,
        plan.period_start
            .checked_add_months(chrono::Months::new(3))
            .expect("in range")
    );

    let receipts = store.order_receipts(team, 100).await.expect("receipts");
    assert_eq!(receipts.len(), 3);
    assert!(receipts.iter().all(|row| row.amount_cents == 2_900));
    assert!(
        store
            .order_receipts(other, 100)
            .await
            .expect("receipts")
            .is_empty(),
        "another team sees none of them"
    );

    // A refund takes its month back, once.
    for left in [2, 2] {
        store
            .refund_order(team, second, 2_900, now, ids())
            .await
            .expect("refunded");
        let stored = store.subscription(team).await.expect("read").subscription;
        assert_eq!(
            stored.map(|row| row.period_end),
            plan.period_start
                .checked_add_months(chrono::Months::new(left))
        );
    }
    let receipts = store.order_receipts(team, 100).await.expect("receipts");
    assert_eq!(receipts.len(), 2);

    // Stripe bills the other team: its paid order waits for a person, and the plan stays.
    let mut stripe = plan;
    stripe.plan = PlanId::Ultra;
    stripe.source = Source::Stripe {
        subscription_id: format!("sub_{}", new_id().simple()),
    };
    store
        .apply_subscription_event(
            other,
            &format!("evt_{}", new_id().simple()),
            "customer.subscription.created",
            None,
            &stripe,
        )
        .await
        .expect("mirrored");
    let late = new_id();
    store
        .open_order(other, late, PLUS, 2_900)
        .await
        .expect("an order");
    assert_eq!(
        store
            .pay_order(other, late, 2_900, now, ids())
            .await
            .expect("an answer"),
        Payment::Held
    );
    let kept = store.subscription(other).await.expect("read").subscription;
    assert_eq!(kept.map(|row| row.plan), Some(PlanId::Ultra));
}
