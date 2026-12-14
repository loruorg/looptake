-- Bury a job now, without spending the attempts it has left.
--
-- `looptake_fail_job` retries until attempts run out, which is right for transient failures. For
-- permanent ones (bad payload, refused caption, invalid deck, content refusal) a retry only delays
-- the dead-letter view and the refund. The worker decides via `ProviderError::is_retriable`.
-- Otherwise identical to `looptake_fail_job`'s terminal branch.

create or replace function looptake_bury_job(
    p_id uuid,
    p_worker_id text,
    p_error text
) returns boolean
    language plpgsql
    security definer
    set search_path = pg_catalog, public
as $$
declare
    v_rows integer;
begin
    -- Only the lease holder may move the job, so a worker presumed dead cannot bury a job another
    -- worker is running.
    update job_queue
       set status = 'dead',
           last_error = p_error,
           locked_by = null,
           locked_at = null,
           lease_expires_at = null,
           finished_at = now()
     where id = p_id
       and locked_by = p_worker_id
       and status = 'running';

    get diagnostics v_rows = row_count;
    return v_rows = 1;
end
$$;

-- Worker role only: `looptake_app` must not be able to cancel paid work.
revoke all on function looptake_bury_job(uuid, text, text) from public;
grant execute on function looptake_bury_job(uuid, text, text) to looptake_worker;
