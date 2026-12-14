-- Plans replace prepaid credits.
--
-- A team's plan is a row in `subscriptions` (Stripe's subscription, or an admin's grant); no row
-- is Free. Usage is provider cost in micro-USD: `usage_ledger` records every job, and
-- `teams.usage_micros` caches the counted sum of the period that started at `usage_period_start`.
-- Every write to the meter takes the `teams` row lock, so parallel jobs cannot pass the budget.
--
-- Credits end here. A team that holds a paid balance gets Starter free for 30 days per 15 USD of
-- it (at least 30 days); every balance is closed with a final `credit_ledger` row. `credit_ledger`
-- and `topups` stay as read-only history: old top-up receipts stay in the billing history.
--
-- Safe on a live database: one transaction, no table rewrite except the small `creations` widen,
-- and every data step is guarded so it changes nothing when its work is already done.

-- ── 1. retired tables ──

drop table if exists invoices;
drop table if exists subscriptions;
drop table if exists auto_topups;
drop table if exists auto_topup_settings;
drop table if exists saved_cards;
drop function if exists looptake_carry_draw(bigint, bigint, timestamptz, bigint, timestamptz);
drop function if exists looptake_live_carry(bigint, timestamptz, timestamptz);


-- ── 2. subscriptions: one row per team, mirrored from Stripe or granted ──

create table subscriptions (
    team_id uuid primary key references teams (id) on delete cascade,

    plan text not null
        constraint subscriptions_plan_valid
            check (plan in ('starter', 'plus', 'ultra', 'team', 'scale', 'enterprise')),
    billing_interval text not null
        constraint subscriptions_interval_valid check (billing_interval in ('monthly', 'yearly')),
    seats integer not null
        constraint subscriptions_seats_positive check (seats >= 1),

    status text not null
        constraint subscriptions_status_valid
            check (status in ('active', 'canceling', 'past_due', 'canceled')),
    -- When the first failed invoice put it past due. The plan stays for seven days from here.
    past_due_since timestamptz,
    constraint subscriptions_past_due_dated check ((status = 'past_due') = (past_due_since is not null)),

    -- Null on a grant (an admin's, or the credits conversion below), which ends at `period_end`.
    stripe_subscription_id text,

    started_at timestamptz not null,
    -- The paid period Stripe reports (a year on a yearly plan), or the grant's span.
    period_start timestamptz not null,
    period_end timestamptz not null,
    constraint subscriptions_period_ordered check (period_end > period_start),

    -- An admin's terms instead of the plan's. Enterprise has no terms of its own.
    budget_override_micros bigint
        constraint subscriptions_budget_override_non_negative
            check (budget_override_micros is null or budget_override_micros >= 0),
    parallel_jobs_override integer
        constraint subscriptions_parallel_override_positive
            check (parallel_jobs_override is null or parallel_jobs_override >= 1),
    constraint subscriptions_enterprise_has_terms check (
        plan <> 'enterprise'
        or (budget_override_micros is not null and parallel_jobs_override is not null)
    ),

    -- Why an admin set it. Shown to support, never to the customer.
    note text,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

create unique index subscriptions_stripe_key on subscriptions (stripe_subscription_id)
    where stripe_subscription_id is not null;

select looptake_attach_updated_at('subscriptions');
select looptake_enable_tenant_rls('subscriptions');
grant select, insert, update, delete on subscriptions to looptake_app;
-- The platform admin reads every team's plan, as it read the table this one replaces.
create policy subscriptions_platform_read on subscriptions for select using (looptake_platform_scope());


-- ── 3. the usage ledger ──
--
-- A job `reserve`s its estimate, then one `settle` row brings its total to the receipt (zero for a
-- failed job). A call billed after it ran (a language model) is one `record`. Rows are never
-- updated. `lane` says whether the row counts against the budget: relaxed (unlimited models) and
-- own-keys rows are recorded only.

create table usage_ledger (
    id uuid primary key,
    team_id uuid not null references teams (id) on delete cascade,
    -- The workspace at the time. No foreign key: the row outlives the workspace.
    workspace_id uuid,

    -- The usage period the row counts in: a settle counts where its reservation did.
    period_start timestamptz not null,

    entry_type text not null
        constraint usage_ledger_type_valid check (entry_type in ('reserve', 'settle', 'record')),
    -- Signed micro-USD. Only a settle may be negative (it gives back what was reserved).
    micros bigint not null,
    constraint usage_ledger_sign_matches_type check (entry_type = 'settle' or micros >= 0),

    kind text
        constraint usage_ledger_kind_valid check (kind is null or kind in (
            'image', 'premium_video', 'influencer_video_per_second', 'influencer_preview',
            'studio_render', 'tts_per_15s', 'clip_minute', 'music', 'lab', 'language_model', 'broll'
        )),
    lane text not null
        constraint usage_ledger_lane_valid check (lane in ('metered', 'relaxed', 'own_keys')),
    model text,

    -- What the row is about. Untyped, so the ledger outlives it.
    ref_id uuid,
    ref_kind text,

    note text,
    created_at timestamptz not null default now()
);

create index usage_ledger_team_idx on usage_ledger (team_id, created_at desc, id desc);
create index usage_ledger_ref_idx on usage_ledger (team_id, ref_id) where ref_id is not null;
create index usage_ledger_period_idx on usage_ledger (team_id, period_start, workspace_id);
-- One settlement per job, so a retried worker cannot settle twice.
create unique index usage_ledger_one_settle_per_ref on usage_ledger (team_id, ref_id)
    where entry_type = 'settle' and ref_id is not null;

select looptake_enable_tenant_rls('usage_ledger');
grant select, insert on usage_ledger to looptake_app;
create policy usage_ledger_platform_read on usage_ledger for select using (looptake_platform_scope());


-- ── 4. the meter, the spend caps and the team's leftovers ──

alter table teams add column if not exists usage_period_start timestamptz;
alter table teams add column if not exists usage_micros bigint not null default 0
    constraint teams_usage_non_negative check (usage_micros >= 0);
-- The first period's unused budget a Scale plan carries into its second period, once.
alter table teams add column if not exists usage_bonus_micros bigint not null default 0
    constraint teams_usage_bonus_non_negative check (usage_bonus_micros >= 0);
-- The highest `usage.threshold` sent this period: 0, 80 or 100.
alter table teams add column if not exists usage_notified smallint not null default 0
    constraint teams_usage_notified_valid check (usage_notified in (0, 80, 100));

-- Spend caps in provider cost, for billing off. Old caps were in credits of a plan-less world and
-- are dropped, not converted.
alter table teams add column if not exists spend_cap_micros bigint
    constraint teams_spend_cap_non_negative check (spend_cap_micros >= 0);
alter table workspaces add column if not exists spend_cap_micros bigint
    constraint workspaces_spend_cap_non_negative check (spend_cap_micros >= 0);


-- ── 5. existing customers ──
--
-- The owner reads and writes through forced RLS inside this transaction only.

alter table teams no force row level security;
alter table topups no force row level security;
alter table credit_ledger no force row level security;
alter table subscriptions no force row level security;

-- A paid balance is the balance, up to what the team ever topped up: rewards and refunds of
-- unpaid credits do not buy time. A credit was $0.001, so 15 USD is 15,000 credits.
insert into subscriptions (team_id, plan, billing_interval, seats, status, started_at,
                           period_start, period_end, note)
select paid.team_id, 'starter', 'monthly', 1, 'active', now(), now(),
       now() + make_interval(days => greatest(30, (paid.credits * 30 / 15000)::integer)),
       format('Credits ended: %s paid credits became Starter time.', paid.credits)
  from (
        select t.id as team_id,
               least(t.credits_balance,
                     coalesce((select sum(p.credits) from topups p where p.team_id = t.id), 0))
                   as credits
          from teams t
         where t.deleted_at is null
           and t.credits_balance > 0
       ) paid
 where paid.credits > 0
on conflict (team_id) do nothing;

-- Close every balance with one final row, so the archive sums to zero.
alter table credit_ledger drop constraint credit_ledger_type_valid;
alter table credit_ledger add constraint credit_ledger_type_valid
    check (entry_type in ('recurring', 'topup', 'spending', 'trial', 'spin', 'reward', 'refund',
                          'carryover', 'carry_expired', 'closed'));
alter table credit_ledger drop constraint credit_ledger_sign_matches_type;
alter table credit_ledger add constraint credit_ledger_sign_matches_type check (
    entry_type = 'closed'
    or (entry_type in ('spending', 'carry_expired') and credits <= 0)
    or (entry_type not in ('spending', 'carry_expired') and credits >= 0)
);

insert into credit_ledger (id, team_id, credits, entry_type, balance_after, carry_delta,
                           carry_expires_at, note, created_at)
select gen_random_uuid(), t.id, -t.credits_balance, 'closed', 0, -t.carry_balance,
       case when t.carry_balance <> 0 then t.carry_expires_at end,
       case
           when s.team_id is not null
               then format('Credits ended on %s. Your balance became Starter until %s.',
                           current_date, s.period_end::date)
           else format('Credits ended on %s. Looptake now has plans.', current_date)
       end,
       now()
  from teams t
  left join subscriptions s on s.team_id = t.id and s.stripe_subscription_id is null
 where t.credits_balance <> 0;

alter table teams force row level security;
alter table topups force row level security;
alter table credit_ledger force row level security;
alter table subscriptions force row level security;

comment on table credit_ledger is
    'Archive of the prepaid credits, closed by 0130. Nothing writes it.';
comment on table topups is
    'Paid top-ups from before 0130, kept for the billing history. Nothing writes it.';
revoke insert, update, delete on credit_ledger from looptake_app;
revoke insert, update, delete on topups from looptake_app;


-- ── 6. columns that held credits now hold micro-USD of provider cost ──
--
-- A credit was $0.001 with 20% added, so one credit is 1000 / 1.2 micro-USD, rounded up.

alter table lab_items no force row level security;
alter table content no force row level security;
alter table influencers no force row level security;
alter table influencer_videos no force row level security;
alter table studio_renders no force row level security;
alter table creations no force row level security;
alter table webhooks no force row level security;

alter table lab_items rename column quote_credits to quote_micros;
alter table lab_items rename column reserved_credits to reserved_micros;
alter table lab_items rename column charged_credits to cost_micros;
-- The receipt is recorded as it is, even above the reservation.
alter table lab_items drop constraint if exists lab_items_charged_within_reservation;
alter table lab_items add constraint lab_items_cost_non_negative
    check (cost_micros is null or cost_micros >= 0);
alter table lab_items add column if not exists lane text not null default 'metered'
    constraint lab_items_lane_valid check (lane in ('metered', 'relaxed', 'own_keys'));
update lab_items
   set quote_micros = (quote_micros * 10000 + 11) / 12,
       reserved_micros = (reserved_micros * 10000 + 11) / 12,
       cost_micros = case
           when provider_usd is not null then ceil(provider_usd * 1000000)::bigint
           when cost_micros is not null then (cost_micros * 10000 + 11) / 12
       end;

alter table content rename column credits_spent to usage_micros;
alter table influencers rename column credits_spent to usage_micros;
alter table influencer_videos rename column credits_spent to usage_micros;
alter table studio_renders rename column credits_spent to usage_micros;
alter table creations rename column credits_reserved to reserved_micros;
alter table creations rename column credits_spent to usage_micros;
alter table creations alter column reserved_micros type bigint;
alter table creations alter column usage_micros type bigint;
update content set usage_micros = (usage_micros * 10000 + 11) / 12 where usage_micros > 0;
update influencers set usage_micros = (usage_micros * 10000 + 11) / 12 where usage_micros > 0;
update influencer_videos set usage_micros = (usage_micros * 10000 + 11) / 12 where usage_micros > 0;
update studio_renders set usage_micros = (usage_micros * 10000 + 11) / 12 where usage_micros > 0;
update creations
   set reserved_micros = (reserved_micros * 10000 + 11) / 12,
       usage_micros = (usage_micros * 10000 + 11) / 12
 where reserved_micros > 0 or usage_micros > 0;


-- ── 7. teams: what credits and the retired plans left ──

alter table teams drop column if exists credits_balance;
alter table teams drop column if exists carry_balance;
alter table teams drop column if exists carry_expires_at;
alter table teams drop column if exists credits_period_start;
alter table teams drop column if exists trial_granted;
alter table teams drop column if exists trial_ends_at;
alter table teams drop column if exists plan;
alter table teams drop column if exists monthly_spend_cap_credits;
alter table workspaces drop column if exists monthly_spend_cap_credits;
-- Stripe's Customer Portal keeps the billing address and tax id now.
alter table teams drop column if exists billing_company;
alter table teams drop column if exists billing_address;
alter table teams drop column if exists billing_tax_id;


-- ── 8. names that said credits ──

update api_keys set scopes = array_replace(scopes, 'credits:read', 'usage:read')
 where 'credits:read' = any (scopes);
update webhooks set events = array_replace(events, 'credits.low', 'usage.threshold')
 where 'credits.low' = any (events);
update job_queue set kind = 'usage.release' where kind = 'credits.refund';
update job_queue set kind = 'usage.period' where kind = 'credits.renew';
delete from job_queue where kind = 'credits.auto_topup' and status in ('pending', 'running');
-- Jobs queued before plans carry a `refund` block. The worker reads `release`, which names the
-- object only: the ledger knows what was held against it.
update job_queue
set payload = (payload - 'refund') || jsonb_build_object('release', jsonb_build_object(
        'kind', payload->'refund'->'kind', 'refId', payload->'refund'->'refId'))
where payload ? 'refund' and status in ('pending', 'running');

alter table lab_items force row level security;
alter table content force row level security;
alter table influencers force row level security;
alter table influencer_videos force row level security;
alter table studio_renders force row level security;
alter table creations force row level security;
alter table webhooks force row level security;

select looptake_assert_functions_locked_down();
