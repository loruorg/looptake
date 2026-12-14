-- Renderable content and the Studio jobs that produce it.

create table content (
    id uuid primary key,

    team_id uuid not null,
    workspace_id uuid not null,

    generation_id uuid references generations (id) on delete set null,

    format text not null
        constraint content_format_valid check (format in ('walloftext', 'slideshow', 'greenscreen', 'talkinghead', 'ugc', 'characterswap', 'listicle', 'ranking', 'askmeanything', 'splitscreen', 'grid2x2', 'fadein', 'hookdemo', 'interview', 'productspokesperson', 'greenscreenmobile', 'clonevideo', 'statvideo')),

    deck jsonb,

    render_status text not null default 'pending'
        constraint content_render_status_valid check (render_status in ('pending', 'rendering', 'ready', 'failed')),

    -- `[{kind, url, width, height, durationMs}]`. A slideshow is n images in one row.
    media jsonb not null default '[]'
        constraint content_media_is_array check (jsonb_typeof(media) = 'array'),

    output_url text,
    thumbnail_url text,
    storage_key text,
    duration_ms integer,

    -- `Deck::content_hash()`: SHA-256 over the canonical JSON, the render cache key. Not unique (two
    -- workspaces may render identical decks), but indexed so an existing render can be reused.
    -- Deck renders are free; `0041` enforces that on this column.
    content_hash text,

    credits_spent bigint not null default 0
        constraint content_credits_non_negative check (credits_spent >= 0),

    refunded_at timestamptz,
    rendered_at timestamptz,
    last_error text,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    constraint content_workspace_fk foreign key (team_id, workspace_id)
        references workspaces (team_id, id) on delete cascade
);

create index content_workspace_idx on content (workspace_id, created_at desc);
create index content_hash_idx on content (team_id, content_hash) where content_hash is not null;

-- The worker's "what needs rendering" query. Partial: `ready` rows are the majority.
create index content_pending_idx on content (render_status, created_at)
    where render_status in ('pending', 'rendering');

select looptake_attach_updated_at('content');
select looptake_enable_tenant_rls('content');

-- Completes the cycle with 0012: a generation's content must exist. Declared here because
-- `content` did not exist yet.
alter table generations
    add constraint generations_content_fk foreign key (content_id)
        references content (id) on delete set null;


-- One row per Content Studio request (all 202 + poll). Separate from `content` because each
-- endpoint has a differently shaped payload that must survive a retry.
create table studio_renders (
    id uuid primary key,

    team_id uuid not null,
    workspace_id uuid not null,

    content_id uuid references content (id) on delete cascade,

    -- Studio endpoint in wire form (`character-swap`, `hook-demo`, ...), so adding one needs no migration.
    kind text not null,

    -- Validated request body, camelCase as received. Replayed verbatim on retry.
    request jsonb not null default '{}',

    status text not null default 'pending'
        constraint studio_renders_status_valid check (status in ('pending', 'rendering', 'ready', 'failed')),

    -- Provider and its job id, to chase a stuck job. Null until the provider accepts the call.
    provider text,
    provider_job_id text,

    credits_spent bigint not null default 0
        constraint studio_renders_credits_non_negative check (credits_spent >= 0),
    refunded_at timestamptz,

    influencer_id uuid references influencers (id) on delete set null,
    name text,
    last_error text,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    constraint studio_renders_workspace_fk foreign key (team_id, workspace_id)
        references workspaces (team_id, id) on delete cascade
);

create index studio_renders_workspace_idx on studio_renders (workspace_id, created_at desc);
create index studio_renders_pending_idx on studio_renders (status, created_at)
    where status in ('pending', 'rendering');
create unique index studio_renders_provider_job_key on studio_renders (provider, provider_job_id)
    where provider_job_id is not null;

select looptake_attach_updated_at('studio_renders');
select looptake_enable_tenant_rls('studio_renders');
