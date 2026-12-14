-- Teams: the billing entity and the root of every RLS policy. Credits, plan and quota live here,
-- not on the workspace, so a customer with several brands has one balance.

create table teams (
    -- No database default: ids are v7 UUIDs minted by the application (`looptake_db::ids`) before the
    -- INSERT, because storage keys are built from them. v7 keeps the primary key index append-mostly.
    id uuid primary key,

    name text not null,

    -- URL handle. Unique case-insensitively (index below), stored as typed.
    slug text not null,

    plan text not null default 'starter'
        constraint teams_plan_valid check (plan in ('starter', 'growth', 'pro', 'ultra')),

    -- Cached sum of `credit_ledger.credits`, in integer credits. The ledger is the truth.
    -- `credits::record_entry` updates both in one statement; `credits::recompute_balance` re-derives it.
    credits_balance bigint not null default 0,

    -- Whether the free trial grant has been given.
    trial_granted boolean not null default false,
    trial_ends_at timestamptz,

    -- Soft delete: invoices and the audit log still reference the row.
    deleted_at timestamptz,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

create unique index teams_slug_key on teams (lower(slug));
create index teams_plan_idx on teams (plan) where deleted_at is null;

select looptake_attach_updated_at('teams');

-- Own policy, because the tenant column here is `id`, not `team_id`.
alter table teams enable row level security;
alter table teams force row level security;

create policy teams_tenant_isolation on teams
    for all
    using (looptake_current_team_id() is not null and id = looptake_current_team_id())
    with check (looptake_current_team_id() is not null and id = looptake_current_team_id());
