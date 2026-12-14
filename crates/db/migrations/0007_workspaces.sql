-- Workspaces: a workspace is a brand; all content is workspace-scoped.

create table workspaces (
    id uuid primary key,

    team_id uuid not null references teams (id) on delete cascade,

    name text not null,
    slug text not null,

    -- Source URL for the brand context; filled in by `POST /brand/analyze`.
    website_url text,
    logo_url text,

    -- IANA zone, the default for posts that do not name one. Text, because the tz database changes.
    timezone text not null default 'UTC',

    -- Exactly one per team (partial unique index below); used when a request omits `workspaceId`.
    is_default boolean not null default false,

    archived_at timestamptz,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    -- Target for the composite `(team_id, workspace_id)` foreign key on every content table, so a row
    -- cannot pair one team with another team's workspace. RLS checks the column, not the relationship.
    constraint workspaces_team_id_key unique (team_id, id)
);

create unique index workspaces_slug_key on workspaces (team_id, lower(slug));

-- Most endpoints may omit `workspaceId`, so finding the default is on the hot path.
create unique index workspaces_one_default_per_team on workspaces (team_id) where is_default;

create index workspaces_team_idx on workspaces (team_id) where archived_at is null;

select looptake_attach_updated_at('workspaces');
select looptake_enable_tenant_rls('workspaces');
