-- Posts and their per-platform targets.

create table posts (
    id uuid primary key,

    team_id uuid not null,
    workspace_id uuid not null,

    content_id uuid references content (id) on delete set null,

    status text not null default 'draft'
        constraint posts_status_valid check (status in ('draft', 'scheduled', 'publishing', 'posted', 'partial', 'failed', 'cancelled')),

    -- Copied from the content row so `GET /posts` needs no join. Written in the same transaction as
    -- any change to `content.render_status`.
    render_status text not null default 'pending'
        constraint posts_render_status_valid check (render_status in ('pending', 'rendering', 'ready', 'failed')),

    schedule_kind text not null default 'asap'
        constraint posts_schedule_kind_valid check (schedule_kind in ('asap', 'scheduled')),

    -- The instant in UTC, plus the zone, so "9am" keeps its meaning across DST and the calendar can
    -- render in the customer's zone.
    scheduled_time timestamptz,
    timezone text not null default 'UTC',

    -- A scheduled post must have a time.
    constraint posts_scheduled_needs_time check (schedule_kind <> 'scheduled' or scheduled_time is not null),

    caption text not null default '',
    hashtags text[] not null default '{}',

    owner_type text not null default 'brand'
        constraint posts_owner_type_valid check (owner_type in ('brand', 'influencer')),
    influencer_id uuid references influencers (id) on delete set null,

    automation_id uuid,

    -- The `Idempotency-Key` used at creation, for the audit trail. Replay lives in `idempotency_keys`.
    idempotency_key text,

    published_at timestamptz,
    last_error text,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    constraint posts_workspace_fk foreign key (team_id, workspace_id)
        references workspaces (team_id, id) on delete cascade
);

-- `GET /posts` and `GET /calendar` share this shape.
create index posts_workspace_scheduled_idx on posts (workspace_id, scheduled_time desc nulls last);
create index posts_workspace_status_idx on posts (workspace_id, status, created_at desc);
create index posts_automation_idx on posts (automation_id, scheduled_time) where automation_id is not null;

-- The publisher's due-work query. Partial: it runs every few seconds.
create index posts_due_idx on posts (scheduled_time) where status = 'scheduled';

select looptake_attach_updated_at('posts');
select looptake_enable_tenant_rls('posts');


create table post_targets (
    id uuid primary key,

    team_id uuid not null,

    post_id uuid not null references posts (id) on delete cascade,

    -- `restrict`: the account row records who published. Accounts are disconnected by status, never deleted.
    account_id uuid not null references social_accounts (id) on delete restrict,

    platform text not null
        constraint post_targets_platform_valid check (platform in ('tiktok', 'instagram', 'youtube')),

    -- Per-target status. The post is `partial` when targets disagree.
    status text not null default 'draft'
        constraint post_targets_status_valid check (status in ('draft', 'scheduled', 'publishing', 'posted', 'failed', 'cancelled')),

    platform_post_id text,
    post_url text,
    last_error text,

    -- TikTok only: send to the account's inbox instead of publishing.
    send_to_inbox boolean not null default false,

    -- Analytics snapshot. `bigint` counters: view counts can overflow `integer`.
    views bigint not null default 0,
    likes bigint not null default 0,
    comments bigint not null default 0,
    shares bigint not null default 0,
    saves bigint not null default 0,
    analytics_fetched_at timestamptz,

    published_at timestamptz,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    -- One row per (post, account): the last guard against publishing twice.
    constraint post_targets_unique unique (post_id, account_id)
);

create index post_targets_account_idx on post_targets (account_id, published_at desc nulls last);

-- The analytics refresh sweep: published targets, oldest snapshot first.
create index post_targets_refresh_idx on post_targets (analytics_fetched_at nulls first)
    where status = 'posted';

select looptake_attach_updated_at('post_targets');
select looptake_enable_tenant_rls('post_targets');
