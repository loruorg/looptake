-- Threaded comments on posts and content, from members and from review-link visitors.
create table comments (
    id uuid primary key,

    team_id uuid not null references teams (id) on delete cascade,
    workspace_id uuid not null,

    subject_type text not null
        constraint comments_subject_type_valid check (subject_type in ('post', 'content')),
    subject_id uuid not null,

    parent_id uuid references comments (id) on delete cascade,

    -- Null for a review-link visitor.
    author_user_id uuid references users (id) on delete set null,
    author_name text not null
        constraint comments_author_name_present check (length(btrim(author_name)) > 0),
    author_kind text not null
        constraint comments_author_kind_valid check (author_kind in ('member', 'reviewer')),

    body text not null
        constraint comments_body_present check (length(btrim(body)) > 0),

    deleted_at timestamptz,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    constraint comments_workspace_fk foreign key (team_id, workspace_id)
        references workspaces (team_id, id) on delete cascade
);

create index comments_subject_idx on comments (subject_type, subject_id, created_at);

select looptake_attach_updated_at('comments');
select looptake_enable_tenant_rls('comments');

grant select, insert, update, delete on comments to looptake_app;
