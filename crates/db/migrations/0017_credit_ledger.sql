-- The credit ledger and the monthly usage counters.
--
-- Append-only. `teams.credits_balance` caches `sum(credits)`; when they disagree, the ledger wins
-- (`credits::recompute_balance`).

create table credit_ledger (
    id uuid primary key,

    team_id uuid not null references teams (id) on delete cascade,

    -- Signed: grants positive, spending negative; the sum is the balance.
    credits bigint not null,

    entry_type text not null
        constraint credit_ledger_type_valid check (entry_type in ('recurring', 'topup', 'spending', 'trial', 'spin', 'reward', 'refund')),

    -- Same rule as `LedgerEntryType::permits_amount`, enforced here too: a wrong sign is free credits
    -- or a theft.
    constraint credit_ledger_sign_matches_type check (
        (entry_type = 'spending' and credits <= 0)
        or (entry_type <> 'spending' and credits >= 0)
    ),

    -- The action paid for (`looptake_core::SpendKind`). Spending rows only.
    spending_type text
        constraint credit_ledger_spending_type_valid check (spending_type is null or spending_type in ('image', 'premium_video', 'influencer_video_per_second', 'influencer_preview', 'studio_render', 'tts_per_15s')),
    constraint credit_ledger_spending_type_only_on_spending check (spending_type is null or entry_type = 'spending'),

    -- The model that produced the media, for cost attribution.
    model text,

    -- What the entry is about (content, influencer video, invoice). Untyped, so the ledger outlives it.
    ref_id uuid,
    ref_kind text,

    -- Balance after this entry, as `Balance::apply` computed it. Makes history one scan, and a row
    -- whose value does not follow from the previous one shows a write outside the sanctioned path.
    balance_after bigint not null,

    note text,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

-- `GET /credits`: newest first, optional type filter.
create index credit_ledger_team_idx on credit_ledger (team_id, created_at desc, id desc);
create index credit_ledger_type_idx on credit_ledger (team_id, entry_type, created_at desc);

-- At most one refund per referenced object, so a retried refund is a no-op.
create unique index credit_ledger_one_refund_per_ref
    on credit_ledger (team_id, ref_id)
    where entry_type = 'refund' and ref_id is not null;

select looptake_attach_updated_at('credit_ledger');
select looptake_enable_tenant_rls('credit_ledger');


-- Monthly quota counters. Quota exhaustion is 429 `usage_limit_reached`, distinct from 402
-- `insufficient_credits`. One row per (team, period, metric), incremented atomically by
-- `looptake_consume_quota`; counting rows would race and grow with usage.
create table usage_counters (
    team_id uuid not null references teams (id) on delete cascade,

    -- First day of the billing period, UTC. Periods are monthly and contiguous.
    period_start date not null,

    -- `turbo_posts`, `content_pieces`, `automations`, `generations`. Free text: new metrics need no migration.
    metric text not null,

    used integer not null default 0
        constraint usage_counters_used_non_negative check (used >= 0),

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    primary key (team_id, period_start, metric)
);

select looptake_attach_updated_at('usage_counters');
select looptake_enable_tenant_rls('usage_counters');


-- Take `p_wanted` units of quota, or none.
--
-- Check and increment are one statement, so concurrent callers cannot both pass the limit.
-- Returns the new total, or no row when the quota would be exceeded. A negative limit means unlimited.
create or replace function looptake_consume_quota(
    p_team_id uuid,
    p_period_start date,
    p_metric text,
    p_wanted integer,
    p_limit integer
) returns integer
    language sql
as $$
    insert into usage_counters (team_id, period_start, metric, used)
    values (p_team_id, p_period_start, p_metric, p_wanted)
    on conflict (team_id, period_start, metric) do update
        set used = usage_counters.used + p_wanted
        where p_limit < 0 or usage_counters.used + p_wanted <= p_limit
    returning used
$$;
