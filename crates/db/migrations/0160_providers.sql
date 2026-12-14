-- AI providers: connections, model routes, models an admin added, and the default model of
-- each role. The shapes are `looptake_core::providers`; the router in `looptake_providers` reads
-- them all.
--
-- Two owners. An instance connection (`team_id` null) is set up by a platform admin and serves
-- every team; it is written in a platform scope. A team connection is a team's own key (Cloud
-- teams bring their own); it is written in that team's scope and serves only that team. Every
-- process reads the whole set in a platform scope, and a trigger tells the others to reload.

create table provider_connections (
    id uuid primary key,
    team_id uuid references teams (id) on delete cascade,
    kind text not null
        constraint provider_connections_kind_valid check (kind in (
            'openrouter', 'fal', 'replicate', 'comfyui', 'elevenlabs', 'modelark', 'gemini',
            'anthropic', 'openai_compatible', 'looptake_cloud'
        )),
    label text not null
        constraint provider_connections_label_valid check (length(btrim(label)) between 1 and 80),
    -- Null: the kind's default. A team connection never names one: it would point the instance's
    -- network at any address.
    base_url text
        constraint provider_connections_base_url_valid check (base_url ~ '^https?://[^\s]{1,500}$'),
    -- `Sealer::seal_for` with the connection id bound, purpose `provider-secret`.
    secret_sealed bytea,
    key_hint text
        constraint provider_connections_key_hint_valid check (length(key_hint) <= 8),
    settings jsonb not null default '{}'
        constraint provider_connections_settings_object check (jsonb_typeof(settings) = 'object'),
    enabled boolean not null default true,
    position integer not null default 0,
    source text not null default 'settings'
        constraint provider_connections_source_valid check (source in ('settings', 'environment')),
    checked_at timestamptz,
    check_error text
        constraint provider_connections_check_error_valid check (length(check_error) <= 500),
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    constraint provider_connections_team_url check (team_id is null or base_url is null),
    constraint provider_connections_environment_instance check (source = 'settings' or team_id is null)
);

create unique index provider_connections_label_key
    on provider_connections (coalesce(team_id, '00000000-0000-0000-0000-000000000000'::uuid), lower(label));
create index provider_connections_team_idx on provider_connections (team_id) where team_id is not null;

select looptake_attach_updated_at('provider_connections');


create table model_routes (
    connection_id uuid not null references provider_connections (id) on delete cascade,
    model_id text not null
        constraint model_routes_model_valid check (length(model_id) between 1 and 200),
    priority integer not null,
    upstream text
        constraint model_routes_upstream_valid check (length(upstream) between 1 and 300),
    enabled boolean not null default true,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    primary key (connection_id, model_id)
);

select looptake_attach_updated_at('model_routes');


create table custom_models (
    id text primary key
        constraint custom_models_id_valid check (id ~ '^custom/[a-z0-9][a-z0-9._-]{0,79}$'),
    connection_id uuid not null references provider_connections (id) on delete cascade,
    -- A `CatalogModel`.
    model jsonb not null
        constraint custom_models_model_object check (jsonb_typeof(model) = 'object'),
    upstream text not null
        constraint custom_models_upstream_valid check (length(upstream) between 1 and 300),
    -- A ComfyUI workflow template, for a ComfyUI connection.
    template jsonb
        constraint custom_models_template_object check (jsonb_typeof(template) = 'object'),
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

create index custom_models_connection_idx on custom_models (connection_id);

select looptake_attach_updated_at('custom_models');


create table model_defaults (
    role text primary key
        constraint model_defaults_role_valid check (role in (
            'chat_quality', 'chat', 'chat_fast', 'image', 'video', 'broll', 'avatar',
            'motion_clone', 'speech', 'transcription', 'music'
        )),
    model_id text not null
        constraint model_defaults_model_valid check (length(model_id) between 1 and 200),
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

select looptake_attach_updated_at('model_defaults');


-- Whether the session may write rows of `p_team`: its own team, or the instance's rows in a
-- platform scope.
create or replace function looptake_provider_owner(p_team uuid) returns boolean
    language sql
    stable
as $$
    select case
        when p_team is null then looptake_platform_scope()
        else looptake_current_team_id() is not null and p_team = looptake_current_team_id()
    end
$$;

revoke all on function looptake_provider_owner(uuid) from public;
grant execute on function looptake_provider_owner(uuid) to looptake_app;


alter table provider_connections enable row level security;
alter table provider_connections force row level security;
create policy provider_connections_read on provider_connections
    for select
    using (looptake_platform_scope() or looptake_provider_owner(team_id));
create policy provider_connections_insert on provider_connections
    for insert
    with check (looptake_provider_owner(team_id));
create policy provider_connections_update on provider_connections
    for update
    using (looptake_provider_owner(team_id))
    with check (looptake_provider_owner(team_id));
create policy provider_connections_delete on provider_connections
    for delete
    using (looptake_provider_owner(team_id));

-- Routes and added models follow their connection.
do $$
declare
    v_table text;
begin
    foreach v_table in array array['model_routes', 'custom_models'] loop
        execute format('alter table %I enable row level security', v_table);
        execute format('alter table %I force row level security', v_table);
        execute format(
            'create policy %I on %I for select using (looptake_platform_scope() or exists (
                 select 1 from provider_connections c
                  where c.id = %I.connection_id and looptake_provider_owner(c.team_id)))',
            v_table || '_read', v_table, v_table
        );
        execute format(
            'create policy %I on %I for all
                 using (exists (select 1 from provider_connections c
                                 where c.id = %I.connection_id and looptake_provider_owner(c.team_id)))
                 with check (exists (select 1 from provider_connections c
                                      where c.id = %I.connection_id and looptake_provider_owner(c.team_id)))',
            v_table || '_write', v_table, v_table, v_table
        );
    end loop;
end
$$;

alter table model_defaults enable row level security;
alter table model_defaults force row level security;
create policy model_defaults_platform on model_defaults
    for all
    using (looptake_platform_scope())
    with check (looptake_platform_scope());

grant select, insert, update, delete on provider_connections, model_routes, custom_models,
    model_defaults to looptake_app;


-- Every process holds a router built from these tables. A change tells them all to rebuild.
create or replace function looptake_notify_provider_config() returns trigger
    language plpgsql
as $$
begin
    perform pg_notify('provider_config', '');
    return null;
end
$$;

-- Runs as a trigger only; no role calls it.
revoke all on function looptake_notify_provider_config() from public;

do $$
declare
    v_table text;
begin
    foreach v_table in array array['provider_connections', 'model_routes', 'custom_models',
                                   'model_defaults'] loop
        execute format(
            'create trigger %I after insert or update or delete on %I
                 for each statement execute function looptake_notify_provider_config()',
            v_table || '_notify', v_table
        );
    end loop;
end
$$;

select looptake_assert_rls_complete();
select looptake_assert_functions_locked_down();
