-- Share links: a public page and an embed for one Lab take or one library asset.
--
-- One row per shared item. Sharing writes it and revoking deletes it, so an item with no row is
-- not shared and a revoked token never comes back. The token is the whole credential: 16 random
-- bytes, base64url. It is stored as it is, because the owner reads the link again to copy it, and it
-- opens only what the page shows: the media, a title, the model and, when the owner chose, the
-- prompt.

-- The composite keys below need these. A link names an item of its own team or none.
alter table lab_items add constraint lab_items_team_id_unique unique (team_id, id);
alter table assets add constraint assets_team_id_unique unique (team_id, id);

create table share_links (
    id uuid primary key,

    team_id uuid not null references teams (id) on delete cascade,

    -- Exactly one: the take or the asset the link shows. Deleting it deletes the link.
    lab_item_id uuid,
    asset_id uuid,

    token text not null
        constraint share_links_token_shape check (token ~ '^[A-Za-z0-9_-]{22}$'),

    title text not null
        constraint share_links_title_present check (length(btrim(title)) between 1 and 120),

    -- Whether the page shows the prompt the take was made from.
    show_prompt boolean not null default false,

    -- Who shared it. `set null` on user delete; null for an API key.
    created_by uuid references users (id) on delete set null,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    constraint share_links_one_target check (num_nonnulls(lab_item_id, asset_id) = 1),
    constraint share_links_lab_item_fk foreign key (team_id, lab_item_id)
        references lab_items (team_id, id) on delete cascade,
    constraint share_links_asset_fk foreign key (team_id, asset_id)
        references assets (team_id, id) on delete cascade
);

create unique index share_links_token_key on share_links (token);
-- One link per item. Also the indexes the cascades use.
create unique index share_links_lab_item_key on share_links (lab_item_id) where lab_item_id is not null;
create unique index share_links_asset_key on share_links (asset_id) where asset_id is not null;

select looptake_attach_updated_at('share_links');

-- Not forced, as in 0021, 0032 and 0037: the owner-run resolver serves callers with no tenant.
select looptake_enable_tenant_rls('share_links', false);


-- ── the crossing ──
--
-- Resolve a token for a caller with no tenant (see `pool.rs`): a token in, one row out, no writes.
-- Returns the team and the item, which `apps/api` then reads under an ordinary team scope.
create or replace function looptake_resolve_share_link(p_token text)
    returns table (team_id uuid, lab_item_id uuid, asset_id uuid, title text,
                   show_prompt boolean)
    language sql
    stable
    security definer
    set search_path = pg_catalog, public
as $$
    select s.team_id, s.lab_item_id, s.asset_id, s.title, s.show_prompt
      from share_links s
     where s.token = p_token
$$;

comment on function looptake_resolve_share_link(text) is
    'Share link lookup. Returns nothing for an unknown or revoked token.';


-- ── grants ──
grant select, insert, update, delete on share_links to looptake_app;

revoke all on function looptake_resolve_share_link(text) from public;
grant execute on function looptake_resolve_share_link(text) to looptake_app;


-- ── the completeness check, with `share_links` added to the unforced list ──
--
-- Re-declared in full: applied migrations cannot be edited.
create or replace function looptake_assert_rls_complete() returns void
    language plpgsql
    stable
as $$
declare
    -- Reachable without a tenant scope, on purpose:
    --
    --   users, sessions        the identity plane; used before a tenant is known (see 0003).
    --   user_recovery_codes    redeemed by the sign-in challenge, before a tenant exists.
    --   oauth_clients          registered by the client itself, before any person signs in (0096).
    --   oauth_requests         stored by `/oauth/authorize`, before the person signs in (0096).
    --   trends                 platform-wide data (see 0022).
    --   _sqlx_migrations       sqlx bookkeeping.
    v_unscoped constant text[] := array['users', 'sessions', 'trends', 'user_recovery_codes', 'oauth_clients', 'oauth_requests', '_sqlx_migrations'];

    -- Policies, but not forced: each has a `security definer` crossing that runs as the owner (job
    -- claim 0019, API key authentication 0006, short-link 0021, review link 0032, analytics report
    -- 0037, OAuth code and token lookup 0096, share link 0113). The policy still binds
    -- `looptake_app`, and `looptake_assert_app_role()` rejects the owner.
    v_unforced constant text[] := array['job_queue', 'api_keys', 'attribution_links',
                                        'approval_batches', 'analytics_reports',
                                        'oauth_grants', 'oauth_codes', 'oauth_tokens',
                                        'share_links'];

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
