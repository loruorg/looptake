-- Move a *pending* job's `run_at`, and nothing else.
--
-- `POST /posts/{id}/reschedule` must move the queued publish job too (its `run_at` equals
-- `scheduled_time`), or the post fires at the old time or is deferred into the dead-letter table.
-- The app role has no `update` on `job_queue`, so this is a named operation like those in 0019/0026:
--
--   * `status = 'pending'` only. For a running job the publisher re-reads `posts.scheduled_time`.
--   * The same tenancy check as `looptake_enqueue_job`: `security definer` bypasses the policy.
--   * Writes `run_at` only: no status, lease, counter or payload.
create or replace function looptake_reschedule_job(
    p_team_id uuid,
    p_dedupe_key text,
    p_run_at timestamptz
) returns boolean
    language plpgsql
    security definer
    set search_path = pg_catalog, public
as $$
declare
    v_scope uuid := looptake_current_team_id();
    v_rows integer;
begin
    if v_scope is not null and p_team_id is distinct from v_scope then
        raise exception 'job team % does not match the transaction scope %', p_team_id, v_scope
            using errcode = 'insufficient_privilege';
    end if;

    update job_queue
       set run_at = p_run_at
     where dedupe_key = p_dedupe_key
       and team_id = p_team_id
       and status = 'pending';

    get diagnostics v_rows = row_count;
    -- `false` is not an error: no pending job holds this key (already published, still rendering or
    -- awaiting approval). `posts::reschedule` has already moved the row, which is the authority.
    return v_rows = 1;
end
$$;

-- API role only; the worker never moves another job.
revoke all on function looptake_reschedule_job(uuid, text, timestamptz) from public;
grant execute on function looptake_reschedule_job(uuid, text, timestamptz) to looptake_app;

comment on function looptake_reschedule_job(uuid, text, timestamptz) is
    'Moves a pending job to a new run_at, for POST /posts/{id}/reschedule. Writes no other column '
    'and refuses a running job, because the lease is the worker''s.';
