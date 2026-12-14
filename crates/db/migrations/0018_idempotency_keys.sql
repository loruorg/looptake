-- `Idempotency-Key` storage: same key + same body replays the stored response; same key + different
-- body is 409. Holds the response for replay and the body fingerprint for the 409.

create table idempotency_keys (
    id uuid primary key,

    team_id uuid not null references teams (id) on delete cascade,

    -- The client's key, verbatim. Unique per team, not globally.
    key text not null,

    -- Endpoint the key was used on, e.g. `POST /v1/posts`, so reuse on another endpoint is visible.
    endpoint text not null,

    -- `looptake_core::idempotency::fingerprint`: SHA-256 over canonical JSON, 64 lowercase hex.
    -- Canonical because `serde_json` keeps insertion order here, and key order must not matter.
    fingerprint text not null
        constraint idempotency_keys_fingerprint_length check (char_length(fingerprint) = 64),

    -- Null while the first request runs, so a concurrent duplicate gets 409 instead of a second charge.
    status_code integer,
    response_body jsonb,

    locked_at timestamptz not null default now(),
    completed_at timestamptz,

    -- After this the key may be reused; a later retry is a new request.
    expires_at timestamptz not null,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    constraint idempotency_keys_unique unique (team_id, key)
);

-- The expiry sweep.
create index idempotency_keys_expiry_idx on idempotency_keys (expires_at);

select looptake_attach_updated_at('idempotency_keys');
select looptake_enable_tenant_rls('idempotency_keys');
