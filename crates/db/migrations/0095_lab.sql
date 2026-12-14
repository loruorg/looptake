-- The Lab: one prompt across up to six catalog models, priced at the provider's cost. A run is
-- what was asked; each item is one model's job, reserved at its quote and settled at the receipt.
-- Looks and references are the workspace's saved styles and reference sheets.

create table lab_runs (
    id uuid primary key,

    team_id uuid not null references teams (id) on delete cascade,
    workspace_id uuid not null,

    kind text not null
        constraint lab_runs_kind_valid check (kind in ('video', 'edit', 'avatar', 'upscale', 'image')),
    -- The final text: the Lab renders Director fields, the look and the camera moves into it.
    prompt text not null
        constraint lab_runs_prompt_bounded check (length(btrim(prompt)) between 1 and 8000),
    draft boolean not null default false,
    -- `run`, `finish` (a draft re-run at its final tier, or upscaled) or `sheet` (a reference sheet).
    purpose text not null default 'run'
        constraint lab_runs_purpose_valid check (purpose in ('run', 'finish', 'sheet')),
    -- The item a finish refines.
    source_item_id uuid,
    -- Everything else that was asked for, verbatim, so a finish repeats it: seconds, aspectRatio,
    -- audio, count, references, firstFrame, lastFrame, sourceVideoUrl.
    params jsonb not null default '{}'::jsonb
        constraint lab_runs_params_object check (jsonb_typeof(params) = 'object'),

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    constraint lab_runs_team_id_unique unique (team_id, id),
    constraint lab_runs_workspace_fk foreign key (team_id, workspace_id)
        references workspaces (team_id, id) on delete cascade
);

-- `GET /lab/runs`: newest first.
create index lab_runs_team_idx on lab_runs (team_id, created_at desc, id desc);

select looptake_attach_updated_at('lab_runs');
select looptake_enable_tenant_rls('lab_runs');

grant select, insert, update, delete on lab_runs to looptake_app;


create table lab_items (
    id uuid primary key,

    team_id uuid not null references teams (id) on delete cascade,
    run_id uuid not null,

    -- A catalog id. Not a foreign key: the catalog is compiled in, and a row outlives a model.
    model text not null
        constraint lab_items_model_bounded check (length(model) between 1 and 120),
    tier text not null
        constraint lab_items_tier_bounded check (length(tier) between 1 and 20),
    status text not null default 'queued'
        constraint lab_items_status_valid check (status in ('queued', 'running', 'succeeded', 'failed')),
    seed bigint
        constraint lab_items_seed_non_negative check (seed is null or seed >= 0),

    -- The catalog quote, and what was debited for it (the quote, or 1.5 times it for a model the
    -- provider bills by token).
    quote_credits bigint not null
        constraint lab_items_quote_non_negative check (quote_credits >= 0),
    reserved_credits bigint not null
        constraint lab_items_reserved_covers_quote check (reserved_credits >= quote_credits),
    -- The provider's receipt and what it was billed at: ceil(receipt / $0.001), at most the
    -- reservation. Null until the item settles.
    charged_credits bigint
        constraint lab_items_charged_within_reservation
            check (charged_credits is null or charged_credits between 0 and reserved_credits),
    provider_usd double precision
        constraint lab_items_provider_usd_non_negative check (provider_usd is null or provider_usd >= 0),

    -- Saved before the first poll, so a retried job polls instead of paying twice.
    provider_job_id text,
    -- `[{url, kind, width?, height?, seconds?}]`, every url in our own bucket.
    outputs jsonb not null default '[]'::jsonb
        constraint lab_items_outputs_array check (jsonb_typeof(outputs) = 'array'),
    error text,

    started_at timestamptz,
    finished_at timestamptz,
    refunded_at timestamptz,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    constraint lab_items_run_fk foreign key (team_id, run_id)
        references lab_runs (team_id, id) on delete cascade,
    constraint lab_items_terminal_is_finished
        check ((status in ('succeeded', 'failed')) = (finished_at is not null))
);

create index lab_items_run_idx on lab_items (run_id, created_at, id);
-- The parallel-job limit counts a team's items still in flight.
create index lab_items_active_idx on lab_items (team_id) where status in ('queued', 'running');

select looptake_attach_updated_at('lab_items');
select looptake_enable_tenant_rls('lab_items');

grant select, insert, update, delete on lab_items to looptake_app;


create table looks (
    id uuid primary key,

    team_id uuid not null references teams (id) on delete cascade,
    workspace_id uuid not null,

    name text not null
        constraint looks_name_bounded check (length(btrim(name)) between 1 and 80),
    summary text not null default ''
        constraint looks_summary_bounded check (length(summary) <= 280),
    -- Injected into every prompt the look is used with.
    prompt text not null
        constraint looks_prompt_bounded check (length(btrim(prompt)) between 1 and 2000),
    -- Hex colours, `["#1a1a2e", ...]`.
    palette jsonb not null default '[]'::jsonb
        constraint looks_palette_array check (jsonb_typeof(palette) = 'array'),

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    constraint looks_workspace_fk foreign key (team_id, workspace_id)
        references workspaces (team_id, id) on delete cascade
);

create index looks_workspace_idx on looks (workspace_id, created_at desc, id desc);

select looptake_attach_updated_at('looks');
select looptake_enable_tenant_rls('looks');

grant select, insert, update, delete on looks to looptake_app;


create table lab_references (
    id uuid primary key,

    team_id uuid not null references teams (id) on delete cascade,
    workspace_id uuid not null,

    kind text not null
        constraint lab_references_kind_valid check (kind in ('character', 'set', 'prop', 'voice')),
    -- How a prompt names it: `A`, `B`, `Mara`.
    label text not null
        constraint lab_references_label_bounded check (length(btrim(label)) between 1 and 40),
    description text not null default ''
        constraint lab_references_description_bounded check (length(description) <= 2000),
    image_url text,
    audio_url text,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    -- A voice is a recording; everything else is a picture.
    constraint lab_references_media_matches_kind check (
        (kind = 'voice' and audio_url is not null and image_url is null)
        or (kind <> 'voice' and image_url is not null and audio_url is null)
    ),
    constraint lab_references_workspace_fk foreign key (team_id, workspace_id)
        references workspaces (team_id, id) on delete cascade
);

create index lab_references_workspace_idx on lab_references (workspace_id, created_at desc, id desc);

select looptake_attach_updated_at('lab_references');
select looptake_enable_tenant_rls('lab_references');

grant select, insert, update, delete on lab_references to looptake_app;

select looptake_assert_rls_complete();
