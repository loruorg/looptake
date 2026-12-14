-- Asserts that every table has a tenant policy. A missing policy is invisible at runtime, so the
-- allow lists below are explicit and changing them needs an edit here.

create or replace function looptake_assert_rls_complete() returns void
    language plpgsql
    stable
as $$
declare
    -- Reachable without a tenant scope, on purpose:
    --
    --   users, sessions   the identity plane; used before a tenant is known (see 0003).
    --   trends            platform-wide data (see 0022).
    --   _sqlx_migrations  sqlx bookkeeping.
    v_unscoped constant text[] := array['users', 'sessions', 'trends', '_sqlx_migrations'];

    -- Policies, but not forced: each has a `security definer` crossing that runs as the owner (job
    -- claim 0019, API key authentication 0006, short-link resolver 0021). The policy still binds
    -- `looptake_app`, and `looptake_assert_app_role()` rejects connecting as the owner.
    v_unforced constant text[] := array['job_queue', 'api_keys', 'attribution_links'];

    v_problem text;
begin
    select string_agg(format('%s (rls=%s, forced=%s, policies=%s)',
                             a.table_name, a.rls_enabled, a.rls_forced, a.policy_count), ', ')
      into v_problem
      from looptake_rls_audit() a
     where a.table_name <> all (v_unscoped)
       and (
            not a.rls_enabled
            or a.policy_count = 0
            or (not a.rls_forced and a.table_name <> all (v_unforced))
       );

    if v_problem is not null then
        raise exception 'tables without complete row-level security: %', v_problem
            using hint = 'call looptake_enable_tenant_rls(''<table>'') in the migration that creates it, '
                         'or add it to an allow list in 0024_rls_completeness.sql with a reason';
    end if;
end
$$;

comment on function looptake_assert_rls_complete() is
    'Raises unless every tenant table has RLS enabled, forced and policied. Called at the end of the migration set and by the API readiness probe.';


-- Run inside the migration, so a schema that fails the check cannot be applied.
select looptake_assert_rls_complete();
