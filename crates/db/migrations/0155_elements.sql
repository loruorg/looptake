-- Elements: a workspace's characters, locations, props, products, outfits, voices and styles, each
-- called in a prompt by its handle (`@mina`). The content lives in numbered versions that are never
-- edited: an edit inserts the next version and moves `current_version`, so a production that pinned
-- version 2 still renders version 2. Today's Lab references move here and their table is dropped.

create table elements (
    id uuid primary key,

    team_id uuid not null references teams (id) on delete cascade,
    workspace_id uuid not null,

    kind text not null
        constraint elements_kind_valid check (kind in
            ('character', 'location', 'prop', 'product', 'outfit', 'voice', 'style')),
    -- How a prompt names it, without the `@`. `looptake_core::element::Handle`.
    handle text not null
        constraint elements_handle_valid check (handle ~ '^[a-z][a-z0-9_]{1,31}$'),
    -- The version a prompt uses when it pins none.
    current_version integer not null default 1
        constraint elements_current_version_positive check (current_version >= 1),
    -- How it was made.
    origin text not null default 'manual'
        constraint elements_origin_valid check (origin in
            ('manual', 'builder', 'photos', 'prompt', 'script', 'product', 'starter', 'reference')),

    -- What its pictures are of, as `influencers` records it (0030): `synthetic`, or `real_person`
    -- with an attestation in `influencer_consents`. Null only for a moved reference, which predates
    -- the question; `looptake_core::consent::permits_new_render` treats that as unrecorded.
    subject_kind text
        constraint elements_subject_valid check (subject_kind is null or subject_kind in ('synthetic', 'real_person')),
    consent_status text
        constraint elements_consent_status_valid check (consent_status is null
            or consent_status in ('not_required', 'attested', 'withdrawn', 'refused')),

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    constraint elements_team_id_unique unique (team_id, id),
    constraint elements_workspace_fk foreign key (team_id, workspace_id)
        references workspaces (team_id, id) on delete cascade,
    constraint elements_subject_stated check (subject_kind is not null or origin = 'reference'),
    constraint elements_consent_matches_subject check (
        (subject_kind is null and consent_status is null)
        or (subject_kind = 'synthetic' and consent_status = 'not_required')
        or (subject_kind = 'real_person' and consent_status in ('attested', 'withdrawn', 'refused'))
    )
);

-- One handle per workspace: a prompt names exactly one element.
create unique index elements_handle_unique on elements (workspace_id, handle);
-- `GET /elements`: newest first.
create index elements_workspace_idx on elements (workspace_id, created_at desc, id desc);


create table element_versions (
    team_id uuid not null references teams (id) on delete cascade,
    element_id uuid not null,
    version integer not null
        constraint element_versions_version_positive check (version >= 1),

    name text not null
        constraint element_versions_name_bounded check (length(btrim(name)) between 1 and 80),
    -- The text a prompt receives where the element is mentioned.
    description text not null default ''
        constraint element_versions_description_bounded check (length(description) <= 2000),
    -- How a character talks and behaves; script writers read it.
    persona text not null default ''
        constraint element_versions_persona_bounded check (length(persona) <= 2000),
    tags jsonb not null default '[]'::jsonb
        constraint element_versions_tags_array check (jsonb_typeof(tags) = 'array'),
    -- `[{url, view, label?}]`. `looptake_core::element::ElementImage`.
    images jsonb not null default '[]'::jsonb
        constraint element_versions_images_array check (jsonb_typeof(images) = 'array'),
    -- `{source: stock, model, voice}` or `{source: clone, sampleUrl, model?}`.
    voice jsonb
        constraint element_versions_voice_object check (voice is null or jsonb_typeof(voice) = 'object'),
    palette jsonb not null default '[]'::jsonb
        constraint element_versions_palette_array check (jsonb_typeof(palette) = 'array'),
    -- What changed, in the editor's words.
    note text not null default ''
        constraint element_versions_note_bounded check (length(note) <= 280),

    created_at timestamptz not null default now(),

    primary key (element_id, version),
    constraint element_versions_element_fk foreign key (team_id, element_id)
        references elements (team_id, id) on delete cascade
);

-- `current_version` always names a version that exists. Deferred: an element and its first version
-- are inserted in one transaction.
alter table elements add constraint elements_current_version_fk
    foreign key (id, current_version) references element_versions (element_id, version)
    deferrable initially deferred;


-- Move the Lab's references. A label becomes a handle (`Mara` is `mara`, `A` is `character_a`),
-- numbered when two in a workspace would clash. A set is a location; a voice recording is a voice to
-- clone. The id is kept, so nothing that recorded it is lost.
alter table lab_references no force row level security;

do $$
declare
    r record;
    v_kind text;
    v_base text;
    v_handle text;
    v_n integer;
begin
    for r in select * from lab_references order by workspace_id, created_at, id loop
        v_kind := case r.kind when 'set' then 'location' else r.kind end;
        v_base := btrim(regexp_replace(lower(r.label), '[^a-z0-9]+', '_', 'g'), '_');
        if v_base !~ '^[a-z]' or length(v_base) < 2 then
            v_base := v_kind || '_' || v_base;
        end if;
        v_base := rtrim(left(rtrim(v_base, '_'), 32), '_');
        v_handle := v_base;
        v_n := 1;
        while exists (select 1 from elements where workspace_id = r.workspace_id and handle = v_handle) loop
            v_n := v_n + 1;
            v_handle := rtrim(left(v_base, 32 - length('_' || v_n)), '_') || '_' || v_n;
        end loop;

        insert into elements (id, team_id, workspace_id, kind, handle, current_version, origin,
                              subject_kind, consent_status, created_at, updated_at)
        values (r.id, r.team_id, r.workspace_id, v_kind, v_handle, 1, 'reference', null, null,
                r.created_at, r.updated_at);

        insert into element_versions (team_id, element_id, version, name, description, images, voice,
                                      note, created_at)
        values (
            r.team_id, r.id, 1, btrim(r.label), r.description,
            case when r.image_url is null then '[]'::jsonb
                 else jsonb_build_array(jsonb_build_object('url', r.image_url, 'view', 'sheet')) end,
            case when r.audio_url is null then null
                 else jsonb_build_object('source', 'clone', 'sampleUrl', r.audio_url) end,
            'Moved from the Lab references.',
            r.created_at
        );
    end loop;
end
$$;

-- Check the deferred keys of the moved rows now: a table with pending checks cannot be altered.
set constraints elements_current_version_fk immediate;

drop table lab_references;


select looptake_attach_updated_at('elements');
select looptake_enable_tenant_rls('elements');
select looptake_enable_tenant_rls('element_versions');

grant select, insert, update, delete on elements to looptake_app;
-- Versions are history: written once, never changed. They go with their element.
grant select, insert on element_versions to looptake_app;

select looptake_assert_rls_complete();
