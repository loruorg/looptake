-- Browser sessions: opaque random tokens, hashed at rest, in an HttpOnly cookie.
-- No RLS: like `users`, the session lookup is what establishes the tenant.

create table sessions (
    id uuid primary key,

    user_id uuid not null references users (id) on delete cascade,

    -- SHA-256 of the token; the token itself is never stored.
    token_hash bytea not null
        constraint sessions_token_hash_length check (octet_length(token_hash) = 32),

    -- Team this session acts as. Switching teams rewrites it, so other tabs stay logged in.
    team_id uuid references teams (id) on delete set null,

    -- For the active-sessions screen only. Not used for authorisation.
    user_agent text,
    ip_address text,

    -- Absolute expiry. `revoked_at` records an explicit sign-out separately.
    expires_at timestamptz not null,
    revoked_at timestamptz,

    -- Sliding-window refresh writes this; the trigger owns `updated_at`.
    last_seen_at timestamptz not null default now(),

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

create unique index sessions_token_hash_key on sessions (token_hash);
create index sessions_user_idx on sessions (user_id);

-- Partial: the expiry sweep only reads live sessions.
create index sessions_expiry_idx on sessions (expires_at) where revoked_at is null;

select looptake_attach_updated_at('sessions');
