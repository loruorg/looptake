-- Users: the identity plane. No RLS: a user is not partitioned by team, and every operation here
-- (sign-up, log-in, password reset) runs before a tenant is known. Lookups are only by primary key,
-- by an email the caller supplied, or by a hash of a secret the caller holds.

create table users (
    id uuid primary key,

    -- Stored as typed, matched case-insensitively.
    email text not null,

    -- Argon2id PHC string; the cost parameters travel inside it.
    password_hash text not null,

    display_name text,
    avatar_url text,

    -- TOTP secret, encrypted with the application key.
    totp_secret_encrypted bytea,
    totp_confirmed_at timestamptz,

    -- Recovery codes are hashed; the count avoids decrypting anything.
    recovery_codes_remaining integer not null default 0
        constraint users_recovery_codes_non_negative check (recovery_codes_remaining >= 0),

    email_verified_at timestamptz,
    last_login_at timestamptz,

    -- Team to land in after log-in. A preference only: `set null` on delete, so losing a team never
    -- deletes the person or blocks log-in.
    last_team_id uuid references teams (id) on delete set null,

    deleted_at timestamptz,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

create unique index users_email_key on users (lower(email));
create index users_last_team_idx on users (last_team_id) where last_team_id is not null;

select looptake_attach_updated_at('users');
