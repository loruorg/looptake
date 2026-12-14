-- Revoke PUBLIC's default EXECUTE from three functions created after 0025's one-time revoke, and
-- grant them by name:
--
--   looptake_resolve_approval_batch  (0032)  `security definer`; returns a sealed secret
--   looptake_live_carry              (0031)  called by credit statements; needs an explicit grant
--   looptake_carry_draw              (0031)  same
--
-- Revoke, then grant: idempotent, and keeps 0032's grant to `looptake_app`. Privileges only.


-- ── the external review-link resolver (0032) ──
--
-- `looptake_app` keeps it: `approvals::resolve` calls it on the unscoped pool.
revoke all on function looptake_resolve_approval_batch(uuid, timestamptz) from public;
grant execute on function looptake_resolve_approval_batch(uuid, timestamptz) to looptake_app;


-- ── the two carry helpers (0031) ──
--
-- Granted: `credit_ledger` statements composed by the app call both.
revoke all on function looptake_live_carry(bigint, timestamptz, timestamptz) from public;
grant execute on function looptake_live_carry(bigint, timestamptz, timestamptz) to looptake_app;

revoke all on function looptake_carry_draw(bigint, bigint, timestamptz, bigint, timestamptz)
    from public;
grant execute on function looptake_carry_draw(bigint, bigint, timestamptz, bigint, timestamptz)
    to looptake_app;


-- ── the rule, asserted ──
--
-- No function in the schema may be executable by PUBLIC. The two migration-only helpers from 0025
-- are covered: revoked there, granted to nobody.
create or replace function looptake_assert_functions_locked_down() returns void
    language plpgsql
    stable
as $$
declare
    v_problem text;
begin
    select string_agg(p.proname, ', ' order by p.proname)
      into v_problem
      from pg_proc p
      join pg_namespace n on n.oid = p.pronamespace
     where n.nspname = 'public'
       and p.proname like 'looptake\_%'
       and has_function_privilege('public', p.oid, 'execute');

    if v_problem is not null then
        raise exception 'functions still executable by PUBLIC: %', v_problem
            using hint = 'every migration that creates a function must write '
                         '`revoke all on function <sig> from public` beside the create, and then '
                         'grant it to the role that actually calls it — see 0025 and 0026';
    end if;
end
$$;

-- Revoked like everything else, or the assertion would fail on itself after a `create or replace`.
revoke all on function looptake_assert_functions_locked_down() from public;
grant execute on function looptake_assert_functions_locked_down() to looptake_app;

select looptake_assert_functions_locked_down();
