-- Three independent fixes, shipped as one deploy:
--
--   1. `posts.sandbox`                  which audience a post was created for.
--   2. `credit_ledger_one_spin_per_team` one spin promotion per team, ever.
--   3. `looptake_release_quota`           return plan quota when the charge behind it failed.
--
-- No new table. The new function is not `security definer`, so `usage_counters` policy applies.


-- ── 1. which audience a post was created for ──
--
-- An `lt_test_` key reaches no platform. The handler decides once and stores it here, because the
-- approval path (`requeue_publish` in `apps/api`) queues a fresh publisher with no credential in hand.
--
-- `not null default false`: existing rows were already published as live, and the creating
-- credential was never recorded, so no other backfill is possible.
alter table posts add column sandbox boolean not null default false;

comment on column posts.sandbox is
    'Whether the credential that created this post could reach a platform. Decided by apps/api at '
    'creation, from the key prefix, and read back by the approval path when it queues a publisher '
    'the original credential is no longer present for. False for every post created before this '
    'column, which is what those posts already behaved as.';


-- ── 2. one draw per account, ever ──
--
-- `POST /api/session/spin` pays out once per team. A unique partial index makes the second INSERT
-- fail in Postgres, across processes; `apps/api` maps it to 409. Other entry types are unaffected.
create unique index credit_ledger_one_spin_per_team
    on credit_ledger (team_id)
    where entry_type = 'spin';


-- ── 3. giving a plan quota back ──
--
-- Endpoints take quota before credits, so a 402 must return the quota unit it took.
-- `greatest(..., 0)` instead of failing on the CHECK: an underflow only happens across a period
-- rollover, and raising here would turn a 402 into a 500. An UPDATE, not an upsert: with no counter
-- row there is nothing to give back.
create or replace function looptake_release_quota(
    p_team_id uuid,
    p_period_start date,
    p_metric text,
    p_wanted integer
) returns integer
    language sql
as $$
    update usage_counters
       set used = greatest(used - p_wanted, 0)
     where team_id = p_team_id
       and period_start = p_period_start
       and metric = p_metric
    returning used
$$;

comment on function looptake_release_quota(uuid, date, text, integer) is
    'Return units taken by looptake_consume_quota when the work they were taken for did not happen. '
    'Clamps at zero rather than raising: this runs on the failure path of a request that has '
    'already failed.';

-- Revoke PUBLIC's EXECUTE beside the create; checked by
-- `every_function_created_after_the_blanket_revoke_takes_execute_back_from_public`.
revoke all on function looptake_release_quota(uuid, date, text, integer) from public;
grant execute on function looptake_release_quota(uuid, date, text, integer) to looptake_app;


-- Re-asserted on every migration.
select looptake_assert_rls_complete();
select looptake_assert_functions_locked_down();
