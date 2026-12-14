-- The audit log. Append-only and tenant-scoped.

create table audit_log (
    id uuid primary key,

    team_id uuid not null references teams (id) on delete cascade,
    workspace_id uuid,

    -- Who did it: a user, an API key, or the system.
    actor_type text not null
        constraint audit_log_actor_type_valid check (actor_type in ('user', 'api_key', 'system')),
    actor_id uuid,
    -- Label captured at the time (email, key public id), so it survives deletion of the referenced row.
    actor_label text,

    -- Dotted, e.g. `post.published`. Same vocabulary as webhooks.
    action text not null,

    target_type text,
    target_id uuid,

    metadata jsonb not null default '{}',

    ip_address text,
    user_agent text,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

create index audit_log_team_idx on audit_log (team_id, created_at desc, id desc);
create index audit_log_target_idx on audit_log (team_id, target_type, target_id) where target_id is not null;
create index audit_log_action_idx on audit_log (team_id, action, created_at desc);

select looptake_attach_updated_at('audit_log');
select looptake_enable_tenant_rls('audit_log');

-- Append-only is enforced by grants, not a trigger: 0025 grants the app role `insert, select` only.
comment on table audit_log is
    'Append-only. The application role holds insert and select only; see migration 0025.';
