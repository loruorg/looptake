-- Team membership and role.

create table team_members (
    id uuid primary key,

    team_id uuid not null references teams (id) on delete cascade,
    user_id uuid not null references users (id) on delete cascade,

    role text not null default 'member'
        constraint team_members_role_valid check (role in ('owner', 'admin', 'member')),

    -- A row exists from the moment the invite is sent, so a pending invite counts against the seat limit.
    invited_by uuid references users (id) on delete set null,
    invited_at timestamptz,
    accepted_at timestamptz,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    constraint team_members_unique unique (team_id, user_id)
);

create index team_members_user_idx on team_members (user_id);

-- The last owner cannot be demoted or removed. The repository enforces this (a row constraint cannot
-- count owners); this index keeps the count cheap.
create index team_members_owners_idx on team_members (team_id) where role = 'owner';

select looptake_attach_updated_at('team_members');
select looptake_enable_tenant_rls('team_members');
