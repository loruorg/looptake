-- The job queue, and the five functions that are the only sanctioned way to move a job.
--
-- The claim uses `for update skip locked` in one statement so concurrent workers never take the
-- same job. The functions are `security definer` because a worker drains every tenant's queue; each
-- touches at most one job. RLS is not forced, so these owner-run functions work while the app
-- role's direct reads stay tenant-scoped.

create table job_queue (
    id uuid primary key,

    -- Nullable: system jobs (trend refresh, token sweep) belong to no tenant.
    team_id uuid references teams (id) on delete cascade,
    workspace_id uuid,

    kind text not null,
    payload jsonb not null default '{}',

    -- Four states; `dead` is the only terminal failure. `last_error` says whether the worker reported
    -- an error or the lease expired.
    status text not null default 'pending'
        constraint job_queue_status_valid check (status in ('pending', 'running', 'succeeded', 'dead')),

    -- Lower runs first. An integer, so a job can be moved ahead without a deploy.
    priority integer not null default 100,

    -- Earliest run time. Retries and scheduled work both set it.
    run_at timestamptz not null default now(),

    -- Incremented by the claim, not the failure, so a job that crashes the worker cannot retry forever.
    attempts integer not null default 0
        constraint job_queue_attempts_non_negative check (attempts >= 0),
    max_attempts integer not null default 5
        constraint job_queue_max_attempts_positive check (max_attempts >= 1),

    -- Lease holder and expiry. Both null unless `status = 'running'`.
    locked_by text,
    locked_at timestamptz,
    lease_expires_at timestamptz,

    last_error text,
    result jsonb,
    finished_at timestamptz,

    -- Optional caller-supplied uniqueness; see the partial index below.
    dedupe_key text,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

-- The claim query. Partial on `pending`, so finished rows never slow it down.
create index job_queue_ready_idx on job_queue (priority, run_at, id) where status = 'pending';

-- The reclaim sweep.
create index job_queue_lease_idx on job_queue (lease_expires_at) where status = 'running';

create index job_queue_team_idx on job_queue (team_id, created_at desc) where team_id is not null;

-- One live job per dedupe key. Partial on non-terminal states, so a key can run again after it finishes.
create unique index job_queue_dedupe_key
    on job_queue (dedupe_key)
    where dedupe_key is not null and status in ('pending', 'running');

select looptake_attach_updated_at('job_queue');

-- Not forced: see the file header.
select looptake_enable_tenant_rls('job_queue', false);


-- Enqueue, honouring the dedupe key. Returns the live job id for the key: `p_id` on insert, or the
-- existing job's id.
create or replace function looptake_enqueue_job(
    p_id uuid,
    p_team_id uuid,
    p_workspace_id uuid,
    p_kind text,
    p_payload jsonb,
    p_run_at timestamptz,
    p_priority integer,
    p_max_attempts integer,
    p_dedupe_key text
) returns uuid
    language plpgsql
    security definer
    set search_path = pg_catalog, public
as $$
declare
    v_scope uuid := looptake_current_team_id();
    v_existing uuid;
begin
    -- A scoped caller may only enqueue for its own team; the unscoped worker runs whatever is queued.
    -- No scope means the worker or a migration.
    if v_scope is not null and p_team_id is distinct from v_scope then
        raise exception 'job team % does not match the transaction scope %', p_team_id, v_scope
            using errcode = 'insufficient_privilege';
    end if;

    insert into job_queue (id, team_id, workspace_id, kind, payload, run_at, priority, max_attempts, dedupe_key)
    values (p_id, p_team_id, p_workspace_id, p_kind, coalesce(p_payload, '{}'::jsonb),
            coalesce(p_run_at, now()), coalesce(p_priority, 100), coalesce(p_max_attempts, 5), p_dedupe_key)
    on conflict do nothing;

    if found then
        return p_id;
    end if;

    select id into v_existing
    from job_queue
    where dedupe_key = p_dedupe_key
      and status in ('pending', 'running')
    limit 1;

    return coalesce(v_existing, p_id);
end
$$;


-- Claim one job for `p_worker_id`, leasing it for `p_lease_seconds`. Returns no rows when idle.
-- `skip locked` lets concurrent workers take different jobs instead of waiting on one row.
create or replace function looptake_claim_job(
    p_worker_id text,
    p_lease_seconds integer,
    p_kinds text[] default null
) returns setof job_queue
    language plpgsql
    security definer
    set search_path = pg_catalog, public
as $$
begin
    if p_lease_seconds is null or p_lease_seconds <= 0 then
        raise exception 'lease must be positive, got %', p_lease_seconds
            using errcode = 'invalid_parameter_value';
    end if;
    if p_worker_id is null or length(p_worker_id) = 0 then
        raise exception 'worker id is required to claim a job'
            using errcode = 'invalid_parameter_value';
    end if;

    return query
    update job_queue j
       set status = 'running',
           locked_by = p_worker_id,
           locked_at = now(),
           lease_expires_at = now() + make_interval(secs => p_lease_seconds),
           attempts = j.attempts + 1
     where j.id = (
               select c.id
               from job_queue c
               where c.status = 'pending'
                 and c.run_at <= now()
                 and (p_kinds is null or c.kind = any (p_kinds))
               order by c.priority, c.run_at, c.id
               for update skip locked
               limit 1
           )
    returning j.*;
end
$$;


-- Extend the lease on a job this worker holds. Returns false when the lease is gone; the worker must
-- then stop and must not write a result.
create or replace function looptake_heartbeat_job(
    p_id uuid,
    p_worker_id text,
    p_lease_seconds integer
) returns boolean
    language plpgsql
    security definer
    set search_path = pg_catalog, public
as $$
declare
    v_rows integer;
begin
    update job_queue
       set lease_expires_at = now() + make_interval(secs => greatest(p_lease_seconds, 1))
     where id = p_id
       and locked_by = p_worker_id
       and status = 'running';

    get diagnostics v_rows = row_count;
    return v_rows = 1;
end
$$;


-- Return jobs whose lease expired to the queue, or bury them when no attempts remain.
-- The lease is the only liveness signal; without this a killed worker leaves a job `running` forever.
create or replace function looptake_reclaim_expired_jobs(p_limit integer default 100)
    returns integer
    language plpgsql
    security definer
    set search_path = pg_catalog, public
as $$
declare
    v_rows integer;
begin
    with expired as (
        select id
        from job_queue
        where status = 'running'
          and lease_expires_at < now()
        order by lease_expires_at
        for update skip locked
        limit greatest(coalesce(p_limit, 100), 1)
    )
    update job_queue j
       set status = case when j.attempts >= j.max_attempts then 'dead' else 'pending' end,
           locked_by = null,
           locked_at = null,
           lease_expires_at = null,
           finished_at = case when j.attempts >= j.max_attempts then now() else null end,
           -- Exponential, capped at an hour.
           run_at = now() + make_interval(secs => least(3600, 10 * (2 ^ least(j.attempts, 8)))),
           last_error = coalesce(j.last_error, 'lease expired; worker presumed dead')
      from expired
     where j.id = expired.id;

    get diagnostics v_rows = row_count;
    return v_rows;
end
$$;


-- Mark a job done. Only the lease holder may.
create or replace function looptake_complete_job(
    p_id uuid,
    p_worker_id text,
    p_result jsonb default null
) returns boolean
    language plpgsql
    security definer
    set search_path = pg_catalog, public
as $$
declare
    v_rows integer;
begin
    update job_queue
       set status = 'succeeded',
           result = p_result,
           finished_at = now(),
           locked_by = null,
           lease_expires_at = null,
           last_error = null
     where id = p_id
       and locked_by = p_worker_id
       and status = 'running';

    get diagnostics v_rows = row_count;
    return v_rows = 1;
end
$$;


-- Report a failure. Returns the resulting status, or null if this worker no longer holds the job.
-- The retry decision lives here so `max_attempts` means the same to every worker.
create or replace function looptake_fail_job(
    p_id uuid,
    p_worker_id text,
    p_error text,
    p_retry_in_seconds integer default null
) returns text
    language plpgsql
    security definer
    set search_path = pg_catalog, public
as $$
declare
    v_status text;
begin
    update job_queue j
       set status = case when j.attempts >= j.max_attempts then 'dead' else 'pending' end,
           last_error = p_error,
           locked_by = null,
           locked_at = null,
           lease_expires_at = null,
           finished_at = case when j.attempts >= j.max_attempts then now() else null end,
           run_at = case
                        when j.attempts >= j.max_attempts then j.run_at
                        else now() + make_interval(
                            secs => coalesce(p_retry_in_seconds, least(3600, 10 * (2 ^ least(j.attempts, 8))))
                        )
                    end
     where j.id = p_id
       and j.locked_by = p_worker_id
       and j.status = 'running'
    returning j.status into v_status;

    return v_status;
end
$$;
