-- Generated suggestions.

create table generations (
    id uuid primary key,

    team_id uuid not null,
    workspace_id uuid not null,

    -- The formats as `looptake_core::Format` writes them. A CHECK, not an enum type, so adding one is
    -- an ordinary `alter table`. A test in `looptake-db` compares this list with `Format::ALL`.
    format text not null
        constraint generations_format_valid check (format in ('walloftext', 'slideshow', 'greenscreen', 'talkinghead', 'ugc', 'characterswap', 'listicle', 'ranking', 'askmeanything', 'splitscreen', 'grid2x2', 'fadein', 'hookdemo', 'interview', 'productspokesperson', 'greenscreenmobile', 'clonevideo', 'statvideo')),

    -- On-screen text. Distinct from `post_caption`, the platform body.
    caption text not null default '',
    post_caption text not null default '',

    hashtags text[] not null default '{}',

    -- The generator's reasoning and source brand angle, shown in the review UI.
    why text,
    angle text,

    -- Render blueprint as `looptake_core::Deck` serialises it. Null for Studio formats until the
    -- provider returns media.
    deck jsonb,

    status text not null default 'pending'
        constraint generations_status_valid check (status in ('pending', 'accepted', 'scheduled', 'discarded')),

    automation_id uuid,
    influencer_id uuid references influencers (id) on delete set null,

    -- Remix parent. `set null` on delete keeps the child.
    remix_source_id uuid references generations (id) on delete set null,

    -- 0-100 hook score. Out-of-range values fail at the INSERT.
    score integer
        constraint generations_score_range check (score is null or (score >= 0 and score <= 100)),

    -- Set by `POST /generations/{id}/accept`, in the same statement as the move to `accepted`.
    content_id uuid,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    constraint generations_workspace_fk foreign key (team_id, workspace_id)
        references workspaces (team_id, id) on delete cascade
);

-- `GET /generations` filters by status and excludes automation-owned rows; the partial index matches.
create index generations_listing_idx on generations (workspace_id, status, created_at desc)
    where automation_id is null;

create index generations_automation_idx on generations (automation_id, created_at desc)
    where automation_id is not null;

select looptake_attach_updated_at('generations');
select looptake_enable_tenant_rls('generations');
