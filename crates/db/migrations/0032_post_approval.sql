-- Post approval: a human gate between "scheduled" and "published", two new roles, and a signed
-- link that lets a stakeholder with no account review a batch.
--
-- Every default means "no approval demanded" (switch off, `approval_status` null, no backfill), so
-- applying this changes nothing already running.


-- ── the two new roles ──
--
-- Both are narrower than `member`:
--   reviewer     approves and rejects; cannot publish, create or spend.
--   contributor  creates and schedules; cannot approve. Its posts always wait for approval,
--                whatever the workspace switch says.
-- Permissions are scope sets in `looptake_core::Scope`, not a role ladder.
alter table team_members drop constraint team_members_role_valid;
alter table team_members add constraint team_members_role_valid
    check (role in ('owner', 'admin', 'member', 'reviewer', 'contributor'));


-- ── the workspace switch ──
--
-- Per workspace (a brand), since one team may gate one brand and not another.
alter table workspaces add column approval_required boolean not null default false;

comment on column workspaces.approval_required is
    'When true, every post created in this workspace starts as approval_status = pending. Off by '
    'default; turning it on governs posts created after it, never posts already in the calendar.';


-- ── the external reviewer's batch ──
--
-- One row per review link. A token names a batch and the batch names its posts, so the link can
-- act on nothing else. The HMAC secret is per batch and sealed at rest, so clearing it revokes every
-- token ever issued for the batch.
create table approval_batches (
    id uuid primary key,

    team_id uuid not null references teams (id) on delete cascade,
    workspace_id uuid not null,

    -- Who minted it. `set null` on user delete: the history stays.
    created_by uuid references users (id) on delete set null,

    -- Who the link was for, as typed by the minter at mint time. The only "who" an external
    -- reviewer will ever have.
    recipient_label text not null
        constraint approval_batches_label_present check (length(btrim(recipient_label)) > 0),

    -- Sealed with `SealPurpose::ReviewToken`. Nulled on revoke.
    secret bytea,

    -- Required: a link that grants approve/reject is a credential and must expire.
    expires_at timestamptz not null,
    revoked_at timestamptz,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    constraint approval_batches_workspace_fk foreign key (team_id, workspace_id)
        references workspaces (team_id, id) on delete cascade
);

create index approval_batches_workspace_idx on approval_batches (workspace_id, created_at desc);

select looptake_attach_updated_at('approval_batches');

-- Not forced, as with `attribution_links` (0021): the owner-run resolver serves callers with no tenant.
select looptake_enable_tenant_rls('approval_batches', false);


-- Resolve a review batch for a caller with no tenant (a tenant crossing; see `pool.rs`). Takes a
-- primary key, returns one row, writes nothing.
--
-- Returns the secret; `apps/api` verifies the MAC in constant time with
-- `looptake_providers::webhook::mac_hex`. Expiry and revocation are checked here and the token also
-- signs its own expiry, so either check alone refuses a stale link.
create or replace function looptake_resolve_approval_batch(p_id uuid, p_at timestamptz)
    returns table (id uuid, team_id uuid, workspace_id uuid, secret bytea,
                   recipient_label text, expires_at timestamptz)
    language sql
    stable
    security definer
    set search_path = pg_catalog, public
as $$
    select b.id, b.team_id, b.workspace_id, b.secret, b.recipient_label, b.expires_at
      from approval_batches b
     where b.id = p_id
       and b.revoked_at is null
       and b.secret is not null
       and b.expires_at > p_at
$$;

comment on function looptake_resolve_approval_batch(uuid, timestamptz) is
    'External review link lookup. Returns nothing for unknown, expired or revoked batches; the '
    'signature is verified by the application against the returned secret.';


-- ── the decision, on the row that publishes ──
--
-- On `posts` only (see `looptake_core::ApprovalStatus`): some post sources have no generation.
-- Null means no approval was demanded, not "not yet approved"; no backfill, as with `0029`.
alter table posts add column approval_status text
    constraint posts_approval_status_valid
        check (approval_status is null or approval_status in ('pending', 'approved', 'rejected'));

alter table posts add column approval_batch_id uuid
    references approval_batches (id) on delete set null;

-- Null for an external reviewer; `approval_note` then carries the batch's recipient label.
alter table posts add column approval_decided_by uuid references users (id) on delete set null;
alter table posts add column approval_decided_at timestamptz;

-- The reviewer's reason, shown to the author.
alter table posts add column approval_note text;

-- A decided row must have a decision time. `pending` is exempt.
alter table posts add constraint posts_approval_decided_has_time
    check (approval_status is null or approval_status = 'pending' or approval_decided_at is not null);

-- The review queue, soonest first. Partial: the column is null on most rows.
create index posts_awaiting_approval_idx on posts (workspace_id, scheduled_time nulls last)
    where approval_status = 'pending';

-- The external reviewer's query: every post in one batch.
create index posts_approval_batch_idx on posts (approval_batch_id)
    where approval_batch_id is not null;


-- ── grants ──
--
-- Explicit: 0025 gives new tables no default privileges.
grant select, insert, update, delete on approval_batches to looptake_app;
grant execute on function looptake_resolve_approval_batch(uuid, timestamptz) to looptake_app;


-- ── the completeness check, with `approval_batches` added to the unforced list ──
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
    -- claim 0019, API key authentication 0006, short-link resolver 0021, review-link resolver here).
    -- The policy still binds `looptake_app`, and `looptake_assert_app_role()` rejects the owner.
    v_unforced constant text[] := array['job_queue', 'api_keys', 'attribution_links',
                                        'approval_batches'];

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

-- `create or replace` grants EXECUTE to PUBLIC again, so 0025's revoke and grant are repeated.
revoke execute on function looptake_assert_rls_complete() from public;
grant execute on function looptake_assert_rls_complete() to looptake_app;

select looptake_assert_rls_complete();
