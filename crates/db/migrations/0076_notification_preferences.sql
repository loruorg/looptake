-- Which notification emails a member gets from a team. No row means all on.
create table notification_preferences (
    team_id uuid not null references teams (id) on delete cascade,
    user_id uuid not null references users (id) on delete cascade,

    approval_requested boolean not null default true,
    comment_added boolean not null default true,
    post_failed boolean not null default true,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    primary key (team_id, user_id)
);

select looptake_attach_updated_at('notification_preferences');
select looptake_enable_tenant_rls('notification_preferences');

grant select, insert, update, delete on notification_preferences to looptake_app;
