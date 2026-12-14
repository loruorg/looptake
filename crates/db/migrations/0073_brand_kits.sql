-- One brand kit per workspace, applied to every render in it.
create table brand_kits (
    workspace_id uuid primary key,

    team_id uuid not null references teams (id) on delete cascade,

    logo_asset_id uuid references assets (id) on delete set null,

    primary_color text,
    secondary_color text,
    text_color text,

    font text not null default 'display'
        constraint brand_kits_font_valid check (font in ('display', 'body', 'mono')),

    caption_preset text not null default 'karaoke'
        constraint brand_kits_caption_preset_valid check (caption_preset in ('karaoke', 'block')),
    caption_fill text,
    caption_stroke text,
    caption_highlight text,
    caption_position text not null default 'bottom'
        constraint brand_kits_caption_position_valid
            check (caption_position in ('top', 'middle', 'bottom')),

    voice_id text,

    outro_text text,
    outro_logo boolean not null default false,

    watermark boolean not null default false,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    constraint brand_kits_workspace_fk foreign key (team_id, workspace_id)
        references workspaces (team_id, id) on delete cascade
);

select looptake_attach_updated_at('brand_kits');
select looptake_enable_tenant_rls('brand_kits');

grant select, insert, update, delete on brand_kits to looptake_app;
