-- Platform operators: the admin flag, disabled accounts, admin keys, flags and the admin audit trail.
--
-- Cross-tenant reads run in a "platform scope": a transaction that sets `looptake.platform = on`
-- (see `Db::platform`). Each tenant table the admin screens read gets a select-only policy keyed on
-- that setting. Writes still go through a team scope or a definer function.

alter table users add column is_platform_admin boolean not null default false;
alter table users add column disabled_at timestamptz;

alter table api_keys add column admin boolean not null default false;


create or replace function looptake_platform_scope() returns boolean
    language sql
    stable
as $$
    select coalesce(current_setting('looptake.platform', true), '') = 'on'
$$;

revoke all on function looptake_platform_scope() from public;
grant execute on function looptake_platform_scope() to looptake_app;

comment on function looptake_platform_scope() is
    'True inside a platform admin transaction. Read by the platform policies below.';


do $$
declare
    v_table text;
begin
    foreach v_table in array array[
        'teams', 'team_members', 'subscriptions', 'credit_ledger', 'job_queue', 'audit_log',
        'generations', 'workspaces'
    ] loop
        execute format(
            'create policy %I on %I for select using (looptake_platform_scope())',
            v_table || '_platform_read',
            v_table
        );
    end loop;
end
$$;


create table feature_flags (
    key text primary key
        constraint feature_flags_key_valid check (key ~ '^[a-z0-9][a-z0-9_.-]{0,63}$'),
    value jsonb not null,
    updated_by uuid references users (id) on delete set null,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

select looptake_attach_updated_at('feature_flags');

alter table feature_flags enable row level security;
alter table feature_flags force row level security;
create policy feature_flags_platform on feature_flags
    for all
    using (looptake_platform_scope())
    with check (looptake_platform_scope());

grant select, insert, update, delete on feature_flags to looptake_app;


create table platform_audit (
    id uuid primary key,
    actor_user_id uuid references users (id) on delete set null,
    actor_key_id uuid,
    action text not null,
    target_type text not null,
    target_id text not null,
    team_id uuid,
    reason text not null,
    metadata jsonb not null default '{}',
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

create index platform_audit_created_idx on platform_audit (created_at desc, id desc);

select looptake_attach_updated_at('platform_audit');

alter table platform_audit enable row level security;
alter table platform_audit force row level security;
create policy platform_audit_platform on platform_audit
    for all
    using (looptake_platform_scope())
    with check (looptake_platform_scope());

-- Append-only, like audit_log.
grant select, insert on platform_audit to looptake_app;


-- Key lookup now says whether the key is an admin key and who minted it.
drop function looptake_authenticate_api_key(bytea);

create function looptake_authenticate_api_key(p_key_hash bytea)
    returns table (
        id uuid,
        team_id uuid,
        name text,
        key_prefix text,
        public_id text,
        scopes text[],
        workspace_id uuid,
        expires_at timestamptz,
        revoked_at timestamptz,
        admin boolean,
        created_by uuid
    )
    language sql
    security definer
    set search_path = pg_catalog, public
as $$
    select k.id,
           k.team_id,
           k.name,
           k.key_prefix,
           k.public_id,
           k.scopes,
           k.workspace_id,
           k.expires_at,
           k.revoked_at,
           k.admin,
           k.created_by
    from api_keys k
    where k.key_hash = p_key_hash
$$;

revoke all on function looptake_authenticate_api_key(bytea) from public;
grant execute on function looptake_authenticate_api_key(bytea) to looptake_app;

comment on function looptake_authenticate_api_key(bytea) is
    'Pre-tenancy key lookup. The only sanctioned read of api_keys without looptake.team_id set.';


-- Retry a dead job. Platform scope only.
create or replace function looptake_admin_retry_job(p_id uuid) returns boolean
    language plpgsql
    security definer
    set search_path = pg_catalog, public
as $$
declare
    v_rows integer;
begin
    if not looptake_platform_scope() then
        raise exception 'job retry needs the platform scope' using errcode = 'insufficient_privilege';
    end if;

    update job_queue
       set status = 'pending',
           attempts = 0,
           run_at = now(),
           locked_by = null,
           locked_at = null,
           lease_expires_at = null,
           finished_at = null
     where id = p_id
       and status = 'dead';

    get diagnostics v_rows = row_count;
    return v_rows = 1;
end
$$;

revoke all on function looptake_admin_retry_job(uuid) from public;
grant execute on function looptake_admin_retry_job(uuid) to looptake_app;


-- Cancel a pending job. A running job holds a worker lease and is refused.
create or replace function looptake_admin_cancel_job(p_id uuid, p_reason text) returns boolean
    language plpgsql
    security definer
    set search_path = pg_catalog, public
as $$
declare
    v_rows integer;
begin
    if not looptake_platform_scope() then
        raise exception 'job cancel needs the platform scope' using errcode = 'insufficient_privilege';
    end if;

    update job_queue
       set status = 'dead',
           last_error = 'cancelled by an operator: ' || coalesce(p_reason, ''),
           finished_at = now()
     where id = p_id
       and status = 'pending';

    get diagnostics v_rows = row_count;
    return v_rows = 1;
end
$$;

revoke all on function looptake_admin_cancel_job(uuid, text) from public;
grant execute on function looptake_admin_cancel_job(uuid, text) to looptake_app;
