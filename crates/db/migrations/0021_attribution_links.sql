-- Short links per post, to tie a post to sessions and revenue.

create table attribution_links (
    id uuid primary key,

    team_id uuid not null,
    workspace_id uuid not null,

    post_id uuid references posts (id) on delete set null,

    -- Short URL path segment. Globally unique: an anonymous visitor resolves it with no tenant.
    slug text not null
        constraint attribution_links_slug_shape check (slug ~ '^[A-Za-z0-9_-]{4,32}$'),

    target_url text not null,

    utm_source text,
    utm_medium text,
    utm_campaign text,
    utm_content text,
    utm_term text,

    -- Counters, not a row per click, so the redirect stays cheap. Per-click detail goes through UTMs.
    clicks bigint not null default 0
        constraint attribution_links_clicks_non_negative check (clicks >= 0),
    last_click_at timestamptz,

    expires_at timestamptz,

    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    constraint attribution_links_workspace_fk foreign key (team_id, workspace_id)
        references workspaces (team_id, id) on delete cascade
);

create unique index attribution_links_slug_key on attribution_links (slug);
create index attribution_links_post_idx on attribution_links (post_id) where post_id is not null;
create index attribution_links_workspace_idx on attribution_links (workspace_id, created_at desc);

select looptake_attach_updated_at('attribution_links');

-- Not forced, as with `api_keys` (0006): the owner-run resolver below serves visitors with no tenant.
select looptake_enable_tenant_rls('attribution_links', false);


-- Resolve a slug and count the click in one statement. A tenant crossing (see `pool.rs`): the
-- caller is an anonymous visitor who knows only the slug.
create or replace function looptake_resolve_attribution_link(p_slug text, p_at timestamptz)
    returns table (id uuid, team_id uuid, workspace_id uuid, post_id uuid, target_url text,
                   utm_source text, utm_medium text, utm_campaign text, utm_content text, utm_term text)
    language sql
    security definer
    set search_path = pg_catalog, public
as $$
    update attribution_links l
       set clicks = l.clicks + 1,
           last_click_at = p_at
     where l.slug = p_slug
       and (l.expires_at is null or l.expires_at > p_at)
    returning l.id, l.team_id, l.workspace_id, l.post_id, l.target_url,
              l.utm_source, l.utm_medium, l.utm_campaign, l.utm_content, l.utm_term
$$;

comment on function looptake_resolve_attribution_link(text, timestamptz) is
    'Public short-link redirect. Resolves and counts one click; returns nothing for unknown or expired slugs.';
