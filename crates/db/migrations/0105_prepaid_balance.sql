-- Prepaid balance. Plans, monthly grants and sign-up credits are gone; `teams.plan`,
-- `subscriptions` and `invoices` stay as history and nothing writes them.
--
-- Every paid top-up is recorded with its amount and time, so the parallel-job tier can sum the
-- last 28 days. Language-model calls get their own spend kind.

create table topups (
    id uuid primary key,
    team_id uuid not null references teams (id) on delete cascade,
    amount_cents bigint not null constraint topups_amount_positive check (amount_cents > 0),
    credits bigint not null constraint topups_credits_positive check (credits > 0),
    currency text not null default 'usd',
    provider_payment_id text,
    created_at timestamptz not null default now()
);

create index topups_team_created_idx on topups (team_id, created_at desc, id desc);

-- Earlier top-ups from the ledger, so a team keeps its tier across the deploy. A top-up bought
-- its price in credits at $0.001, so the amount is the credits over ten. The ledger forces RLS,
-- so the owner reads it unforced inside this transaction.
alter table credit_ledger no force row level security;
insert into topups (id, team_id, amount_cents, credits, created_at)
select id, team_id, greatest(credits / 10, 1), credits, created_at
  from credit_ledger
 where entry_type = 'topup' and credits > 0
on conflict (id) do nothing;
alter table credit_ledger force row level security;

select looptake_enable_tenant_rls('topups');
grant select, insert on topups to looptake_app;

alter table credit_ledger drop constraint credit_ledger_spending_type_valid;
alter table credit_ledger add constraint credit_ledger_spending_type_valid
    check (spending_type is null or spending_type in ('image', 'premium_video', 'influencer_video_per_second', 'influencer_preview', 'studio_render', 'tts_per_15s', 'clip_minute', 'music', 'lab', 'language_model'));
