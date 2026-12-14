-- Lab plans: a chain of up to eight steps, where a step takes the outputs of earlier ones. The API
-- checks and prices a plan when the customer presses Run; the worker's `lab.chain` job starts each
-- step once its inputs are ready, stops the chain at the first failure and makes the post step's
-- post. `steps` is `looptake_core::chain::Step` as JSON: each step's run or post template, its
-- state, its run, item and post ids, and its result.

create table lab_chains (
    id uuid primary key,

    team_id uuid not null references teams (id) on delete cascade,
    workspace_id uuid not null,

    title text not null
        constraint lab_chains_title_bounded check (length(btrim(title)) between 1 and 120),
    status text not null default 'running'
        constraint lab_chains_status_valid check (status in ('running', 'succeeded', 'failed')),
    -- What the plan cites: `[{kind, id, label}]`, trends and the team's own posts.
    sources jsonb not null default '[]'::jsonb
        constraint lab_chains_sources_array check (jsonb_typeof(sources) = 'array'),
    steps jsonb not null
        constraint lab_chains_steps_bounded
            check (jsonb_typeof(steps) = 'array' and jsonb_array_length(steps) between 1 and 8),
    -- The number of the first failed step (the first step is 1), and why.
    failed_step integer
        constraint lab_chains_failed_step_bounded check (failed_step is null or failed_step between 1 and 8),
    error text,
    -- The post the post step made. Not a foreign key: a deleted post leaves the plan's record.
    post_id uuid,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    finished_at timestamptz,

    constraint lab_chains_failed_names_a_step check ((status = 'failed') = (failed_step is not null)),
    constraint lab_chains_finished_when_settled check ((status = 'running') = (finished_at is null)),
    constraint lab_chains_workspace_fk foreign key (team_id, workspace_id)
        references workspaces (team_id, id) on delete cascade
);

-- The Brief reads a workspace's latest plans, newest first.
create index lab_chains_workspace_idx on lab_chains (workspace_id, created_at desc, id desc);

select looptake_attach_updated_at('lab_chains');
select looptake_enable_tenant_rls('lab_chains');

grant select, insert, update, delete on lab_chains to looptake_app;

select looptake_assert_rls_complete();
