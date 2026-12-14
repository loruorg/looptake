-- API keys: shown once, stored as SHA-256. Format: `lt_live_` + 8-char public id + 32 bytes of
-- entropy, base64url.

create table api_keys (
    id uuid primary key,

    team_id uuid not null references teams (id) on delete cascade,

    name text not null,

    -- `lt_live_` or `lt_test_`, so a test key used in production gets `unauthorized`.
    key_prefix text not null
        constraint api_keys_prefix_valid check (key_prefix in ('lt_live_', 'lt_test_')),

    -- The 8 characters after the prefix, in clear, to identify a key in the dashboard and logs.
    public_id text not null
        constraint api_keys_public_id_length check (char_length(public_id) = 8),

    -- SHA-256 of the whole key string.
    key_hash bytea not null
        constraint api_keys_key_hash_length check (octet_length(key_hash) = 32),

    -- Wire strings from `looptake_core::Scope`, e.g. `posts:write`.
    scopes text[] not null default '{}',

    -- Optional narrowing to one workspace; such a key cannot reach another workspace.
    workspace_id uuid,

    last_used_at timestamptz,
    expires_at timestamptz,
    revoked_at timestamptz,

    created_by uuid references users (id) on delete set null,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

create unique index api_keys_public_id_key on api_keys (public_id);
create unique index api_keys_key_hash_key on api_keys (key_hash);
create index api_keys_team_idx on api_keys (team_id) where revoked_at is null;

select looptake_attach_updated_at('api_keys');

-- Not forced: the `security definer` authenticator below runs as the owner before any scope
-- exists, so a forced policy would make every key fail. The policy still binds `looptake_app`, and
-- `looptake_assert_app_role()` (0025) rejects connecting as the owner.
select looptake_enable_tenant_rls('api_keys', false);


-- Pre-tenancy key lookup: authentication decides the team, so it runs before the scope is set.
-- Takes a hash and returns at most one row from `api_keys` only (`teams` has forced RLS, so a join
-- would return nothing). `set search_path` is required on every `security definer` function.
create or replace function looptake_authenticate_api_key(p_key_hash bytea)
    returns table (
        id uuid,
        team_id uuid,
        name text,
        key_prefix text,
        public_id text,
        scopes text[],
        workspace_id uuid,
        expires_at timestamptz,
        revoked_at timestamptz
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
           k.revoked_at
    from api_keys k
    where k.key_hash = p_key_hash
$$;

comment on function looptake_authenticate_api_key(bytea) is
    'Pre-tenancy key lookup. The only sanctioned read of api_keys without looptake.team_id set.';


-- Records `last_used_at` separately, so authentication stays a pure read. The API calls it after
-- the request, outside its transaction, and ignores failures.
create or replace function looptake_touch_api_key(p_id uuid, p_at timestamptz) returns void
    language sql
    security definer
    set search_path = pg_catalog, public
as $$
    update api_keys set last_used_at = p_at where id = p_id and (last_used_at is null or last_used_at < p_at)
$$;
