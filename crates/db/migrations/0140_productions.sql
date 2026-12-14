-- Productions: one multi-scene video from an idea to a posted render, and the series whose bible
-- its episodes share. `doc` is `looptake_core::production::Production` as JSON: brief, settings,
-- stages, cast, script, storyboard, sound, timeline, output, review and takes. The columns beside
-- it are what a list filters and sorts by, and they win over the same fields in `doc`.
--
-- Every save names the revision it read and bumps it, so the worker and a person editing the same
-- production cannot overwrite each other: the second save finds no row and is refused.

create table series (
    id uuid primary key,

    team_id uuid not null references teams (id) on delete cascade,
    workspace_id uuid not null,

    title text not null
        constraint series_title_bounded check (length(btrim(title)) between 1 and 120),
    -- `looptake_core::production::series::Bible`.
    bible jsonb not null
        constraint series_bible_object check (jsonb_typeof(bible) = 'object'),

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    constraint series_workspace_fk foreign key (team_id, workspace_id)
        references workspaces (team_id, id) on delete cascade
);

create index series_workspace_idx on series (workspace_id, updated_at desc, id desc);

create table productions (
    id uuid primary key,

    team_id uuid not null references teams (id) on delete cascade,
    workspace_id uuid not null,
    -- The series it is an episode of. Not a foreign key: the API checks it on write, and a
    -- deleted series leaves its episodes' record.
    series_id uuid,
    episode integer
        constraint productions_episode_positive check (episode is null or episode >= 1),

    title text not null
        constraint productions_title_bounded check (length(btrim(title)) between 1 and 120),
    template text not null
        constraint productions_template_bounded check (length(template) between 1 and 60),
    status text not null default 'idle'
        constraint productions_status_valid
            check (status in ('idle', 'running', 'approval', 'failed', 'done', 'published')),
    revision bigint not null default 0,
    doc jsonb not null
        constraint productions_doc_object check (jsonb_typeof(doc) = 'object'),

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    constraint productions_workspace_fk foreign key (team_id, workspace_id)
        references workspaces (team_id, id) on delete cascade,
    constraint productions_episode_in_series check (episode is null or series_id is not null)
);

-- The Productions list: a workspace's newest first.
create index productions_workspace_idx on productions (workspace_id, updated_at desc, id desc);
-- A series' episodes.
create index productions_series_idx on productions (series_id, episode) where series_id is not null;

select looptake_attach_updated_at('series');
select looptake_enable_tenant_rls('series');
select looptake_attach_updated_at('productions');
select looptake_enable_tenant_rls('productions');

grant select, insert, update, delete on series to looptake_app;
grant select, insert, update, delete on productions to looptake_app;

select looptake_assert_rls_complete();
