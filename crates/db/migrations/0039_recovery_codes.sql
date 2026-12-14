-- TOTP recovery codes, stored hashed (previously only the count was kept, so codes could not be
-- redeemed).
--
-- A table, so redeeming is one `update ... where used_at is null returning` statement and a code
-- works once even under races. Spent codes keep `used_at` as evidence; `(user_id, code_hash)` stays
-- unique including spent rows.
create table user_recovery_codes (
    id uuid primary key,

    user_id uuid not null references users (id) on delete cascade,

    -- SHA-256 (hex) of the code as shown. The plaintext exists in one response only.
    code_hash text not null,

    created_at timestamptz not null default now(),

    -- Null until spent; the redeem guard and the partial index key.
    used_at timestamptz,

    constraint user_recovery_codes_unique unique (user_id, code_hash)
);

-- The redeem path: one user's unspent codes.
create index user_recovery_codes_unspent_idx
    on user_recovery_codes (user_id)
 where used_at is null;

-- Dropped: the remaining count is now `count(*) where used_at is null`.
alter table users
    drop constraint users_recovery_codes_non_negative;

alter table users
    drop column recovery_codes_remaining;

-- ── grants ──
--
-- Explicit: 0025 gives new tables no default privileges. `delete` is only for
-- `replace_recovery_codes`, which clears the previous enrolment before a new set.
grant select, insert, update, delete on user_recovery_codes to looptake_app;


-- ── the completeness check, with `user_recovery_codes` on the unscoped list ──
--
-- Read and written during the sign-in challenge, before a tenant exists, like `users` and
-- `sessions`; reachable only by `user_id`. Re-declared in full: applied migrations cannot be edited.
create or replace function looptake_assert_rls_complete() returns void
    language plpgsql
    stable
as $$
declare
    -- Reachable without a tenant scope, on purpose:
    --
    --   users, sessions        the identity plane; used before a tenant is known (see 0003).
    --   user_recovery_codes    redeemed by the sign-in challenge, before a tenant exists.
    --   trends                 platform-wide data (see 0022).
    --   _sqlx_migrations       sqlx bookkeeping.
    v_unscoped constant text[] := array['users', 'sessions', 'trends', 'user_recovery_codes', '_sqlx_migrations'];

    -- Policies, but not forced: each has a `security definer` crossing that runs as the owner (job
    -- claim 0019, API key authentication 0006, short-link 0021, review link 0032, analytics report 0037).
    -- The policy still binds `looptake_app`, and `looptake_assert_app_role()` rejects the owner.
    v_unforced constant text[] := array['job_queue', 'api_keys', 'attribution_links',
                                        'approval_batches', 'analytics_reports'];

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

-- `create or replace` grants EXECUTE to PUBLIC again, so revoke and grant are repeated.
revoke all on function looptake_assert_rls_complete() from public;
grant execute on function looptake_assert_rls_complete() to looptake_app;

select looptake_assert_rls_complete();
select looptake_assert_functions_locked_down();
