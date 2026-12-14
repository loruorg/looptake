-- Outbound webhooks and their delivery attempts: `post.published`, `post.failed`, `content.ready`,
-- `credits.low`.

create table webhooks (
    id uuid primary key,

    team_id uuid not null references teams (id) on delete cascade,

    -- Null: team-wide (all workspaces). Set: one workspace only.
    workspace_id uuid,

    url text not null
        constraint webhooks_url_is_https check (url like 'https://%'),

    -- HMAC signing key, encrypted at rest. Shown once, at creation.
    secret_encrypted bytea not null,

    -- Event names to deliver. Empty means every event.
    events text[] not null default '{}',

    description text,
    active boolean not null default true,

    -- Consecutive failures, reset on success. Used to disable a dead endpoint.
    failure_count integer not null default 0
        constraint webhooks_failure_count_non_negative check (failure_count >= 0),
    disabled_at timestamptz,
    last_delivery_at timestamptz,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

-- One subscription per URL per team.
create unique index webhooks_team_url_key on webhooks (team_id, url);
create index webhooks_active_idx on webhooks (team_id) where active and disabled_at is null;

select looptake_attach_updated_at('webhooks');
select looptake_enable_tenant_rls('webhooks');


create table webhook_deliveries (
    id uuid primary key,

    team_id uuid not null,
    webhook_id uuid not null references webhooks (id) on delete cascade,

    event text not null,

    -- The exact signed body, so a redelivery still verifies.
    payload jsonb not null,

    status text not null default 'pending'
        constraint webhook_deliveries_status_valid check (status in ('pending', 'delivered', 'failed')),

    attempts integer not null default 0
        constraint webhook_deliveries_attempts_non_negative check (attempts >= 0),

    response_status integer,
    -- Truncated by the caller before storage.
    response_body text,
    last_error text,

    next_attempt_at timestamptz,
    delivered_at timestamptz,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

create index webhook_deliveries_webhook_idx on webhook_deliveries (webhook_id, created_at desc);
create index webhook_deliveries_retry_idx on webhook_deliveries (next_attempt_at)
    where status = 'pending';

select looptake_attach_updated_at('webhook_deliveries');
select looptake_enable_tenant_rls('webhook_deliveries');
