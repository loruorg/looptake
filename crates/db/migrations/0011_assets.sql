-- Uploaded and imported media.

create table assets (
    id uuid primary key,

    team_id uuid not null,
    workspace_id uuid not null,

    kind text not null
        constraint assets_kind_valid check (kind in ('image', 'video', 'audio', 'font')),

    -- Free-text label the customer sorts by ("b-roll", "logos").
    category text,

    name text not null,
    url text not null,

    -- Object-storage key. The URL is presigned and expires; the key survives and the delete path needs it.
    storage_key text,

    bytes bigint
        constraint assets_bytes_non_negative check (bytes is null or bytes >= 0),
    width integer,
    height integer,
    duration_ms integer,

    -- Content hash for de-duplication in storage. Not unique: workspaces may hold the same file.
    checksum text,

    -- Whether automated formats may use this asset. Off by default.
    turbo_enabled boolean not null default false,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    constraint assets_workspace_fk foreign key (team_id, workspace_id)
        references workspaces (team_id, id) on delete cascade
);

-- Matches the filters of `GET /assets`.
create index assets_workspace_kind_idx on assets (workspace_id, kind, created_at desc);
create index assets_turbo_idx on assets (workspace_id, kind) where turbo_enabled;
create index assets_checksum_idx on assets (team_id, checksum) where checksum is not null;

select looptake_attach_updated_at('assets');
select looptake_enable_tenant_rls('assets');
