-- Foundation: the tenancy accessor, the updated_at trigger and the RLS generator.
--
-- No extensions: ids are minted by the application before the INSERT (storage keys need them
-- first), and case-insensitive email uses a unique index on `lower(email)`.


-- The tenant of the current transaction, or NULL. Every RLS policy reads this.
--
-- - `missing_ok = true`: an unset setting returns NULL instead of raising.
-- - `nullif(..., '')`: the pool clears scope with '', and `''::uuid` would error.
-- - `stable`, not `immutable`: the value changes within a session; caching it would leak tenants.
create or replace function looptake_current_team_id() returns uuid
    language sql
    stable
as $$
    select nullif(current_setting('looptake.team_id', true), '')::uuid
$$;

comment on function looptake_current_team_id() is
    'Tenant of the current transaction, NULL when unscoped. Every RLS policy reads this.';


-- The acting user of the current transaction, or NULL (workers and API keys have no user).
create or replace function looptake_current_user_id() returns uuid
    language sql
    stable
as $$
    select nullif(current_setting('looptake.user_id', true), '')::uuid
$$;

comment on function looptake_current_user_id() is
    'Acting user of the current transaction, NULL for machine actors (worker, API key).';


-- Sets `updated_at` on every update, so no statement can forget it.
create or replace function looptake_set_updated_at() returns trigger
    language plpgsql
as $$
begin
    new.updated_at := now();
    return new;
end
$$;


-- Attach the `updated_at` trigger to a table.
create or replace function looptake_attach_updated_at(p_table text) returns void
    language plpgsql
as $$
begin
    execute format(
        'create trigger %I before update on %I for each row execute function looptake_set_updated_at()',
        p_table || '_set_updated_at',
        p_table
    );
end
$$;


-- Enable RLS on a tenant table with the standard policy (both `using` and `with check`).
--
-- `force` is needed because RLS does not apply to the table owner; 0025 adds a non-owner app role too.
create or replace function looptake_enable_tenant_rls(p_table text, p_force boolean default true) returns void
    language plpgsql
as $$
begin
    execute format('alter table %I enable row level security', p_table);
    if p_force then
        execute format('alter table %I force row level security', p_table);
    end if;

    -- Redundant with `team_id = NULL`, but explicit: an unscoped session sees nothing.
    execute format(
        'create policy %I on %I for all
             using (looptake_current_team_id() is not null and team_id = looptake_current_team_id())
             with check (looptake_current_team_id() is not null and team_id = looptake_current_team_id())',
        p_table || '_tenant_isolation',
        p_table
    );
end
$$;


-- Tables in `public` with their RLS state. 0024 and the readiness probe check it against an allow list.
create or replace function looptake_rls_audit()
    returns table (table_name text, rls_enabled boolean, rls_forced boolean, policy_count bigint)
    language sql
    stable
as $$
    select c.relname::text,
           c.relrowsecurity,
           c.relforcerowsecurity,
           (select count(*) from pg_policy p where p.polrelid = c.oid)
    from pg_class c
    join pg_namespace n on n.oid = c.relnamespace
    where n.nspname = 'public'
      and c.relkind = 'r'
    order by c.relname
$$;
