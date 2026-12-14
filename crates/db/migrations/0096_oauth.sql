-- OAuth 2.1 for the hosted MCP server: clients, pending authorization requests, grants, codes and
-- tokens. Every credential is stored as its SHA-256; the string is shown once.
--
-- `oauth_clients` and `oauth_requests` exist before any tenant: a client registers itself, and a
-- request is stored before the person signs in. They join the unscoped list. Grants, codes and
-- tokens belong to a team, and the token endpoint and the bearer check read them before the team is
-- known, so they follow `api_keys` (0006): tenant policy, not forced, one `security definer`
-- lookup per credential, hash in and at most one row out.


create table oauth_clients (
    id uuid primary key,

    -- `lt_client_…` for a registered client; the https URL of its metadata document otherwise.
    client_id text not null
        constraint oauth_clients_client_id_bounded check (length(client_id) between 1 and 2048),
    kind text not null
        constraint oauth_clients_kind_valid check (kind in ('registered', 'metadata')),

    -- As the client describes itself. Unverified: the consent page shows the redirect host too.
    client_name text
        constraint oauth_clients_name_bounded check (length(client_name) <= 200),
    client_uri text
        constraint oauth_clients_uri_bounded check (length(client_uri) <= 2048),
    logo_uri text
        constraint oauth_clients_logo_bounded check (length(logo_uri) <= 2048),

    redirect_uris text[] not null
        constraint oauth_clients_redirects_bounded check (cardinality(redirect_uris) between 1 and 10),
    grant_types text[] not null default array['authorization_code', 'refresh_token']
        constraint oauth_clients_grant_types_valid
            check (grant_types <@ array['authorization_code', 'refresh_token']),
    token_endpoint_auth_method text not null
        constraint oauth_clients_auth_method_valid
            check (token_endpoint_auth_method in ('none', 'client_secret_post', 'client_secret_basic')),
    -- SHA-256 of the secret. A public client has none, a confidential one always has one.
    secret_hash bytea
        constraint oauth_clients_secret_hash_length check (octet_length(secret_hash) = 32),

    -- When a metadata document was last read. It is read again once it is an hour old.
    fetched_at timestamptz,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    constraint oauth_clients_secret_matches_method
        check ((token_endpoint_auth_method = 'none') = (secret_hash is null))
);

create unique index oauth_clients_client_id_key on oauth_clients (client_id);

select looptake_attach_updated_at('oauth_clients');

grant select, insert, update, delete on oauth_clients to looptake_app;


-- One authorization request, from `GET /oauth/authorize` to the consent decision. Ten minutes.
create table oauth_requests (
    -- Random (v4): it is in the consent page's address, and it is the request's only handle.
    id uuid primary key,

    client_id uuid not null references oauth_clients (id) on delete cascade,
    -- Already matched against the client's registered list.
    redirect_uri text not null
        constraint oauth_requests_redirect_bounded check (length(redirect_uri) <= 2048),
    scopes text[] not null
        constraint oauth_requests_scopes_valid
            check (cardinality(scopes) >= 1 and scopes <@ array['read', 'create', 'publish']),
    state text not null
        constraint oauth_requests_state_bounded check (length(state) between 1 and 1024),
    -- The S256 challenge: 43 characters of base64url.
    code_challenge text not null
        constraint oauth_requests_challenge_length check (length(code_challenge) = 43),
    resource text not null,

    expires_at timestamptz not null,
    created_at timestamptz not null default now()
);

create index oauth_requests_expiry_idx on oauth_requests (expires_at);

grant select, insert, update, delete on oauth_requests to looptake_app;


-- What one person allowed one client to do for one team. Every code and token hangs off a grant,
-- so revoking it ends the whole family.
create table oauth_grants (
    id uuid primary key,

    team_id uuid not null references teams (id) on delete cascade,
    user_id uuid not null references users (id) on delete cascade,
    client_id uuid not null references oauth_clients (id) on delete cascade,

    -- The OAuth scope words. Mapped onto `looptake_core::Scope` per request, intersected with
    -- what the member's role grants at that moment.
    scopes text[] not null
        constraint oauth_grants_scopes_valid
            check (cardinality(scopes) >= 1 and scopes <@ array['read', 'create', 'publish']),
    -- The audience: the MCP server's URL.
    resource text not null,

    last_used_at timestamptz,
    revoked_at timestamptz,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

create index oauth_grants_user_idx on oauth_grants (team_id, user_id) where revoked_at is null;

select looptake_attach_updated_at('oauth_grants');
-- Not forced, like `api_keys`: the lookups below run as the owner before any scope exists.
select looptake_enable_tenant_rls('oauth_grants', false);

grant select, insert, update, delete on oauth_grants to looptake_app;


-- An authorization code: single use, ten minutes.
create table oauth_codes (
    code_hash bytea primary key
        constraint oauth_codes_hash_length check (octet_length(code_hash) = 32),

    team_id uuid not null references teams (id) on delete cascade,
    grant_id uuid not null references oauth_grants (id) on delete cascade,

    redirect_uri text not null,
    code_challenge text not null
        constraint oauth_codes_challenge_length check (length(code_challenge) = 43),

    expires_at timestamptz not null,
    -- Set by the exchange. A second exchange revokes the grant (RFC 6749 §4.1.2).
    used_at timestamptz,

    created_at timestamptz not null default now()
);

create index oauth_codes_grant_idx on oauth_codes (grant_id);

select looptake_enable_tenant_rls('oauth_codes', false);

grant select, insert, update, delete on oauth_codes to looptake_app;


-- Access tokens (one hour) and refresh tokens (thirty days, rotated on use).
create table oauth_tokens (
    id uuid primary key,

    team_id uuid not null references teams (id) on delete cascade,
    grant_id uuid not null references oauth_grants (id) on delete cascade,

    kind text not null
        constraint oauth_tokens_kind_valid check (kind in ('access', 'refresh')),
    token_hash bytea not null
        constraint oauth_tokens_hash_length check (octet_length(token_hash) = 32),

    expires_at timestamptz not null,
    -- A refresh token's rotation. A second use revokes the grant.
    used_at timestamptz,
    revoked_at timestamptz,

    created_at timestamptz not null default now()
);

create unique index oauth_tokens_hash_key on oauth_tokens (token_hash);
create index oauth_tokens_grant_idx on oauth_tokens (grant_id);

select looptake_enable_tenant_rls('oauth_tokens', false);

grant select, insert, update, delete on oauth_tokens to looptake_app;


-- Pre-tenancy token lookup, for the bearer check, the refresh grant and revocation. Returns revoked
-- and expired tokens too, so the caller decides and a log can say why.
create or replace function looptake_oauth_authenticate(p_token_hash bytea)
    returns table (
        id uuid,
        kind text,
        grant_id uuid,
        team_id uuid,
        user_id uuid,
        client_id uuid,
        scopes text[],
        resource text,
        expires_at timestamptz,
        used_at timestamptz,
        revoked_at timestamptz,
        grant_revoked_at timestamptz
    )
    language sql
    stable
    security definer
    set search_path = pg_catalog, public
as $$
    select t.id, t.kind, t.grant_id, t.team_id, g.user_id, g.client_id, g.scopes, g.resource,
           t.expires_at, t.used_at, t.revoked_at, g.revoked_at
      from oauth_tokens t
      join oauth_grants g on g.id = t.grant_id
     where t.token_hash = p_token_hash
$$;

comment on function looptake_oauth_authenticate(bytea) is
    'Pre-tenancy OAuth token lookup. The only sanctioned read of oauth_tokens without looptake.team_id set.';

revoke all on function looptake_oauth_authenticate(bytea) from public;
grant execute on function looptake_oauth_authenticate(bytea) to looptake_app;


-- Pre-tenancy code lookup for the token endpoint. A pure read: the exchange marks the code used
-- inside the team's own scope.
create or replace function looptake_oauth_find_code(p_code_hash bytea)
    returns table (
        grant_id uuid,
        team_id uuid,
        user_id uuid,
        client_id uuid,
        scopes text[],
        resource text,
        redirect_uri text,
        code_challenge text,
        expires_at timestamptz,
        used_at timestamptz,
        grant_revoked_at timestamptz
    )
    language sql
    stable
    security definer
    set search_path = pg_catalog, public
as $$
    select c.grant_id, c.team_id, g.user_id, g.client_id, g.scopes, g.resource, c.redirect_uri,
           c.code_challenge, c.expires_at, c.used_at, g.revoked_at
      from oauth_codes c
      join oauth_grants g on g.id = c.grant_id
     where c.code_hash = p_code_hash
$$;

comment on function looptake_oauth_find_code(bytea) is
    'Pre-tenancy authorization code lookup for the token endpoint.';

revoke all on function looptake_oauth_find_code(bytea) from public;
grant execute on function looptake_oauth_find_code(bytea) to looptake_app;


-- Records a grant's `last_used_at` after the request, like `looptake_touch_api_key`.
create or replace function looptake_oauth_touch_grant(p_id uuid, p_at timestamptz) returns void
    language sql
    security definer
    set search_path = pg_catalog, public
as $$
    update oauth_grants set last_used_at = p_at
     where id = p_id and (last_used_at is null or last_used_at < p_at)
$$;

revoke all on function looptake_oauth_touch_grant(uuid, timestamptz) from public;
grant execute on function looptake_oauth_touch_grant(uuid, timestamptz) to looptake_app;


-- ── the completeness check, with the OAuth tables on its lists ──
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
    -- 0037, OAuth code and token lookup 0096). The policy still binds `looptake_app`, and
    -- `looptake_assert_app_role()` rejects the owner.
    v_unforced constant text[] := array['job_queue', 'api_keys', 'attribution_links',
                                        'approval_batches', 'analytics_reports',
                                        'oauth_grants', 'oauth_codes', 'oauth_tokens'];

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
