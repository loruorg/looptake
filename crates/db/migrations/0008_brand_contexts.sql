-- Brand context, one per workspace. Mirrors `looptake_core::BrandContext`.

create table brand_contexts (
    id uuid primary key,

    team_id uuid not null,
    workspace_id uuid not null,

    identity text not null,
    audience text not null,
    tone text not null default '',

    -- Ordered, most compelling first.
    value_props text[] not null default '{}',
    keywords text[] not null default '{}',
    competitors text[] not null default '{}',

    -- `[{title, premise, proof, audiencePain}]`, the camelCase wire form of
    -- `looptake_core::ContentAngle`. Always read as a whole.
    content_angles jsonb not null default '[]'
        constraint brand_contexts_angles_is_array check (jsonb_typeof(content_angles) = 'array'),

    -- Separate columns so the deck builder reads each one by name.
    palette_bg text not null default '#0a0a0c',
    palette_fg text not null default '#f4f4f6',
    palette_accent text not null default '#5b5bff',

    logo_url text,
    source_url text not null,

    -- When the crawl ran. `BrandContext::needs_refresh` compares it with the clock.
    refreshed_at timestamptz not null,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    -- One per workspace, and the workspace must belong to the team on this row.
    constraint brand_contexts_workspace_key unique (workspace_id),
    constraint brand_contexts_workspace_fk foreign key (team_id, workspace_id)
        references workspaces (team_id, id) on delete cascade
);

-- For the daily stale-context sweep.
create index brand_contexts_refreshed_idx on brand_contexts (refreshed_at);

select looptake_attach_updated_at('brand_contexts');
select looptake_enable_tenant_rls('brand_contexts');
