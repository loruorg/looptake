-- Prompt-first videos: one row per POST /videos. The worker moves it through the stages and
-- writes the generations, content and outputs it produced.

create table creations (
    id uuid primary key,

    team_id uuid not null references teams (id) on delete cascade,
    workspace_id uuid not null,

    prompt text not null
        constraint creations_prompt_bounded check (length(btrim(prompt)) between 1 and 600),
    length_s integer not null
        constraint creations_length_valid check (length_s in (15, 30, 60)),
    -- What was asked for. Null means the agent picks.
    format text,
    language text not null default 'en',
    voice text,
    count integer not null
        constraint creations_count_valid check (count between 1 and 4),
    -- False when the team could not cover AI stills; the video is made without them.
    media_allowed boolean not null default true,

    status text not null default 'queued'
        constraint creations_status_valid check (status in ('queued', 'running', 'ready', 'failed')),
    stage text not null default 'hook'
        constraint creations_stage_valid check (stage in ('hook', 'script', 'visuals', 'voice',
                                                          'captions', 'music', 'render', 'done')),
    progress integer not null default 0
        constraint creations_progress_valid check (progress between 0 and 100),

    chosen_format text,
    viral_score integer
        constraint creations_viral_score_valid check (viral_score between 0 and 100),
    brief jsonb,
    hooks jsonb not null default '[]'::jsonb,
    outputs jsonb not null default '[]'::jsonb,

    credits_reserved integer not null default 0
        constraint creations_reserved_non_negative check (credits_reserved >= 0),
    credits_spent integer not null default 0
        constraint creations_spent_non_negative check (credits_spent >= 0),
    refunded_at timestamptz,
    error text,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    constraint creations_workspace_fk foreign key (team_id, workspace_id)
        references workspaces (team_id, id) on delete cascade
);

create index creations_workspace_idx on creations (workspace_id, created_at desc);

select looptake_attach_updated_at('creations');
select looptake_enable_tenant_rls('creations');

grant select, insert, update, delete on creations to looptake_app;

select looptake_assert_rls_complete();
