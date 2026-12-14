-- Automations: a cadence, a set of accounts, and a batch of generated posts.

create table automations (
    id uuid primary key,

    team_id uuid not null,
    workspace_id uuid not null,

    name text not null,

    status text not null default 'draft'
        constraint automations_status_valid check (status in ('draft', 'generating', 'review', 'launched', 'cancelled', 'completed')),

    -- `{postsPerDay, days, startDate, times[], timezone}`, the wire form of `looptake_core::Cadence`.
    -- Stored whole; `Cadence::validate` owns its invariants.
    cadence jsonb not null default '{}',

    -- `{"tiktok": ["accountId"], ...}` as received, so `PATCH` round-trips it unchanged.
    selected_accounts jsonb not null default '{}',

    settings jsonb not null default '{}',

    owner_type text not null default 'brand'
        constraint automations_owner_type_valid check (owner_type in ('brand', 'influencer')),
    influencer_id uuid references influencers (id) on delete set null,

    tiktok_mode text,
    tiktok_options jsonb not null default '{}',

    -- How far the cadence has been expanded. `extend` adds days from here.
    scheduled_through date,

    launched_at timestamptz,
    completed_at timestamptz,
    cancelled_at timestamptz,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    constraint automations_workspace_fk foreign key (team_id, workspace_id)
        references workspaces (team_id, id) on delete cascade
);

-- One live automation per name per workspace, case-insensitive. Partial, so a name used by a
-- completed or cancelled automation can be reused.
create unique index automations_one_live_per_name
    on automations (workspace_id, lower(name))
    where status not in ('cancelled', 'completed');

create index automations_workspace_idx on automations (workspace_id, created_at desc);

-- The sweep that completes a launched automation after its last day.
create index automations_launched_idx on automations (scheduled_through) where status = 'launched';

select looptake_attach_updated_at('automations');
select looptake_enable_tenant_rls('automations');

-- Deferred foreign keys: these tables predate `automations`. `set null`, so deleting an automation
-- keeps its published posts.
alter table generations
    add constraint generations_automation_fk foreign key (automation_id)
        references automations (id) on delete set null;

alter table posts
    add constraint posts_automation_fk foreign key (automation_id)
        references automations (id) on delete set null;
