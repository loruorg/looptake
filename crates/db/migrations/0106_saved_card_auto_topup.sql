-- A saved card and auto top-up.
--
-- A team keeps one card: the payment method a Checkout top-up saved for later. One-click top-ups
-- and auto top-ups charge it off-session; the webhook credits them into `topups` like any other
-- top-up. Auto top-up is off until a team turns it on. Every attempt is kept, and at most one per
-- team waits on Stripe at a time.

create table saved_cards (
    team_id uuid primary key references teams (id) on delete cascade,
    payment_method_id text not null,
    brand text not null,
    last4 text not null,
    exp_month integer not null constraint saved_cards_month_valid check (exp_month between 1 and 12),
    exp_year integer not null,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

select looptake_attach_updated_at('saved_cards');
select looptake_enable_tenant_rls('saved_cards');
grant select, insert, update, delete on saved_cards to looptake_app;

create table auto_topup_settings (
    team_id uuid primary key references teams (id) on delete cascade,
    enabled boolean not null default false,
    threshold_usd bigint not null
        constraint auto_topup_threshold_valid check (threshold_usd between 1 and 100),
    amount_usd bigint not null
        constraint auto_topup_amount_valid check (amount_usd between 5 and 5000),
    monthly_cap_usd bigint not null
        constraint auto_topup_cap_valid check (monthly_cap_usd between amount_usd and 50000),
    -- Why the last attempt failed and turned auto top-up off. The next save clears it.
    failure text,
    failed_at timestamptz,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    constraint auto_topup_failure_dated check ((failure is null) = (failed_at is null))
);

select looptake_attach_updated_at('auto_topup_settings');
select looptake_enable_tenant_rls('auto_topup_settings');
grant select, insert, update on auto_topup_settings to looptake_app;

-- `charged`: Stripe took the payment and the webhook has not credited it yet.
create table auto_topups (
    id uuid primary key,
    team_id uuid not null references teams (id) on delete cascade,
    amount_usd bigint not null constraint auto_topups_amount_positive check (amount_usd > 0),
    status text not null
        constraint auto_topups_status_valid check (status in ('charged', 'succeeded', 'failed')),
    payment_intent_id text,
    error text,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    constraint auto_topups_error_when_failed check ((status = 'failed') = (error is not null))
);

create unique index auto_topups_one_in_flight on auto_topups (team_id) where status = 'charged';
create index auto_topups_team_created_idx on auto_topups (team_id, created_at desc, id desc);

select looptake_attach_updated_at('auto_topups');
select looptake_enable_tenant_rls('auto_topups');
grant select, insert, update on auto_topups to looptake_app;
