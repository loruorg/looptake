-- AI influencers and the videos they appear in.

create table influencers (
    id uuid primary key,

    team_id uuid not null,
    workspace_id uuid not null,

    name text not null,
    image_url text not null,
    description text,
    niche text,
    gender text,

    -- Bounded because the video provider refuses ages outside this range.
    age integer
        constraint influencers_age_range check (age is null or (age >= 13 and age <= 99)),

    ethnicity text,
    tags text[] not null default '{}',

    -- Provider-side TTS voice id. Opaque: the provider is `crates/providers`' concern.
    voice_id text,

    status text not null default 'queued'
        constraint influencers_status_valid check (status in ('queued', 'processing', 'ready', 'failed')),

    -- Credits charged for creation, so a refund is checked against the original charge.
    credits_spent bigint not null default 0
        constraint influencers_credits_non_negative check (credits_spent >= 0),

    preview_video_url text,
    last_error text,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    constraint influencers_workspace_fk foreign key (team_id, workspace_id)
        references workspaces (team_id, id) on delete cascade
);

create index influencers_workspace_idx on influencers (workspace_id, created_at desc);
create index influencers_niche_idx on influencers (workspace_id, niche) where niche is not null;

-- Serves the name prefix search. Row counts per workspace are small, so no `pg_trgm`.
create index influencers_name_idx on influencers (workspace_id, lower(name));

select looptake_attach_updated_at('influencers');
select looptake_enable_tenant_rls('influencers');


create table influencer_videos (
    id uuid primary key,

    team_id uuid not null,
    workspace_id uuid not null,
    influencer_id uuid not null references influencers (id) on delete cascade,

    script text not null,

    -- BCP-47-ish tag. Not an enum: the provider's list grows.
    language text not null default 'en',

    -- Delivered seconds of video. Billing is per second of delivered, not requested, duration.
    duration_s integer not null default 0
        constraint influencer_videos_duration_non_negative check (duration_s >= 0),

    mode text,

    status text not null default 'queued'
        constraint influencer_videos_status_valid check (status in ('queued', 'processing', 'ready', 'failed')),

    video_url text,
    thumbnail_url text,

    credits_spent bigint not null default 0
        constraint influencer_videos_credits_non_negative check (credits_spent >= 0),

    -- Set when the automatic refund runs. A timestamp, so a second refund shows as a conflict.
    refunded_at timestamptz,

    last_error text,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    constraint influencer_videos_workspace_fk foreign key (team_id, workspace_id)
        references workspaces (team_id, id) on delete cascade
);

create index influencer_videos_influencer_idx on influencer_videos (influencer_id, created_at desc);
create index influencer_videos_pending_idx on influencer_videos (status) where status in ('queued', 'processing');

select looptake_attach_updated_at('influencer_videos');
select looptake_enable_tenant_rls('influencer_videos');
