-- The shared analytics report: a signed, expiring, revocable link showing one workspace's numbers
-- for one period to someone with no account.
--
-- A row, not a self-describing token, so the link can be revoked (clear the sealed per-row secret)
-- and attributed. The period is two absolute instants fixed at mint time, so the report never
-- turns into a live feed. The reader sees only `post_targets` filtered by workspace and period.


-- ── the report ──
create table analytics_reports (
    id uuid primary key,

    team_id uuid not null references teams (id) on delete cascade,
    workspace_id uuid not null,

    -- Minter, if a user (null for an API key or a deleted user). `recipient_label` is what audit reads.
    created_by uuid references users (id) on delete set null,

    -- Who the link was for, as typed by the minter.
    recipient_label text not null
        constraint analytics_reports_label_present check (length(btrim(recipient_label)) > 0),

    -- Sealed with `SealPurpose::ReportToken`. Nulled on revoke.
    secret bytea,

    -- The period, frozen at mint time.
    period_from timestamptz not null,
    period_to timestamptz not null,
    -- The window label the customer chose, for display only. Never used to compute a range.
    window_label text not null
        constraint analytics_reports_window_valid check (window_label in ('7d', '28d', '90d')),

    constraint analytics_reports_period_ordered check (period_to > period_from),

    -- Required: a link that shows a brand's numbers is a credential and must expire.
    expires_at timestamptz not null,
    revoked_at timestamptz,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    constraint analytics_reports_workspace_fk foreign key (team_id, workspace_id)
        references workspaces (team_id, id) on delete cascade
);

create index analytics_reports_workspace_idx on analytics_reports (workspace_id, created_at desc);

select looptake_attach_updated_at('analytics_reports');

comment on column analytics_reports.period_from is
    'Start of the frozen reporting period, written at mint time. Absolute rather than derived from '
    'window_label, so a link shared in August still shows August in October.';

comment on column analytics_reports.window_label is
    'The window the customer picked, kept as a caption for the page. Nothing computes a range from '
    'it; period_from and period_to are the range.';

-- Not forced, as in 0021 and 0032: the owner-run resolver serves callers with no tenant.
select looptake_enable_tenant_rls('analytics_reports', false);


-- ── the crossing ──
--
-- Resolve a report for a caller with no tenant (see `pool.rs`): primary key in, one row out, no
-- writes. Returns the secret for `apps/api` to verify in constant time with
-- `looptake_providers::mac_hex`. Applies expiry and revocation. Returns the period from the row, so
-- the caller cannot widen it.
create or replace function looptake_resolve_analytics_report(p_id uuid, p_at timestamptz)
    returns table (id uuid, team_id uuid, workspace_id uuid, secret bytea,
                   recipient_label text, period_from timestamptz, period_to timestamptz,
                   window_label text, expires_at timestamptz)
    language sql
    stable
    security definer
    set search_path = pg_catalog, public
as $$
    select r.id, r.team_id, r.workspace_id, r.secret, r.recipient_label,
           r.period_from, r.period_to, r.window_label, r.expires_at
      from analytics_reports r
     where r.id = p_id
       and r.revoked_at is null
       and r.secret is not null
       and r.expires_at > p_at
$$;

comment on function looptake_resolve_analytics_report(uuid, timestamptz) is
    'Shared analytics report lookup. Returns nothing for unknown, expired or revoked reports; the '
    'signature is verified by the application against the returned secret.';


-- ── grants ──
--
-- Explicit: 0025 gives new tables no default privileges.
grant select, insert, update, delete on analytics_reports to looptake_app;

-- Revoke PUBLIC's default EXECUTE, then grant.
revoke all on function looptake_resolve_analytics_report(uuid, timestamptz) from public;
grant execute on function looptake_resolve_analytics_report(uuid, timestamptz) to looptake_app;


-- ── the completeness check, with `analytics_reports` added to the unforced list ──
--
-- Re-declared in full: applied migrations cannot be edited (sqlx checksums them).
create or replace function looptake_assert_rls_complete() returns void
    language plpgsql
    stable
as $$
declare
    -- Reachable without a tenant scope, on purpose. Unchanged from 0024.
    --
    --   users, sessions   the identity plane; used before a tenant is known (see 0003).
    --   trends            platform-wide data (see 0022).
    --   _sqlx_migrations  sqlx bookkeeping.
    v_unscoped constant text[] := array['users', 'sessions', 'trends', '_sqlx_migrations'];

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
