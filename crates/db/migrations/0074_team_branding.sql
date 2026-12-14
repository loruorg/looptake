-- White label: how a team's public pages and mail present it.
create table team_branding (
    team_id uuid primary key references teams (id) on delete cascade,

    enabled boolean not null default false,

    display_name text,
    logo_url text,
    accent_color text,
    support_email text,
    -- Stored for later; nothing routes on it yet.
    custom_subdomain text,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

select looptake_attach_updated_at('team_branding');
select looptake_enable_tenant_rls('team_branding');

grant select, insert, update, delete on team_branding to looptake_app;
