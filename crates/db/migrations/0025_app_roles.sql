-- The application roles and their grants.
--
-- RLS does not apply to a table's owner, so two defences: `force row level security` on tenant
-- tables (0001), and these roles, which own nothing and get only what they need. They are `nologin`;
-- the deployment creates its own login role (not superuser, not the owner) and grants one to it:
--
--     create role looptake_api login password '...';
--     grant looptake_app to looptake_api;

do $$
begin
    if not exists (select 1 from pg_roles where rolname = 'looptake_app') then
        create role looptake_app nologin;
    end if;

    -- `looptake_app` plus what only the worker does: write the trend library and claim any tenant's
    -- jobs. Separate, so a compromised API process cannot claim another team's jobs.
    if not exists (select 1 from pg_roles where rolname = 'looptake_worker') then
        create role looptake_worker nologin;
        grant looptake_app to looptake_worker;
    end if;
exception
    when insufficient_privilege then
        raise exception 'cannot create the looptake_app / looptake_worker roles'
            using hint = 'run the migrations as a role with CREATEROLE, or create both roles '
                         'manually (nologin, with looptake_app granted to looptake_worker) and re-run';
end
$$;


-- Connect-time check for the case `force` cannot cover: on the unforced tables (`api_keys`,
-- `attribution_links`, `job_queue`) the owner sees every tenant. `pool::connect` calls this once
-- and refuses to build a pool if it raises. Defined before the `revoke` below so it stays callable.
create or replace function looptake_assert_app_role() returns void
    language plpgsql
    stable
as $$
declare
    v_super boolean;
    v_bypass boolean;
    v_owned text;
begin
    select rolsuper, rolbypassrls into v_super, v_bypass
      from pg_roles where rolname = current_user;

    if coalesce(v_super, false) then
        raise exception 'connected as a superuser (%), which bypasses every row-level security policy', current_user
            using hint = 'connect as a role that is a member of looptake_app and owns nothing';
    end if;

    if coalesce(v_bypass, false) then
        raise exception 'connected as %, which has BYPASSRLS', current_user
            using hint = 'connect as a role that is a member of looptake_app and owns nothing';
    end if;

    select string_agg(tablename, ', ')
      into v_owned
      from pg_tables
     where schemaname = 'public'
       and tableowner = current_user;

    if v_owned is not null then
        raise exception 'connected as %, which owns tables and is therefore exempt from their unforced policies: %',
            current_user, v_owned
            using hint = 'the migration owner and the application role must be different roles';
    end if;
end
$$;

comment on function looptake_assert_app_role() is
    'Raises unless the connected role is subject to row-level security. Called once by pool::connect.';


-- Postgres grants EXECUTE on new functions to PUBLIC; revoke it all, then grant by name.
revoke execute on all functions in schema public from public;

-- No `alter default privileges` for tables: a new table stays invisible to the app until someone
-- writes its grant, so a forgotten grant fails loudly instead of leaking.

grant usage on schema public to looptake_app;

do $$
declare
    -- Full CRUD.
    v_readwrite constant text[] := array[
        'teams', 'users', 'team_members', 'sessions', 'api_keys', 'workspaces', 'brand_contexts',
        'social_accounts', 'influencers', 'influencer_videos', 'assets', 'generations', 'content',
        'studio_renders', 'posts', 'post_targets', 'automations', 'subscriptions', 'invoices',
        'usage_counters', 'idempotency_keys', 'webhooks', 'webhook_deliveries', 'attribution_links'
    ];

    -- Append-only: no UPDATE or DELETE.
    v_append_only constant text[] := array['credit_ledger', 'audit_log'];

    v_table text;
begin
    foreach v_table in array v_readwrite loop
        execute format('grant select, insert, update, delete on %I to looptake_app', v_table);
    end loop;

    foreach v_table in array v_append_only loop
        execute format('grant select, insert on %I to looptake_app', v_table);
    end loop;
end
$$;

-- The shared trend library: read for everyone, write for the refresh job only.
grant select on trends to looptake_app;
grant insert, update on trends to looptake_worker;

-- Readable through its policy; writable only through the job functions, so no one can un-lease a
-- running job with a direct update.
grant select on job_queue to looptake_app;

-- The accessors every policy calls. Without EXECUTE, RLS queries fail instead of filtering.
grant execute on function looptake_current_team_id() to looptake_app;
grant execute on function looptake_current_user_id() to looptake_app;

-- Readiness probe and the connect-time role check.
grant execute on function looptake_rls_audit() to looptake_app;
grant execute on function looptake_assert_rls_complete() to looptake_app;
grant execute on function looptake_assert_app_role() to looptake_app;

-- Pre-tenancy lookups and the atomic counters.
grant execute on function looptake_authenticate_api_key(bytea) to looptake_app;
grant execute on function looptake_touch_api_key(uuid, timestamptz) to looptake_app;
grant execute on function looptake_resolve_attribution_link(text, timestamptz) to looptake_app;
grant execute on function looptake_consume_quota(uuid, date, text, integer, integer) to looptake_app;
grant execute on function looptake_enqueue_job(uuid, uuid, uuid, text, jsonb, timestamptz, integer, integer, text) to looptake_app;

-- Claiming is the worker's alone.
grant execute on function looptake_claim_job(text, integer, text[]) to looptake_worker;
grant execute on function looptake_heartbeat_job(uuid, text, integer) to looptake_worker;
grant execute on function looptake_complete_job(uuid, text, jsonb) to looptake_worker;
grant execute on function looptake_fail_job(uuid, text, text, integer) to looptake_worker;
grant execute on function looptake_reclaim_expired_jobs(integer) to looptake_worker;

-- Never granted: `looptake_attach_updated_at`, `looptake_enable_tenant_rls`. Migration-only.


-- Fail if the application role owns a table: an owner is exempt from its policies.
do $$
declare
    v_owned text;
begin
    select string_agg(tablename, ', ')
      into v_owned
      from pg_tables
     where schemaname = 'public'
       and tableowner in ('looptake_app', 'looptake_worker');

    if v_owned is not null then
        raise exception 'the application role owns tables and therefore bypasses their policies: %', v_owned
            using hint = 'run migrations as a separate owner role; looptake_app must only ever be granted access';
    end if;
end
$$;
