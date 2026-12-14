-- Where a team's credit period starts, and so which period has been granted.
--
-- Granting a plan's monthly allowance is a clock event (`looptake_core::Wallet::renew`,
-- `looptake_db::credits::renew`); this column records which period a team has already received.
--
-- The value is the period's own boundary from `looptake_core::BillingPeriod::containing`, so two
-- deliveries of one `credits.renew` job (the queue is at-least-once) derive the same instant and the
-- second matches nothing. The strict comparison is inside the UPDATE (`credits::CLAIM_PERIOD`):
--
--     update teams set credits_period_start = $1
--      where coalesce(credits_period_start, created_at) < $1 and deleted_at is null
--
-- `credits::tests::the_migration_documents_the_claim_it_actually_ships` checks this text against the
-- statement. The `coalesce` anchors a never-renewed team on sign-up, so it is not due at once.
--
-- Nullable with no default: null is "never renewed". Periods are always counted from `created_at`
-- (an anchor that moved would keep a February clamp forever). The first renewal grants the current
-- period once and never replays skipped months.
--
-- No new table, policy or function; `teams` keeps its policy and 0025's `update` grant.

alter table teams add column credits_period_start timestamptz;

comment on column teams.credits_period_start is
    'The start of the billing period this team has already been granted credits for. Null before '
    'the first renewal; the renewal anchors on created_at instead. Advanced only by a strictly '
    'increasing conditional UPDATE, which is what makes a twice-delivered credits.renew job grant '
    'once.';

-- The renewal sweep's index. Partial on `deleted_at is null`; includes nulls, which sort first
-- because a never-renewed team is due.
create index teams_credits_period_idx on teams (credits_period_start asc nulls first)
    where deleted_at is null;

-- Re-asserted on every migration.
select looptake_assert_rls_complete();
select looptake_assert_functions_locked_down();
