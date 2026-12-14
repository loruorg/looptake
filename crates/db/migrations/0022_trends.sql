-- The trend library. No tenant column and no RLS: a trend is a platform-wide fact, refreshed once
-- for everybody. The 0024 audit allow-lists this table.

create table trends (
    id uuid primary key,

    platform text not null
        constraint trends_platform_valid check (platform in ('tiktok', 'instagram', 'youtube')),

    kind text not null
        constraint trends_kind_valid check (kind in ('sound', 'format', 'topic', 'hashtag')),

    title text not null,

    -- Whatever the platform counts: plays for a sound, posts for a hashtag.
    metric bigint not null default 0,

    -- Change since the previous observation, in basis points. Integer, so it renders identically everywhere.
    delta_bp integer,

    -- Provider payload; shape varies by provider and kind.
    metadata jsonb not null default '{}',

    observed_at timestamptz not null,

    -- Observation day in UTC, as its own column: `observed_at::date` depends on the session time zone,
    -- so Postgres refuses it in an index.
    observed_on date not null,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

-- One observation per thing per day, so the refresh job can upsert over its own rows.
create unique index trends_daily_key on trends (platform, kind, lower(title), observed_on);

-- `GET /trends?platform=&kind=`, newest first.
create index trends_listing_idx on trends (platform, kind, observed_on desc, metric desc);

select looptake_attach_updated_at('trends');
