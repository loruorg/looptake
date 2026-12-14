-- Pending invitations. The token is stored as a digest; the plaintext names the team, so the
-- lookup runs inside the tenant scope and needs no crossing function.
create table team_invitations (
    id uuid primary key,

    team_id uuid not null references teams (id) on delete cascade,

    email text not null
        constraint team_invitations_email_present check (position('@' in email) > 1),

    role text not null
        constraint team_invitations_role_valid
            check (role in ('owner', 'admin', 'editor', 'client', 'reviewer', 'contributor')),

    -- Null means every workspace.
    workspace_ids uuid[],

    token_hash bytea not null,

    invited_by uuid references users (id) on delete set null,

    expires_at timestamptz not null,
    accepted_at timestamptz,
    revoked_at timestamptz,
    last_sent_at timestamptz not null default now(),

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    constraint team_invitations_token_unique unique (token_hash)
);

-- One open invitation per address per team.
create unique index team_invitations_open_email_idx
    on team_invitations (team_id, lower(email))
 where accepted_at is null and revoked_at is null;

select looptake_attach_updated_at('team_invitations');
select looptake_enable_tenant_rls('team_invitations');

grant select, insert, update, delete on team_invitations to looptake_app;
