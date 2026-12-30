-- A plan can be paid for a fixed time with one payment (crypto), next to Stripe's subscriptions.
--
-- An order is written before its invoice opens, and the payment server's webhook pays it once.

alter table subscriptions add column prepaid boolean not null default false
    constraint subscriptions_prepaid_not_stripe
        check (not prepaid or stripe_subscription_id is null);

create table crypto_orders (
    id uuid primary key,
    team_id uuid not null references teams (id) on delete cascade,

    plan text not null
        constraint crypto_orders_plan_valid
            check (plan in ('starter', 'plus', 'ultra', 'team', 'scale')),
    billing_interval text not null
        constraint crypto_orders_interval_valid check (billing_interval in ('monthly', 'yearly')),
    seats integer not null
        constraint crypto_orders_seats_positive check (seats >= 1),
    -- The price when the invoice opened. A payment of another amount pays nothing.
    amount_cents bigint not null
        constraint crypto_orders_amount_positive check (amount_cents > 0),

    paid_at timestamptz,
    created_at timestamptz not null default now()
);

create index crypto_orders_team_idx on crypto_orders (team_id, created_at desc, id desc);

select looptake_enable_tenant_rls('crypto_orders');
grant select, insert on crypto_orders to looptake_app;
grant update (paid_at) on crypto_orders to looptake_app;

select looptake_assert_rls_complete();
select looptake_assert_functions_locked_down();
