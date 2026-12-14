-- Subscriptions and invoices. Money is bigint cents, never numeric or float: no fractional cent can
-- exist, and it matches the payment provider.

create table subscriptions (
    id uuid primary key,

    team_id uuid not null references teams (id) on delete cascade,

    plan text not null
        constraint subscriptions_plan_valid check (plan in ('starter', 'growth', 'pro', 'ultra')),

    billing_interval text not null default 'monthly'
        constraint subscriptions_interval_valid check (billing_interval in ('monthly', 'annual')),

    status text not null default 'incomplete'
        constraint subscriptions_status_valid check (status in ('trialing', 'active', 'past_due', 'canceled', 'incomplete')),

    -- What this team pays, in cents. Copied from `Plan::limits()` at signup, so a price change does not
    -- reprice existing customers.
    price_cents bigint not null
        constraint subscriptions_price_non_negative check (price_cents >= 0),

    currency text not null default 'usd',

    provider text not null default 'stripe',
    provider_customer_id text,
    provider_subscription_id text,

    current_period_start timestamptz,
    current_period_end timestamptz,

    cancel_at_period_end boolean not null default false,
    canceled_at timestamptz,
    trial_ends_at timestamptz,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

-- One live subscription per team. Partial, so a returning team gets a new row.
create unique index subscriptions_one_live_per_team
    on subscriptions (team_id)
    where status in ('trialing', 'active', 'past_due');

create unique index subscriptions_provider_key on subscriptions (provider, provider_subscription_id)
    where provider_subscription_id is not null;

-- Read by the monthly credit grant sweep.
create index subscriptions_period_end_idx on subscriptions (current_period_end)
    where status in ('trialing', 'active');

select looptake_attach_updated_at('subscriptions');
select looptake_enable_tenant_rls('subscriptions');


create table invoices (
    id uuid primary key,

    team_id uuid not null references teams (id) on delete cascade,
    subscription_id uuid references subscriptions (id) on delete set null,

    -- Human-facing number from the billing provider, e.g. `LT-2026-000431`.
    number text,

    amount_due_cents bigint not null default 0,
    amount_paid_cents bigint not null default 0,
    currency text not null default 'usd',

    status text not null default 'draft'
        constraint invoices_status_valid check (status in ('draft', 'open', 'paid', 'void', 'uncollectible')),

    provider_invoice_id text,
    hosted_url text,
    pdf_url text,

    period_start timestamptz,
    period_end timestamptz,
    issued_at timestamptz,
    paid_at timestamptz,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

-- The paid webhook arrives more than once; this makes the upsert idempotent.
create unique index invoices_provider_key on invoices (provider_invoice_id)
    where provider_invoice_id is not null;

create index invoices_team_idx on invoices (team_id, issued_at desc nulls last);

select looptake_attach_updated_at('invoices');
select looptake_enable_tenant_rls('invoices');
