-- Connected TikTok / Instagram / YouTube accounts.

create table social_accounts (
    id uuid primary key,

    team_id uuid not null,
    workspace_id uuid not null,

    platform text not null
        constraint social_accounts_platform_valid check (platform in ('tiktok', 'instagram', 'youtube')),

    -- The platform's own account id. Handles can be renamed; this is the identity.
    remote_account_id text not null,

    handle text not null,
    display_name text,
    avatar_url text,

    owner_type text not null default 'brand'
        constraint social_accounts_owner_type_valid check (owner_type in ('brand', 'influencer')),
    influencer_id uuid,

    -- OAuth tokens, encrypted with the application key.
    access_token_encrypted bytea,
    refresh_token_encrypted bytea,
    token_expires_at timestamptz,

    -- Scopes the platform actually granted. Publishing checks these, not the requested ones.
    scopes text[] not null default '{}',

    status text not null default 'connected'
        constraint social_accounts_status_valid check (status in ('connected', 'expired', 'revoked')),

    connected_at timestamptz not null default now(),
    last_error text,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    constraint social_accounts_workspace_fk foreign key (team_id, workspace_id)
        references workspaces (team_id, id) on delete cascade
);

-- One connected account per (workspace, platform, remote account). Partial, so a revoked row
-- (kept because `post_targets` reference it) does not block reconnecting.
create unique index social_accounts_one_connected
    on social_accounts (workspace_id, platform, remote_account_id)
    where status = 'connected';

create index social_accounts_workspace_idx on social_accounts (workspace_id, platform);
create index social_accounts_influencer_idx on social_accounts (influencer_id) where influencer_id is not null;

-- For the token refresh sweep. Partial: revoked rows are never read.
create index social_accounts_expiring_idx on social_accounts (token_expires_at)
    where status = 'connected' and token_expires_at is not null;

select looptake_attach_updated_at('social_accounts');
select looptake_enable_tenant_rls('social_accounts');
